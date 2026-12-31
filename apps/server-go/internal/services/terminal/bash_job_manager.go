// Background bash job manager: one child shell per job in
// its own process group (tree-kill via negative pid), output ring-buffered
// per stream, cursor-paginated reads, retention after completion.
package terminal

import (
	"context"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"time"

	boxsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/background"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/secrets"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

const (
	bashJobMaxOutputChars = 256 * 1024
	// The buffer may overshoot the cap by this much before it is trimmed back,
	// so the copy happens once per many reads rather than on every read.
	bashJobTrimSlackChars = 256 * 1024
	bashJobMaxRunning     = 10
	bashJobMaxRetained    = 50
	bashJobRetention      = 30 * time.Minute
)

type BashJobStatus string

const (
	BashJobRunning BashJobStatus = "running"
	BashJobExited  BashJobStatus = "exited"
	BashJobFailed  BashJobStatus = "failed"
	BashJobKilled  BashJobStatus = "killed"
	BashJobExpired BashJobStatus = "expired"
)

// BashJobSnapshot is the tool/route-facing view of a job (no live process
// handle or buffers).
type BashJobSnapshot struct {
	JobID      string
	WorkID     string
	Command    string
	Cwd        string
	Status     BashJobStatus
	ExitCode   *int
	StartedAt  string
	FinishedAt string
	TimedOut   bool
	Aborted    bool
}

// BashJobOutput is one paginated read of a job's buffered output.
type BashJobOutput struct {
	Snapshot   BashJobSnapshot
	Stdout     string
	Stderr     string
	NextCursor int
	Truncated  bool
	// Chars each ring buffer has dropped so far, and the spill file holding
	// everything that was dropped (empty when nothing was dropped or the
	// spill write failed).
	StdoutDropped int
	StderrDropped int
	StdoutSpill   string
	StderrSpill   string
}

type bashJobRecord struct {
	BashJobSnapshot
	mu                           sync.Mutex
	cmd                          *exec.Cmd
	stdout                       strings.Builder
	stderr                       strings.Builder
	stdoutTotal, stderrTotal     int
	stdoutDropped, stderrDropped int
	// Spill files holding the bytes the ring buffers dropped. Created lazily
	// on the first trim; appends arrive in stream order, so each file
	// reconstructs the dropped prefix of its stream.
	stdoutSpill, stderrSpill string
	stdoutDone, stderrDone   bool
	stdoutEOF, stderrEOF     chan struct{}
	stdoutPipe, stderrPipe   io.ReadCloser
	forceCloseOnce           sync.Once
	exited                   bool
	rawExit                  int
	timer                    *time.Timer
	retentionTimer           *time.Timer
	ownerSessionID           string
	workManager              *background.Manager
	// changed is closed and replaced whenever output arrives or the status
	// moves, so any number of stream watchers can wait for the next change.
	changed chan struct{}
}

// BashJobManager owns every background bash job for the process.
type BashJobManager struct {
	mu   sync.Mutex
	jobs map[string]*bashJobRecord
	work *background.Manager

	// ports backs live dev-server detection:
	// job output is scanned for localhost:PORT candidates, and the job's
	// owner entry is cleaned up once it settles. Nil disables detection
	// (e.g. tests).
	ports *PortRegistry

	// Wrap, when set before the first job, rewrites every command line.
	Wrap func(argv []string) []string
}

func NewBashJobManager(ports *PortRegistry) *BashJobManager {
	return &BashJobManager{jobs: make(map[string]*bashJobRecord), ports: ports}
}

func (m *BashJobManager) SetBackgroundWorkManager(work *background.Manager) {
	m.mu.Lock()
	m.work = work
	m.mu.Unlock()
}

// AnyRunning reports whether a background job is still running.
func (m *BashJobManager) AnyRunning() bool {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.runningCount() > 0
}

func (m *BashJobManager) runningCount() int {
	n := 0
	for _, j := range m.jobs {
		j.mu.Lock()
		if j.Status == BashJobRunning {
			n++
		}
		j.mu.Unlock()
	}
	return n
}

// StartBashJobOptions configures one background job.
type StartBashJobOptions struct {
	Command string
	Cwd     string
	Env     []string
	// TimeoutMs caps the job's lifetime; 0 means no limit.
	TimeoutMs      int
	OwnerSessionID string
	WorkManager    *background.Manager
	ParentRunID    string
	ParentCallID   string
	// Foreground starts the job silently: no background-work record and no
	// completion notification until Promote is called, and it does not count
	// toward the running-jobs limit.
	Foreground bool
}

// Start launches command as a detached background job and returns its
// snapshot immediately (the caller polls status/output/wait).
func (m *BashJobManager) Start(opts StartBashJobOptions) (BashJobSnapshot, error) {
	// Keep the lock until the job is in the registry; releasing it between
	// the limit check and registration lets concurrent Starts exceed the caps.
	m.mu.Lock()
	defer m.mu.Unlock()
	if !opts.Foreground && m.runningCount() >= bashJobMaxRunning {
		return BashJobSnapshot{}, fmt.Errorf("Too many running background jobs (max %d). Kill a job with bashJob action=\"kill\" first.", bashJobMaxRunning)
	}
	if len(m.jobs) >= bashJobMaxRetained {
		var oldest *bashJobRecord
		for _, j := range m.jobs {
			j.mu.Lock()
			done := j.Status != BashJobRunning
			started := j.StartedAt
			j.mu.Unlock()
			if done && (oldest == nil || started < oldest.StartedAt) {
				oldest = j
			}
		}
		if oldest != nil {
			delete(m.jobs, oldest.JobID)
		} else {
			return BashJobSnapshot{}, fmt.Errorf("Too many background jobs (max %d).", bashJobMaxRetained)
		}
	}

	jobID := "job_" + utils.RandomID()[:16]
	argv := shellArgvFor(opts.Command)
	if m.Wrap != nil {
		argv = m.Wrap(argv)
	}
	cmd, err := boxsvc.CommandFor(argv, opts.Cwd)
	if err != nil {
		return BashJobSnapshot{}, fmt.Errorf("Failed to start background job: %v", err)
	}
	cmd.Dir = opts.Cwd
	env := append(append([]string{}, opts.Env...), "CONSOLE_BASH_JOB_ID="+jobID)
	cmd.Env = boxsvc.WithBoxEnv(m.ports.MarkEnv(env), opts.Cwd)
	sysproc.OwnGroup(cmd)
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return BashJobSnapshot{}, err
	}
	stderr, err := cmd.StderrPipe()
	if err != nil {
		return BashJobSnapshot{}, err
	}
	if err := cmd.Start(); err != nil {
		return BashJobSnapshot{}, fmt.Errorf("Failed to start background job: %v", err)
	}

	ownerSessionID := opts.OwnerSessionID
	if ownerSessionID == "" {
		ownerSessionID = "default"
	}
	if opts.WorkManager == nil && !opts.Foreground {
		opts.WorkManager = m.work
	}

	rec := &bashJobRecord{
		BashJobSnapshot: BashJobSnapshot{
			JobID: jobID, Command: opts.Command, Cwd: opts.Cwd,
			Status: BashJobRunning, StartedAt: utils.NowISO(),
		},
		cmd:            cmd,
		stdoutPipe:     stdout,
		stderrPipe:     stderr,
		stdoutEOF:      make(chan struct{}),
		stderrEOF:      make(chan struct{}),
		ownerSessionID: ownerSessionID,
		workManager:    opts.WorkManager,
		changed:        make(chan struct{}),
	}
	if opts.WorkManager != nil {
		work, err := opts.WorkManager.Register(background.Options{
			SessionID: ownerSessionID, ParentRunID: opts.ParentRunID, ParentCallID: opts.ParentCallID,
			Kind: background.KindShell, Metadata: map[string]string{"job_id": jobID, "command": opts.Command},
		})
		if err != nil {
			_ = cmd.Process.Kill()
			return BashJobSnapshot{}, err
		}
		rec.WorkID = work.ID
	}
	m.jobs[jobID] = rec
	if opts.WorkManager != nil {
		_ = opts.WorkManager.SetCancel(rec.WorkID, func() { m.killRecord(rec) })
	}

	if opts.TimeoutMs > 0 {
		rec.timer = time.AfterFunc(time.Duration(opts.TimeoutMs)*time.Millisecond, func() { m.expire(rec) })
	}
	go func() {
		defer crashreport.Recover()
		m.drain(rec, stdout, "stdout")
	}()
	go func() {
		defer crashreport.Recover()
		m.drain(rec, stderr, "stderr")
	}()
	go func() {
		defer crashreport.Recover()
		m.trackExit(rec)
	}()

	return rec.snapshot(), nil
}

// WaitSettled blocks until the job leaves the running state, wait elapses, or
// ctx is done, and returns the latest snapshot.
func (m *BashJobManager) WaitSettled(ctx context.Context, jobID, ownerSessionID string, wait time.Duration) (BashJobSnapshot, error) {
	rec, err := m.getOwned(jobID, ownerSessionID)
	if err != nil {
		return BashJobSnapshot{}, err
	}
	deadline := time.NewTimer(wait)
	defer deadline.Stop()
	for {
		rec.mu.Lock()
		snap, changed := rec.snapshotLocked(), rec.changed
		rec.mu.Unlock()
		if snap.Status != BashJobRunning {
			return snap, nil
		}
		select {
		case <-changed:
		case <-deadline.C:
			return snap, nil
		case <-ctx.Done():
			return snap, ctx.Err()
		}
	}
}

// Promote turns a still-running foreground job into a normal background job
// by registering its background-work record, so its completion is announced.
// It returns false when the job already settled and nothing was registered.
func (m *BashJobManager) Promote(jobID, ownerSessionID, parentRunID, parentCallID string) (BashJobSnapshot, bool, error) {
	rec, err := m.getOwned(jobID, ownerSessionID)
	if err != nil {
		return BashJobSnapshot{}, false, err
	}
	m.mu.Lock()
	work := m.work
	m.mu.Unlock()

	rec.mu.Lock()
	defer rec.mu.Unlock()
	if rec.Status != BashJobRunning {
		return rec.snapshotLocked(), false, nil
	}
	if work != nil {
		w, err := work.Register(background.Options{
			SessionID: rec.ownerSessionID, ParentRunID: parentRunID, ParentCallID: parentCallID,
			Kind: background.KindShell, Metadata: map[string]string{"job_id": rec.JobID, "command": rec.Command},
		})
		if err != nil {
			return rec.snapshotLocked(), false, err
		}
		rec.WorkID = w.ID
		rec.workManager = work
		_ = work.SetCancel(w.ID, func() { m.killRecord(rec) })
	}
	return rec.snapshotLocked(), true, nil
}

// BashJobResult is the full buffered output of a settled job.
type BashJobResult struct {
	Snapshot BashJobSnapshot
	Stdout   string
	Stderr   string
	// Truncated reports a stream too large to return whole: only its end is
	// here, and what came before it is in the spill file.
	StdoutTruncated, StderrTruncated bool
	StdoutSpill, StderrSpill         string
}

// maxCollectBytes caps one stream of a collected result, matching the cap on
// commands run without a job.
const maxCollectBytes = bashCaptureDefaultMaxBytes

// restoreDropped puts back the start of a stream that the ring buffer moved to
// its spill file. truncated is true when that is not possible.
func restoreDropped(kept string, dropped int, spill string) (output string, truncated bool, path string) {
	if dropped == 0 {
		return kept, false, ""
	}
	if spill == "" || dropped+len(kept) > maxCollectBytes {
		return kept, true, spill
	}
	head, err := os.ReadFile(spill)
	if err != nil || len(head) != dropped {
		return kept, true, spill
	}
	_ = os.Remove(spill)
	return string(head) + kept, false, ""
}

// Collect returns a settled job's buffered output and removes the job. It is
// for foreground runs, whose result is returned inline instead of retained.
func (m *BashJobManager) Collect(jobID, ownerSessionID string) (BashJobResult, error) {
	rec, err := m.getOwned(jobID, ownerSessionID)
	if err != nil {
		return BashJobResult{}, err
	}
	rec.mu.Lock()
	res := BashJobResult{Snapshot: rec.snapshotLocked()}
	res.Stdout, res.StdoutTruncated, res.StdoutSpill = restoreDropped(rec.stdout.String(), rec.stdoutDropped, rec.stdoutSpill)
	res.Stderr, res.StderrTruncated, res.StderrSpill = restoreDropped(rec.stderr.String(), rec.stderrDropped, rec.stderrSpill)
	rec.mu.Unlock()
	m.delete(jobID)
	return res, nil
}

func (m *BashJobManager) drain(rec *bashJobRecord, r interface{ Read([]byte) (int, error) }, stream string) {
	buf := getCaptureBuf()
	defer putCaptureBuf(buf)
	decoder := newUTF8Decoder()
	var hide secrets.Stream
	for {
		n, err := r.Read(buf)
		if n > 0 {
			m.append(rec, stream, hide.Write(decoder.decode(buf[:n])))
		}
		if err != nil {
			break
		}
	}
	m.append(rec, stream, hide.Write(decoder.Flush())+hide.Flush())
	rec.mu.Lock()
	if stream == "stdout" {
		rec.stdoutDone = true
		close(rec.stdoutEOF)
	} else {
		rec.stderrDone = true
		close(rec.stderrEOF)
	}
	rec.mu.Unlock()
	m.maybeFinish(rec)
}

func (m *BashJobManager) append(rec *bashJobRecord, stream, text string) {
	if text == "" {
		return
	}
	if m.ports != nil {
		m.ports.ObserveOutput(PortOwner{Kind: "job", ID: rec.JobID}, text, "")
	}
	rec.mu.Lock()
	defer rec.mu.Unlock()
	if stream == "stdout" {
		rec.stdout.WriteString(text)
		rec.stdoutTotal += len(text)
		if rec.stdout.Len() > bashJobMaxOutputChars+bashJobTrimSlackChars {
			s := rec.stdout.String()
			excess := len(s) - bashJobMaxOutputChars
			rec.spillLocked(&rec.stdoutSpill, rec.JobID+".stdout.log", s[:excess])
			rec.stdout.Reset()
			rec.stdout.WriteString(s[excess:])
			rec.stdoutDropped += excess
		}
	} else {
		rec.stderr.WriteString(text)
		rec.stderrTotal += len(text)
		if rec.stderr.Len() > bashJobMaxOutputChars+bashJobTrimSlackChars {
			s := rec.stderr.String()
			excess := len(s) - bashJobMaxOutputChars
			rec.spillLocked(&rec.stderrSpill, rec.JobID+".stderr.log", s[:excess])
			rec.stderr.Reset()
			rec.stderr.WriteString(s[excess:])
			rec.stderrDropped += excess
		}
	}
	rec.signalLocked()
}

// spillLocked appends dropped text to the stream's spill file, creating it on
// first use. The caller holds rec.mu. Failure leaves the path empty; the
// dropped bytes are then lost as before, which beats failing the job.
func (r *bashJobRecord) spillLocked(path *string, name, dropped string) {
	if *path == "" {
		*path = filepath.Join(utils.SpillDir(r.ownerSessionID), name)
	}
	if err := utils.SpillAppend(*path, dropped); err != nil {
		*path = ""
	}
}

func (m *BashJobManager) trackExit(rec *bashJobRecord) {
	// Wait closes the pipe read ends, so it must not run until both drains
	// have seen EOF (or been unblocked after a kill).
	<-rec.stdoutEOF
	<-rec.stderrEOF
	err := rec.cmd.Wait()
	code := 0
	if err != nil {
		if exitErr, ok := err.(*exec.ExitError); ok {
			code = exitErr.ExitCode()
		} else {
			code = 1
		}
	}
	rec.mu.Lock()
	rec.rawExit = code
	rec.exited = true
	rec.mu.Unlock()
	m.maybeFinish(rec)
}

func (m *BashJobManager) maybeFinish(rec *bashJobRecord) {
	rec.mu.Lock()
	if rec.Status != BashJobRunning || !rec.exited || !rec.stdoutDone || !rec.stderrDone {
		rec.mu.Unlock()
		return
	}
	if rec.timer != nil {
		rec.timer.Stop()
	}
	code := rec.rawExit
	rec.ExitCode = &code
	rec.FinishedAt = utils.NowISO()
	if code == 0 {
		rec.Status = BashJobExited
	} else {
		rec.Status = BashJobFailed
	}
	rec.signalLocked()
	rec.mu.Unlock()
	if m.ports != nil {
		m.ports.RemoveOwner(PortOwner{Kind: "job", ID: rec.JobID})
	}
	m.scheduleRetention(rec)
	m.notifyBackgroundWork(rec)
}

func (m *BashJobManager) expire(rec *bashJobRecord) {
	rec.mu.Lock()
	if rec.Status != BashJobRunning {
		rec.mu.Unlock()
		return
	}
	rec.TimedOut = true
	rec.Status = BashJobExpired
	rec.FinishedAt = utils.NowISO()
	pid := rec.cmd.Process.Pid
	rec.signalLocked()
	rec.mu.Unlock()
	safeKillGroup(pid)
	rec.unblockDrains()
	if m.ports != nil {
		m.ports.RemoveOwner(PortOwner{Kind: "job", ID: rec.JobID})
	}
	m.scheduleRetention(rec)
	m.notifyBackgroundWork(rec)
}

// Status returns the current snapshot for jobID, scoped to ownerSessionID.
func (m *BashJobManager) Status(jobID, ownerSessionID string) (BashJobSnapshot, error) {
	rec, err := m.getOwned(jobID, ownerSessionID)
	if err != nil {
		return BashJobSnapshot{}, err
	}
	return rec.snapshot(), nil
}

// Output returns a cursor-paginated slice of a job's buffered stdout, plus
// a bounded tail of stderr.
func (m *BashJobManager) Output(jobID, ownerSessionID string, cursor, limit int) (BashJobOutput, error) {
	rec, err := m.getOwned(jobID, ownerSessionID)
	if err != nil {
		return BashJobOutput{}, err
	}
	if limit <= 0 {
		limit = 20_000
	}
	if limit > 50_000 {
		limit = 50_000
	}
	if cursor < 0 {
		cursor = 0
	}

	rec.mu.Lock()
	defer rec.mu.Unlock()
	stdout := rec.stdout.String()
	truncated := false
	var out string
	var nextCursor int
	if cursor < rec.stdoutDropped {
		truncated = true
		end := limit
		if end > len(stdout) {
			end = len(stdout)
		}
		out = stdout[:end]
		nextCursor = rec.stdoutDropped + end
	} else {
		start := cursor - rec.stdoutDropped
		if start < 0 {
			start = 0
		}
		if start > len(stdout) {
			start = len(stdout)
		}
		end := start + limit
		if end > len(stdout) {
			end = len(stdout)
		}
		out = stdout[start:end]
		nextCursor = cursor + len(out)
		if cursor > rec.stdoutTotal {
			nextCursor = rec.stdoutTotal
		}
	}
	stderr := rec.stderr.String()
	stderrTail := stderr
	if len(stderr) > limit {
		stderrTail = stderr[len(stderr)-limit:]
	}
	if rec.stdoutDropped > 0 || rec.stderrDropped > 0 {
		truncated = true
	}
	return BashJobOutput{
		Snapshot: rec.snapshotLocked(), Stdout: out, Stderr: stderrTail,
		NextCursor: nextCursor, Truncated: truncated,
		StdoutDropped: rec.stdoutDropped, StderrDropped: rec.stderrDropped,
		StdoutSpill: rec.stdoutSpill, StderrSpill: rec.stderrSpill,
	}, nil
}

// Kill terminates jobID's process tree (SIGTERM, escalating to SIGKILL).
func (m *BashJobManager) Kill(jobID, ownerSessionID string) (BashJobSnapshot, error) {
	rec, err := m.getOwned(jobID, ownerSessionID)
	if err != nil {
		return BashJobSnapshot{}, err
	}
	rec.mu.Lock()
	if rec.Status != BashJobRunning {
		snap := rec.snapshotLocked()
		rec.mu.Unlock()
		return snap, nil
	}
	pid := rec.cmd.Process.Pid
	if rec.timer != nil {
		rec.timer.Stop()
	}
	rec.Status = BashJobKilled
	rec.Aborted = true
	rec.FinishedAt = utils.NowISO()
	rec.signalLocked()
	rec.mu.Unlock()

	safeKillGroup(pid)
	rec.unblockDrains()
	if m.ports != nil {
		m.ports.RemoveOwner(PortOwner{Kind: "job", ID: rec.JobID})
	}
	m.scheduleRetention(rec)
	// The agent's bashJob kill reaches this path directly (unlike the UI
	// cancel route and session abort, which go through killRecord), so publish
	// the terminal state here too. Without it the work record stays "running"
	// and clients keep showing the shell chip after the process is gone.
	m.notifyBackgroundWork(rec)
	return rec.snapshot(), nil
}

// List returns every job owned by ownerSessionID.
func (m *BashJobManager) List(ownerSessionID string) []BashJobSnapshot {
	if ownerSessionID == "" {
		ownerSessionID = "default"
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	out := make([]BashJobSnapshot, 0, len(m.jobs))
	for _, j := range m.jobs {
		j.mu.Lock()
		if j.ownerSessionID == ownerSessionID {
			out = append(out, j.snapshotLocked())
		}
		j.mu.Unlock()
	}
	return out
}

// KillAll terminates every running job (server shutdown).
func (m *BashJobManager) KillAll() {
	m.mu.Lock()
	recs := make([]*bashJobRecord, 0, len(m.jobs))
	for _, rec := range m.jobs {
		recs = append(recs, rec)
	}
	m.mu.Unlock()
	running := recs[:0]
	for _, rec := range recs {
		rec.mu.Lock()
		if rec.Status == BashJobRunning {
			running = append(running, rec)
		}
		rec.mu.Unlock()
	}
	if len(running) == 0 {
		return
	}
	for _, rec := range running {
		m.killRecord(rec)
	}
	// safeKillGroup's SIGKILL runs on a timer that this process may not live to
	// see, so the shutdown path waits the grace out itself.
	time.Sleep(killGrace)
	for _, rec := range running {
		rec.mu.Lock()
		exited := rec.exited
		rec.mu.Unlock()
		if !exited {
			sysproc.KillTree(rec.cmd.Process.Pid)
		}
	}
}

// KillOwnedBy terminates every running job owned by ownerSessionID (session
// abort: "stop" means stop everything the session started, including
// detached background jobs).
func (m *BashJobManager) KillOwnedBy(ownerSessionID string) {
	if ownerSessionID == "" {
		ownerSessionID = "default"
	}
	m.mu.Lock()
	recs := make([]*bashJobRecord, 0)
	for _, rec := range m.jobs {
		if rec.ownerSessionID == ownerSessionID {
			recs = append(recs, rec)
		}
	}
	m.mu.Unlock()
	for _, rec := range recs {
		m.killRecord(rec)
	}
}

// killRecord terminates rec's process tree if still running, marking it
// killed/aborted and cleaning up its port ownership. No-op when already
// settled.
func (m *BashJobManager) killRecord(rec *bashJobRecord) {
	rec.mu.Lock()
	if rec.Status != BashJobRunning {
		rec.mu.Unlock()
		return
	}
	if rec.timer != nil {
		rec.timer.Stop()
	}
	pid := 0
	if rec.cmd.Process != nil {
		pid = rec.cmd.Process.Pid
	}
	jobID := rec.JobID
	rec.Status = BashJobKilled
	rec.Aborted = true
	rec.FinishedAt = utils.NowISO()
	rec.signalLocked()
	rec.mu.Unlock()

	safeKillGroup(pid)
	rec.unblockDrains()
	if m.ports != nil {
		m.ports.RemoveOwner(PortOwner{Kind: "job", ID: jobID})
	}
	m.scheduleRetention(rec)
	m.notifyBackgroundWork(rec)
}

func (m *BashJobManager) scheduleRetention(rec *bashJobRecord) {
	rec.mu.Lock()
	if rec.retentionTimer != nil {
		rec.retentionTimer.Stop()
	}
	jobID := rec.JobID
	rec.retentionTimer = time.AfterFunc(bashJobRetention, func() { m.delete(jobID) })
	rec.mu.Unlock()
}

func (m *BashJobManager) notifyBackgroundWork(rec *bashJobRecord) {
	if rec.workManager == nil || rec.WorkID == "" {
		return
	}
	snap := rec.snapshot()
	status := background.StatusCompleted
	failure := ""
	if snap.Status == BashJobFailed {
		status = background.StatusFailed
		failure = fmt.Sprintf("Command exited with code %d", valueOrZero(snap.ExitCode))
	} else if snap.Status == BashJobExpired {
		status = background.StatusTimedOut
		failure = "Command timed out"
	} else if snap.Status == BashJobKilled {
		status = background.StatusCancelled
		failure = "Command was cancelled"
	}
	_, _ = rec.workManager.Complete(rec.WorkID, rec.ownerSessionID, status,
		fmt.Sprintf("Command finished with status %s", snap.Status), failure,
		map[string]string{"job_id": snap.JobID, "exit_code": fmt.Sprintf("%d", valueOrZero(snap.ExitCode))})
}

func valueOrZero(value *int) int {
	if value == nil {
		return 0
	}
	return *value
}

func (m *BashJobManager) getOwned(jobID, ownerSessionID string) (*bashJobRecord, error) {
	if ownerSessionID == "" {
		ownerSessionID = "default"
	}
	m.mu.Lock()
	rec, ok := m.jobs[jobID]
	m.mu.Unlock()
	if !ok || rec.ownerSessionID != ownerSessionID {
		return nil, fmt.Errorf("Background job %q not found or expired.", jobID)
	}
	return rec, nil
}

func (m *BashJobManager) delete(jobID string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	rec, ok := m.jobs[jobID]
	if !ok {
		return
	}
	rec.mu.Lock()
	running := rec.Status == BashJobRunning
	rec.mu.Unlock()
	if running {
		return
	}
	delete(m.jobs, jobID)
}

// signalLocked wakes every watcher waiting on the current changed channel.
// The caller holds r.mu.
func (r *bashJobRecord) signalLocked() {
	if r.changed == nil {
		return
	}
	close(r.changed)
	r.changed = make(chan struct{})
}

func (r *bashJobRecord) changedCh() <-chan struct{} {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.changed
}

func (r *bashJobRecord) snapshot() BashJobSnapshot {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.snapshotLocked()
}

func (r *bashJobRecord) snapshotLocked() BashJobSnapshot {
	return r.BashJobSnapshot
}

// unblockDrains bounds a killed job's wait for EOF: a grandchild reparented
// outside the process group can keep the pipe fds open after the shell dies.
func (r *bashJobRecord) unblockDrains() {
	r.forceCloseOnce.Do(func() {
		time.AfterFunc(time.Second, func() {
			_ = r.stdoutPipe.Close()
			_ = r.stderrPipe.Close()
		})
	})
}

const killGrace = 300 * time.Millisecond

// safeKillGroup signals the whole process group; TermTree falls back to the
// direct pid if the group signal fails (e.g. already reaped).
func safeKillGroup(pid int) {
	sysproc.TermTree(pid)
	time.AfterFunc(killGrace, func() {
		sysproc.KillTree(pid)
	})
}
