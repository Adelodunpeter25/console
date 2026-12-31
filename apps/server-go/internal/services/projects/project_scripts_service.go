// Managed script runs: one child shell
// per run in the project's own process group, output ring-buffered to
// 256KB, subscriber fan-out, SIGTERM-to-group stop with a SIGKILL follow-up.
package projects

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	boxsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
	integrationssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/integrations"
	terminalsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/terminal"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

const scriptMaxOutput = 256 * 1024

// scriptRunHistoryLimit is how many finished runs one checkout keeps. Running
// processes are never evicted; older finished runs drop off with their output.
const scriptRunHistoryLimit = 20

const (
	// scriptStopGrace is how long a stopped script may take to exit before its
	// process group is killed; server shutdown allows less.
	scriptStopGrace     = 5 * time.Second
	scriptShutdownGrace = 2 * time.Second
	// scriptPipeGrace bounds the wait for a killed script's pipes: a process
	// that left the group can hold them open for good.
	scriptPipeGrace = time.Second
)

type managedRun struct {
	types.ScriptRun
	// root is the checkout the run started in (the project folder or one of
	// its worktrees). Kept server-side only: it scopes the "already running"
	// guard and the run list per checkout, so the same script can run in two
	// worktrees at once.
	root    string
	process *exec.Cmd
	mu      sync.Mutex
	// out and err hold the streams; ScriptRun.Stdout/Stderr are only filled on
	// copies handed out.
	out, err outputTail
	stopping bool
	// done is closed once the run has its final status.
	done        chan struct{}
	subscribers map[chan types.ScriptRunEvent]bool
}

// outputTail keeps the last scriptMaxOutput bytes of a stream. It trims only
// once it holds twice that, so a chatty script does not copy the whole buffer
// on every read.
type outputTail struct {
	buf []byte
	// total counts every byte ever written, so a reader cursor is an absolute
	// offset that stays valid after the head is trimmed.
	total int64
}

func (t *outputTail) write(text string) {
	t.total += int64(len(text))
	t.buf = append(t.buf, text...)
	if len(t.buf) > 2*scriptMaxOutput {
		t.buf = append(t.buf[:0], t.tail()...)
	}
}

func (t *outputTail) tail() []byte {
	if len(t.buf) <= scriptMaxOutput {
		return t.buf
	}
	b := t.buf[len(t.buf)-scriptMaxOutput:]
	for len(b) > 0 && !utf8.RuneStart(b[0]) {
		b = b[1:]
	}
	return b
}

// compact releases the slack once no more output can arrive.
func (t *outputTail) compact() { t.buf = append([]byte(nil), t.tail()...) }

// publish delivers under r.mu, so finish can never close a channel that a
// send is still using. Output is dropped for a subscriber that is behind.
func (r *managedRun) publish(event types.ScriptRunEvent) {
	r.mu.Lock()
	defer r.mu.Unlock()
	for ch := range r.subscribers {
		select {
		case ch <- event:
		default:
		}
	}
}

// finish settles the run once. The exit event is the only signal that flips a
// script tab out of "Running", so it takes the oldest slot of a full buffer
// rather than being dropped.
func (r *managedRun) finish(status types.ScriptRunStatus, exitCode *int) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.Status != "running" {
		return
	}
	event := types.ScriptRunEvent{Type: "exit", Status: status, ExitCode: exitCode}
	if r.stopping {
		sig := "SIGTERM"
		r.Signal = &sig
		event = types.ScriptRunEvent{Type: "exit", Status: "stopped", Signal: &sig}
	} else {
		r.ExitCode = exitCode
	}
	r.Status = event.Status
	ended := utils.NowISO()
	r.EndedAt = &ended
	r.out.compact()
	r.err.compact()
	for ch := range r.subscribers {
		for sent := false; !sent; {
			select {
			case ch <- event:
				sent = true
			default:
				select {
				case <-ch:
				default:
				}
			}
		}
		close(ch)
	}
	r.subscribers = nil
	close(r.done)
}

func (r *managedRun) waitDone(d time.Duration) bool {
	t := time.NewTimer(d)
	defer t.Stop()
	select {
	case <-r.done:
		return true
	case <-t.C:
		return false
	}
}

func (r *managedRun) appendOutput(stream, text string) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.Status != "running" {
		return
	}
	if stream == "stdout" {
		r.out.write(text)
	} else {
		r.err.write(text)
	}
}

func (r *managedRun) snapshot() types.ScriptRun {
	r.mu.Lock()
	defer r.mu.Unlock()
	out := r.ScriptRun
	out.Stdout, out.Stderr = string(r.out.tail()), string(r.err.tail())
	return out
}

func (r *managedRun) status() types.ScriptRunStatus {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.Status
}

// BuildScriptEnv strips daemon-owned env vars so project dev servers that
// honor $PORT don't inherit the console daemon's port.
func BuildScriptEnv() []string {
	out := make([]string, 0)
	for _, kv := range os.Environ() {
		key := kv
		if idx := strings.IndexByte(kv, '='); idx >= 0 {
			key = kv[:idx]
		}
		if key == "PORT" || key == "HOST" || key == "CONSOLE_DAEMON" || key == "CONSOLE_SERVE" {
			continue
		}
		out = append(out, kv)
	}
	// Scripts that shell out to `gh` authenticate with the stored PAT, same
	// as agent bash runs — no interactive login on a headless box. The user
	// bin dir rides along so a server-installed `gh` resolves too.
	return github.AppendToEnv(integrationssvc.EnsureUserBinDir(out))
}

type ProjectScriptsService struct {
	projects *ProjectService
	ports    *terminalsvc.PortRegistry

	mu   sync.Mutex
	runs map[string]*managedRun

	configMu    sync.Mutex
	configCache map[string]struct {
		expires time.Time
		data    types.ProjectScriptsResult
	}
}

func NewProjectScriptsService(projects *ProjectService, ports *terminalsvc.PortRegistry) *ProjectScriptsService {
	return &ProjectScriptsService{
		projects: projects,
		ports:    ports,
		runs:     make(map[string]*managedRun),
		configCache: make(map[string]struct {
			expires time.Time
			data    types.ProjectScriptsResult
		}),
	}
}

// resolveScriptRoot picks the folder scripts read console.toml from and run
// in: the project's own folder, or — when cwd names one of that project's git
// worktrees — that worktree, so a worktree chat runs its own checkout instead
// of main's. Anything else (empty, a subfolder, an unrelated path, a
// non-repo) falls back to the project folder, so a client can never point a
// script at an arbitrary directory.
func resolveScriptRoot(projectPath, cwd string) string {
	cwd = strings.TrimSpace(cwd)
	if cwd == "" {
		return projectPath
	}
	want := canonicalPath(cwd)
	if want == canonicalPath(projectPath) {
		return projectPath
	}
	infos, err := gitsvc.NewWorktreeService().WorktreeList(projectPath)
	if err != nil {
		return projectPath
	}
	for _, info := range infos {
		if canonicalPath(info.Path) == want {
			return info.Path
		}
	}
	return projectPath
}

func canonicalPath(p string) string {
	p = filepath.Clean(p)
	if resolved, err := filepath.EvalSymlinks(p); err == nil {
		return resolved
	}
	return p
}

// List parses [scripts.scripts] from console.toml (2s cache).
func (s *ProjectScriptsService) List(projectID string) (types.ProjectScriptsResult, error) {
	return s.ListIn(projectID, "")
}

// ListIn is List for a specific checkout: cwd may be the project folder or
// one of its worktrees (see resolveScriptRoot).
func (s *ProjectScriptsService) ListIn(projectID, cwd string) (types.ProjectScriptsResult, error) {
	project, err := s.projects.Get(projectID)
	if err != nil {
		return types.ProjectScriptsResult{}, fmt.Errorf("Project '%s' not found.", projectID)
	}
	return s.loadProjectScripts(projectID, resolveScriptRoot(project.Path, cwd))
}

func (s *ProjectScriptsService) loadProjectScripts(projectID, projectRoot string) (types.ProjectScriptsResult, error) {
	s.configMu.Lock()
	if cached, ok := s.configCache[projectRoot]; ok && cached.expires.After(time.Now()) {
		s.configMu.Unlock()
		return cached.data, nil
	}
	s.configMu.Unlock()

	data, err := os.ReadFile(projectRoot + "/console.toml")
	result := types.ProjectScriptsResult{ProjectID: projectID, Scripts: []types.ProjectScript{}, Source: "missing"}
	if err == nil {
		scripts, perr := parseProjectScripts(string(data))
		if perr != nil {
			return types.ProjectScriptsResult{}, perr
		}
		result = types.ProjectScriptsResult{ProjectID: projectID, Scripts: scripts, Source: "console.toml"}
	} else if !os.IsNotExist(err) {
		return types.ProjectScriptsResult{}, err
	}

	s.configMu.Lock()
	s.configCache[projectRoot] = struct {
		expires time.Time
		data    types.ProjectScriptsResult
	}{time.Now().Add(scriptCacheTTL), result}
	s.configMu.Unlock()
	return result, nil
}

// Run starts a script as a detached process group in the project dir.
func (s *ProjectScriptsService) Run(projectID, scriptID string) (types.ScriptRun, error) {
	return s.RunIn(projectID, scriptID, "")
}

// RunIn is Run for a specific checkout: console.toml is read from, and the
// command runs in, the project folder or the named worktree of it.
func (s *ProjectScriptsService) RunIn(projectID, scriptID, cwd string) (types.ScriptRun, error) {
	project, err := s.projects.Get(projectID)
	if err != nil {
		return types.ScriptRun{}, fmt.Errorf("Project '%s' not found.", projectID)
	}
	root := resolveScriptRoot(project.Path, cwd)
	config, err := s.loadProjectScripts(projectID, root)
	if err != nil {
		return types.ScriptRun{}, err
	}
	var script *types.ProjectScript
	for i := range config.Scripts {
		if config.Scripts[i].ID == scriptID {
			script = &config.Scripts[i]
			break
		}
	}
	if script == nil {
		return types.ScriptRun{}, fmt.Errorf("Script '%s' not found.", scriptID)
	}

	s.mu.Lock()
	candidates := make([]*managedRun, 0, len(s.runs))
	for _, run := range s.runs {
		if run.ProjectID == projectID && run.ScriptID == scriptID && run.root == root {
			candidates = append(candidates, run)
		}
	}
	s.mu.Unlock()
	for _, run := range candidates {
		if run.status() == "running" {
			return types.ScriptRun{}, fmt.Errorf("Script '%s' is already running.", scriptID)
		}
	}

	cmd, err := boxsvc.CommandFor(shellArgvFor(script.Command), root)
	if err != nil {
		return types.ScriptRun{}, err
	}
	cmd.Dir = root
	cmd.Env = boxsvc.WithBoxEnv(s.ports.MarkEnv(BuildScriptEnv()), root)
	cmd.Stdin = nil
	sysproc.OwnGroup(cmd) // own process group
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return types.ScriptRun{}, err
	}
	stderr, err := cmd.StderrPipe()
	if err != nil {
		return types.ScriptRun{}, err
	}
	if err := cmd.Start(); err != nil {
		return types.ScriptRun{}, err
	}

	run := &managedRun{
		ScriptRun: types.ScriptRun{
			RunID: utils.RandomID(), ProjectID: projectID, ScriptID: scriptID,
			Label: script.Label, Persistent: script.Persistent,
			Status: "running", StartedAt: utils.NowISO(),
		},
		root:        root,
		process:     cmd,
		done:        make(chan struct{}),
		subscribers: make(map[chan types.ScriptRunEvent]bool),
	}
	s.mu.Lock()
	s.runs[run.RunID] = run
	s.mu.Unlock()
	s.pruneFinishedRuns(projectID, root)
	run.publish(types.ScriptRunEvent{Type: "status", Status: "running"})

	// Script-run dev servers expose their ports through the registry like
	// any other job owner; on exit the owner is removed so the dropdown
	// updates immediately instead of waiting for the liveness reaper.
	var observe func(text string)
	var clearPorts func()
	if s.ports != nil {
		owner := terminalsvc.PortOwner{Kind: "job", ID: run.RunID}
		projectID := run.ProjectID
		observe = func(text string) {
			s.ports.ObserveOutput(owner, text, projectID)
		}
		clearPorts = func() { s.ports.RemoveOwner(owner) }
	}

	go func() {
		// cmd.Wait must not run until both StdoutPipe/StderrPipe readers
		defer crashreport.Recover()
		// have drained (see os/exec docs); otherwise the run can flip to a
		// terminal status before its output is fully captured.
		var pumps sync.WaitGroup
		pumps.Add(2)
		go func() {
			defer crashreport.Recover()
			defer pumps.Done()
			pumpOutput(run, stdout, "stdout", observe)
		}()
		go func() {
			defer crashreport.Recover()
			defer pumps.Done()
			pumpOutput(run, stderr, "stderr", observe)
		}()
		pumps.Wait()
		err := cmd.Wait()
		code := 0
		if exitErr, ok := err.(*exec.ExitError); ok {
			code = exitErr.ExitCode()
		}
		status := types.ScriptRunStatus("succeeded")
		if code != 0 {
			status = "failed"
		}
		run.finish(status, &code)
		if clearPorts != nil {
			clearPorts()
		}
	}()
	return run.snapshot(), nil
}

func pumpOutput(run *managedRun, file interface{ Read([]byte) (int, error) }, stream string, observe func(string)) {
	buf := make([]byte, 32*1024)
	decoder := terminalsvc.NewUTF8Decoder()
	for {
		n, err := file.Read(buf)
		if n > 0 {
			text := decoder.Decode(buf[:n])
			run.appendOutput(stream, text)
			run.publish(types.ScriptRunEvent{Type: "output", Stream: stream, Text: text})
			if observe != nil {
				observe(text)
			}
		}
		if err != nil {
			return
		}
	}
}

// pruneFinishedRuns drops the oldest finished runs for one checkout so a
// repeatedly restarted script cannot grow the daemon's memory forever.
func (s *ProjectScriptsService) pruneFinishedRuns(projectID, root string) {
	type finishedRun struct {
		id      string
		started string
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	finished := make([]finishedRun, 0)
	for _, run := range s.runs {
		if run.ProjectID != projectID || run.root != root {
			continue
		}
		if run.status() != "running" {
			finished = append(finished, finishedRun{id: run.RunID, started: run.StartedAt})
		}
	}
	if len(finished) <= scriptRunHistoryLimit {
		return
	}
	sort.Slice(finished, func(i, j int) bool { return finished[i].started > finished[j].started })
	for _, run := range finished[scriptRunHistoryLimit:] {
		delete(s.runs, run.id)
	}
}

func (s *ProjectScriptsService) ListRuns(projectID string) []types.ScriptRun {
	return s.listRuns(projectID, nil)
}

// ListRunsIn lists the runs that started in one checkout — the project folder
// or the named worktree (see resolveScriptRoot) — so a client showing a
// worktree's scripts never sees, or adopts, another checkout's runs.
func (s *ProjectScriptsService) ListRunsIn(projectID, cwd string) []types.ScriptRun {
	project, err := s.projects.Get(projectID)
	if err != nil {
		return []types.ScriptRun{}
	}
	root := resolveScriptRoot(project.Path, cwd)
	return s.listRuns(projectID, &root)
}

// listRuns returns the runs oldest first: clients keep the last run they see
// per script. Only a script's latest run carries its output, and only once it
// has finished, because a running script's stream replays the output itself.
func (s *ProjectScriptsService) listRuns(projectID string, root *string) []types.ScriptRun {
	s.mu.Lock()
	runs := make([]*managedRun, 0)
	for _, run := range s.runs {
		if run.ProjectID == projectID && (root == nil || run.root == *root) {
			runs = append(runs, run)
		}
	}
	s.mu.Unlock()
	sort.Slice(runs, func(i, j int) bool { return runs[i].StartedAt < runs[j].StartedAt })
	latest := make(map[string]*managedRun, len(runs))
	for _, run := range runs {
		latest[run.root+"\x00"+run.ScriptID] = run
	}
	out := make([]types.ScriptRun, 0, len(runs))
	for _, run := range runs {
		run.mu.Lock()
		item := run.ScriptRun
		if item.Status != "running" && latest[run.root+"\x00"+run.ScriptID] == run {
			item.Stdout, item.Stderr = string(run.out.tail()), string(run.err.tail())
		}
		run.mu.Unlock()
		out = append(out, item)
	}
	return out
}

func (s *ProjectScriptsService) GetRun(projectID, runID string) *types.ScriptRun {
	s.mu.Lock()
	run := s.runs[runID]
	s.mu.Unlock()
	if run == nil || run.ProjectID != projectID {
		return nil
	}
	snap := run.snapshot()
	return &snap
}

// Stop asks a run to end and returns at once. The run stays "running" until
// its processes are gone, so a second copy cannot start beside a script that is
// slow to stop or ignores SIGTERM; that one is killed after scriptStopGrace.
func (s *ProjectScriptsService) Stop(projectID, runID string) bool {
	s.mu.Lock()
	run := s.runs[runID]
	s.mu.Unlock()
	if run == nil || run.ProjectID != projectID {
		return false
	}
	if !run.beginStop() {
		return run.status() == "running"
	}
	go func() {
		defer crashreport.Recover()
		run.awaitStop(scriptStopGrace)
	}()
	return true
}

// beginStop sends SIGTERM to the run's process group, once.
func (r *managedRun) beginStop() bool {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.Status != "running" || r.stopping {
		return false
	}
	r.stopping = true
	sysproc.TermTree(r.process.Process.Pid)
	return true
}

// awaitStop kills the process group if it outlives grace, then settles the run
// even when something outside the group still holds its pipes.
func (r *managedRun) awaitStop(grace time.Duration) {
	if r.waitDone(grace) {
		return
	}
	// The run is not reaped yet, so the pid is still this script's.
	sysproc.KillTree(r.process.Process.Pid)
	if !r.waitDone(scriptPipeGrace) {
		r.finish("stopped", nil)
	}
}

// AnyRunning reports whether a managed script is still running.
func (s *ProjectScriptsService) AnyRunning() bool {
	s.mu.Lock()
	runs := make([]*managedRun, 0, len(s.runs))
	for _, run := range s.runs {
		runs = append(runs, run)
	}
	s.mu.Unlock()
	for _, run := range runs {
		if run.status() == "running" {
			return true
		}
	}
	return false
}

// StopAll terminates every running managed script (server shutdown).
func (s *ProjectScriptsService) StopAll() {
	s.mu.Lock()
	runs := make([]*managedRun, 0, len(s.runs))
	for _, run := range s.runs {
		runs = append(runs, run)
	}
	s.mu.Unlock()
	var wg sync.WaitGroup
	for _, run := range runs {
		run.beginStop()
		wg.Go(func() {
			if run.status() == "running" {
				run.awaitStop(scriptShutdownGrace)
			}
		})
	}
	wg.Wait()
}

// Subscribe replays current status + buffered output, then streams live
// events until the run finishes. Returns the event channel or nil.
func (s *ProjectScriptsService) Subscribe(projectID, runID string) (chan types.ScriptRunEvent, bool) {
	s.mu.Lock()
	run := s.runs[runID]
	s.mu.Unlock()
	if run == nil || run.ProjectID != projectID {
		return nil, false
	}

	// Register and seed under the run lock: a run that finishes in between
	// would never send this subscriber its exit event.
	run.mu.Lock()
	snap := run.ScriptRun
	snap.Stdout, snap.Stderr = string(run.out.tail()), string(run.err.tail())
	ch := make(chan types.ScriptRunEvent, 256)
	ch <- types.ScriptRunEvent{Type: "status", Status: snap.Status}
	if snap.Stdout != "" {
		ch <- types.ScriptRunEvent{Type: "output", Stream: "stdout", Text: snap.Stdout}
	}
	if snap.Stderr != "" {
		ch <- types.ScriptRunEvent{Type: "output", Stream: "stderr", Text: snap.Stderr}
	}
	if snap.Status != "running" {
		ch <- types.ScriptRunEvent{Type: "exit", Status: snap.Status, ExitCode: snap.ExitCode}
		close(ch)
		run.mu.Unlock()
		return ch, true
	}
	run.subscribers[ch] = true
	run.mu.Unlock()
	return ch, true
}

func (s *ProjectScriptsService) Unsubscribe(projectID, runID string, ch chan types.ScriptRunEvent) {
	s.mu.Lock()
	run := s.runs[runID]
	s.mu.Unlock()
	if run == nil {
		return
	}
	run.mu.Lock()
	delete(run.subscribers, ch)
	run.mu.Unlock()
}

// IsRunning reports whether the run is still live (stream termination).
func (s *ProjectScriptsService) IsRunning(projectID, runID string) bool {
	s.mu.Lock()
	run := s.runs[runID]
	s.mu.Unlock()
	return run != nil && run.ProjectID == projectID && run.status() == "running"
}

// OutputChunk is one page of a run's output: Text covers [From, Next) of the
// stream, Next is the cursor to pass back, and Truncated reports that bytes
// before the requested cursor were already trimmed from the buffer.
type OutputChunk struct {
	Text      string `json:"text"`
	From      int64  `json:"from"`
	Next      int64  `json:"next"`
	Truncated bool   `json:"truncated"`
}

// ReadOutput returns up to limit bytes of a run's stream ("stdout" or
// "stderr") starting at the absolute offset cursor. Cursors count every byte
// the run ever wrote, so they stay valid as the 256KB buffer trims its head;
// a cursor that fell off the head resumes at the oldest retained byte and
// sets Truncated.
func (s *ProjectScriptsService) ReadOutput(projectID, runID, stream string, cursor int64, limit int) (*OutputChunk, error) {
	s.mu.Lock()
	run := s.runs[runID]
	s.mu.Unlock()
	if run == nil || run.ProjectID != projectID {
		return nil, fmt.Errorf("run %q not found", runID)
	}
	if stream != "stdout" && stream != "stderr" {
		return nil, fmt.Errorf("stream must be \"stdout\" or \"stderr\"")
	}
	if cursor < 0 {
		cursor = 0
	}
	if limit <= 0 || limit > scriptMaxOutput {
		limit = scriptMaxOutput
	}
	run.mu.Lock()
	tail := &run.out
	if stream == "stderr" {
		tail = &run.err
	}
	buf, total := string(tail.tail()), tail.total
	run.mu.Unlock()

	start := total - int64(len(buf)) // absolute offset of buf[0]
	out := &OutputChunk{From: cursor}
	if cursor < start {
		out.Truncated = true
		cursor = start
		out.From = start
	}
	if cursor >= total {
		out.Next = total
		return out, nil
	}
	begin := int(cursor - start)
	end := begin + limit
	if end > len(buf) {
		end = len(buf)
	}
	out.Text = buf[begin:end]
	out.Next = cursor + int64(end-begin)
	return out, nil
}
