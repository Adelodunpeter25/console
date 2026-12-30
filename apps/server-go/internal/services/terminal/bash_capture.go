// Synchronous subprocess runner (bash tool's non-background path). Captures stdout/stderr
// with a hard byte cap, keeps draining past the cap so the child still
// exits normally, and tree-kills on timeout or context cancellation.
package terminal

import (
	"context"
	"io"
	"os/exec"
	"strings"
	"sync"
	"time"

	boxsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/secrets"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
)

// captureBufPool reuses the 32 KiB drain buffers allocated per stream per
// command. Agent tools spawn constantly; pooling removes two large
// allocations (stdout+stderr) from every call. Buffers are reset to full
// length on Get and returned on every exit path of the drain loops.
var captureBufPool = sync.Pool{New: func() any { b := make([]byte, 32*1024); return &b }}

func getCaptureBuf() []byte {
	b := captureBufPool.Get().(*[]byte)
	if len(*b) != 32*1024 {
		*b = make([]byte, 32*1024)
	}
	return *b
}

func putCaptureBuf(b []byte) { captureBufPool.Put(&b) }

const bashCaptureDefaultMaxBytes = 10 * 1024 * 1024

// SpawnCaptureOptions configures one synchronous command run.
type SpawnCaptureOptions struct {
	Cwd       string
	Env       []string
	TimeoutMs int
	MaxBytes  int
}

// SpawnCaptureResult is the outcome of one synchronous command run.
type SpawnCaptureResult struct {
	Stdout   string
	Stderr   string
	ExitCode int
	Killed   bool // terminated by timeout or ctx cancellation
	Aborted  bool // specifically terminated by ctx cancellation
	// Truncated reports a stream that lost output to the byte cap.
	StdoutTruncated, StderrTruncated bool
	// Spill files with the output a truncated stream lost, when it was saved.
	StdoutSpill, StderrSpill string
}

// readCapped drains r fully, retaining up to maxBytes. Early termination
// (timeout/ctx cancel) happens via killing the process, which closes the
// pipe and unblocks Read with EOF — not via a cancellation channel here.
func readCapped(r io.Reader, maxBytes int) (output string, truncated bool) {
	decoder := newUTF8Decoder()
	buf := getCaptureBuf()
	defer putCaptureBuf(buf)
	var out strings.Builder
	var hide secrets.Stream
	total := 0
	for {
		n, err := r.Read(buf)
		if n > 0 {
			chunk := buf[:n]
			prevTotal := total
			total += n
			if prevTotal < maxBytes {
				keep := maxBytes - prevTotal
				if keep > len(chunk) {
					keep = len(chunk)
				}
				out.WriteString(hide.Write(decoder.decode(chunk[:keep])))
			}
			// Over budget: keep draining without retaining, so the pipe
			// never blocks and the child can still exit normally.
		}
		if err != nil {
			if total > maxBytes {
				// What is still held back may be a secret that the cap cut short.
				return out.String(), true
			}
			out.WriteString(hide.Write(decoder.Flush()) + hide.Flush())
			return out.String(), false
		}
	}
}

// SpawnCapture runs argv synchronously, returning captured output and the
// exit code. ctx cancellation tree-kills the process and marks Aborted.
func SpawnCapture(ctx context.Context, argv []string, opts SpawnCaptureOptions) SpawnCaptureResult {
	maxBytes := opts.MaxBytes
	if maxBytes <= 0 {
		maxBytes = bashCaptureDefaultMaxBytes
	}
	cmd, err := boxsvc.CommandFor(argv, opts.Cwd)
	if err != nil {
		return SpawnCaptureResult{Stderr: "[Process error: " + err.Error() + "]", ExitCode: 1}
	}
	cmd.Dir = opts.Cwd
	cmd.Env = boxsvc.WithBoxEnv(opts.Env, opts.Cwd)
	sysproc.OwnGroup(cmd)

	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return SpawnCaptureResult{Stderr: "[Process error: " + err.Error() + "]", ExitCode: 1}
	}
	stderr, err := cmd.StderrPipe()
	if err != nil {
		return SpawnCaptureResult{Stderr: "[Process error: " + err.Error() + "]", ExitCode: 1}
	}
	if err := cmd.Start(); err != nil {
		return SpawnCaptureResult{Stderr: "[Process error: " + err.Error() + "]", ExitCode: 1}
	}

	done := make(chan struct{})
	var timedOut, aborted bool
	var mu sync.Mutex

	terminate := func() {
		if cmd.Process == nil {
			return
		}
		pid := cmd.Process.Pid
		safeKillGroup(pid)
		// safeKillGroup escalates to SIGKILL after 300ms, but a grandchild
		// that re-parented outside this process group (e.g. a double-forked
		// daemon) can still hold the stdout/stderr pipe fds open — the
		// tracked process is dead, yet readCapped's Read() below never sees
		// EOF, wg.Wait() never returns, and SpawnCapture (and whatever
		// turn/session is waiting on it) hangs forever. Force-close our
		// read ends shortly after the kill so a stray fd holder can never
		// wedge the caller past this bound; Close unblocks a concurrent
		// blocking Read with an error.
		time.AfterFunc(time.Second, func() {
			_ = stdout.Close()
			_ = stderr.Close()
		})
	}

	var timer *time.Timer
	if opts.TimeoutMs > 0 {
		timer = time.AfterFunc(time.Duration(opts.TimeoutMs)*time.Millisecond, func() {
			mu.Lock()
			timedOut = true
			mu.Unlock()
			terminate()
		})
	}

	ctxDone := ctx.Done()
	go func() {
		defer crashreport.Recover()
		select {
		case <-ctxDone:
			mu.Lock()
			aborted = true
			mu.Unlock()
			terminate()
		case <-done:
		}
	}()

	var stdoutText, stderrText string
	var stdoutCut, stderrCut bool
	var wg sync.WaitGroup
	wg.Add(2)
	go func() {
		defer crashreport.Recover()
		defer wg.Done()
		stdoutText, stdoutCut = readCapped(stdout, maxBytes)
	}()
	go func() {
		defer crashreport.Recover()
		defer wg.Done()
		stderrText, stderrCut = readCapped(stderr, maxBytes)
	}()
	wg.Wait()
	close(done)
	if timer != nil {
		timer.Stop()
	}

	waitErr := cmd.Wait()
	exitCode := 0
	if waitErr != nil {
		if exitErr, ok := waitErr.(*exec.ExitError); ok {
			exitCode = exitErr.ExitCode()
		} else {
			exitCode = 1
		}
	}

	mu.Lock()
	defer mu.Unlock()
	return SpawnCaptureResult{
		Stdout: stdoutText, Stderr: stderrText, ExitCode: exitCode,
		Killed: timedOut || aborted, Aborted: aborted,
		StdoutTruncated: stdoutCut, StderrTruncated: stderrCut,
	}
}
