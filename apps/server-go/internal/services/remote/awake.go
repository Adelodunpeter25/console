package remote

import (
	"os"
	"os/exec"
	"runtime"
	"strconv"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
)

// awake keeps the machine from sleeping while it works for another server. It
// is best effort: closing a laptop's lid can still put it to sleep.
type awake struct {
	mu   sync.Mutex
	held func()
}

func (a *awake) set(on bool) {
	a.mu.Lock()
	defer a.mu.Unlock()
	switch {
	case on && a.held == nil:
		a.held = stayAwake()
	case !on && a.held != nil:
		a.held()
		a.held = nil
	}
}

// stayAwake holds the machine awake until the returned func is called. The
// helpers watch this process, so a crash does not leave them running.
func stayAwake() func() {
	pid := strconv.Itoa(os.Getpid())
	var args []string
	switch runtime.GOOS {
	case "darwin":
		args = []string{"caffeinate", "-i", "-w", pid}
	case "linux":
		args = []string{"systemd-inhibit", "--what=sleep:idle", "--who=Console", "--why=Working for another of your servers", "tail", "--pid=" + pid, "-f", "/dev/null"}
	default:
		return stayAwakeNative()
	}
	cmd := exec.Command(args[0], args[1:]...)
	sysproc.OwnGroup(cmd)
	if err := cmd.Start(); err != nil {
		return func() {}
	}
	done := make(chan struct{})
	go func() {
		defer crashreport.Recover()
		_ = cmd.Wait()
		close(done)
	}()
	return func() {
		select {
		case <-done:
		default:
			sysproc.KillTree(cmd.Process.Pid)
		}
	}
}
