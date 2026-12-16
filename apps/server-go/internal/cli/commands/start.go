package commands

import (
	"fmt"
	"net"
	"net/http"
	"os"
	"os/exec"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cli/daemon"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/sysproc"
)

// StartOptions configures start: port/host save-and-reuse and daemon
// background vs foreground.
type StartOptions struct {
	Port   string
	Host   string
	Daemon bool
	Dev    bool
	// Pair prints a pairing code (and waits for the tunnel) after the daemon
	// is up. A fresh start wants it; restart and upgrade do not - the device
	// is already paired, and minting a grant plus rendering a QR is not free.
	Pair bool
}

// serverLaunch is how to spawn the server process.
type serverLaunch struct {
	cmd       string
	args      []string
	serveSelf bool
}

// resolveServerLaunch resolves how the server is launched: the CLI binary
// re-executes itself as the server (CONSOLE_SERVE=1), with an explicit
// CONSOLE_SERVER_BIN path as an escape hatch.
func resolveServerLaunch() (serverLaunch, error) {
	if envBin := os.Getenv("CONSOLE_SERVER_BIN"); envBin != "" {
		return serverLaunch{cmd: envBin}, nil
	}
	exe, err := os.Executable()
	if err != nil {
		return serverLaunch{}, fmt.Errorf("resolve server binary: %w", err)
	}
	return serverLaunch{cmd: exe, serveSelf: true}, nil
}

// waitHealthy blocks until the server answers /health on host:port, the
// process exits, or the deadline passes. The exit error is returned so the
// caller can report why the start failed; a timeout returns nil (the daemon is
// running, just slow to answer).
//
// A wildcard bind ("0.0.0.0", "::", empty) is probed over loopback: that is the
// same server, and it is always reachable from here.
func waitHealthy(host, port string, childPid int, exited <-chan error) error {
	switch host {
	case "", "0.0.0.0", "::", "[::]":
		host = "127.0.0.1"
	}
	url := "http://" + net.JoinHostPort(host, port) + "/health"
	client := &http.Client{Timeout: 500 * time.Millisecond}
	deadline := time.Now().Add(10 * time.Second)
	for time.Now().Before(deadline) {
		select {
		case err := <-exited:
			if err == nil {
				err = fmt.Errorf("daemon exited")
			}
			return err
		default:
		}
		if resp, err := client.Get(url); err == nil {
			resp.Body.Close()
			// A healthy endpoint is not proof this child is serving it: an
			// older daemon on the same port answers the probe while the new
			// process dies of "address already in use". Only a live child
			// makes the answer ours.
			select {
			case err := <-exited:
				if err == nil {
					err = fmt.Errorf("daemon exited")
				}
				return err
			default:
			}
			if !sysproc.Alive(childPid) {
				return fmt.Errorf("daemon exited before it could serve")
			}
			return nil
		}
		time.Sleep(50 * time.Millisecond)
	}
	return nil
}

// mergedEnv returns the daemon environment: ~/.console/env under explicit
// process env (which always wins), plus the given overrides.
func mergedEnv(overrides map[string]string) []string {
	merged := daemon.LoadEnvFile()
	for _, kv := range os.Environ() {
		for i := 0; i < len(kv); i++ {
			if kv[i] == '=' {
				merged[kv[:i]] = kv[i+1:]
				break
			}
		}
	}
	for k, v := range overrides {
		merged[k] = v
	}
	env := make([]string, 0, len(merged))
	for k, v := range merged {
		env = append(env, k+"="+v)
	}
	return env
}

// StartDaemon launches the server as a background daemon or in the
// foreground, saving port/host so a later bare `start` reuses them.
func StartDaemon(options StartOptions) error {
	// Pin the storage mode explicitly: --dev wins, then an explicit
	// CONSOLE_ENV, otherwise production. Set before any dir resolution so
	// pid/config paths and the spawned server agree.
	if options.Dev {
		_ = os.Setenv("CONSOLE_ENV", "dev")
	} else if os.Getenv("CONSOLE_ENV") == "" {
		_ = os.Setenv("CONSOLE_ENV", "production")
	}

	status := daemon.GetStatus()
	if status.Running {
		fmt.Printf("Daemon is already running (PID: %d)\n", status.Pid)
		// The address a client should use, not the bind address.
		fmt.Printf("Server: %s\n", publicBaseURL(status.Dir))
		fmt.Printf("Uptime: %s\n", status.Uptime)
		os.Exit(1)
	}

	// CLI flag > env > saved config > default. A bare `start` reuses the
	// saved port/host instead of silently resetting to 3000.
	saved := daemon.LoadConfig(daemon.ConsoleDir())
	port, host := daemon.ResolvePortHost(options.Port, options.Host, saved)
	reusedPort := options.Port == "" && os.Getenv("PORT") == ""
	reusedHost := options.Host == "" && os.Getenv("HOST") == ""
	if err := daemon.SaveConfig(daemon.Config{Port: port, Host: host, LogLevel: "info"}); err != nil {
		return fmt.Errorf("save config: %w", err)
	}
	if err := daemon.EnsureConsoleDir(); err != nil {
		return err
	}
	if reusedPort || reusedHost {
		fmt.Printf("Using saved config from ~/.console/config.json (port %s, host %s).\n", port, host)
	}

	fileEnv := daemon.LoadEnvFile()
	firecrawlStatus := "Firecrawl: no API key (keyless mode) — run 'console env' to add one"
	if os.Getenv("FIRECRAWL_API_KEY") != "" || fileEnv["FIRECRAWL_API_KEY"] != "" {
		firecrawlStatus = "Firecrawl: API key configured"
	}

	launch, err := resolveServerLaunch()
	if err != nil {
		return err
	}

	overrides := map[string]string{
		"PORT": port, "HOST": host, "CONSOLE_DAEMON": "true",
	}

	if launch.serveSelf {
		overrides["CONSOLE_SERVE"] = "1"
	}
	env := mergedEnv(overrides)

	if options.Daemon {
		fmt.Println("Starting console agent daemon...")
		fmt.Printf("Mode: %s (storage: %s)\n", daemon.ResolveMode(), daemon.ConsoleDir())
		fmt.Printf("Port: %s\n", port)
		fmt.Printf("Host: %s\n", host)
		fmt.Println(firecrawlStatus)

		logFile, err := daemon.OpenLogFile()
		if err != nil {
			return fmt.Errorf("open log file: %w", err)
		}
		defer logFile.Close()

		child := exec.Command(launch.cmd, launch.args...)
		child.Env = env
		child.Stdin = nil
		child.Stdout = logFile
		child.Stderr = logFile
		child.SysProcAttr = detachedProcAttr()
		if err := child.Start(); err != nil {
			return fmt.Errorf("spawn daemon: %w", err)
		}
		pid := child.Process.Pid
		// Reap in the background: Wait both collects the exit status and
		// prevents a zombie (a zombie still answers kill(pid, 0), which
		// would fake a "running" daemon). The buffered channel never blocks
		// the reaper; the select below (then the cleanup watcher) drains it.
		exited := make(chan error, 1)
		go func() {
			defer crashreport.Recover()
			exited <- child.Wait()
		}()

		// Wait for the server to answer /health instead of sleeping a fixed
		// second: a healthy daemon is usually listening well before that, and
		// one that dies is reported as soon as its process exits.
		if err := waitHealthy(host, port, pid, exited); err != nil {
			fmt.Printf("Daemon exited during startup: %v\n", err)
			fmt.Println("❌ Failed to start daemon")
			os.Exit(1)
		}
		// Keep draining so a later daemon exit is reaped (stale pid files
		// are cleared lazily by GetStatus).
		go func() {
			defer crashreport.Recover()
			<-exited
		}()

		if err := daemon.WritePidFile(pid); err != nil {
			return fmt.Errorf("write pid file: %w", err)
		}
		fmt.Printf("Daemon started successfully (PID: %d)\n", pid)
		// The address a client should use, not the bind address: a wildcard
		// bind or a tunnel means the two differ.
		fmt.Printf("Server: %s\n", publicBaseURL(daemon.ConsoleDir()))
		// The pairing block is printed after the daemon is confirmed up, so
		// the grant it carries is one the running server will honour. Only on
		// request: minting a grant and drawing a QR writes to the database,
		// and 'console pair' is the command that exists for exactly this.
		if options.Pair {
			WaitForRemote(daemon.ConsoleDir(), 15*time.Second)
			PrintPairing(daemon.ConsoleDir())
		} else {
			fmt.Println("Pair a device with 'console pair'.")
		}
		fmt.Println("Logs: ~/.console/logs/daemon.log")
		fmt.Println("Run 'console logs' to view logs")
		fmt.Println("Run 'console stop' to stop the daemon")
		return nil
	}

	fmt.Println("Starting console agent in foreground...")
	fmt.Printf("Port: %s\n", port)
	fmt.Printf("Host: %s\n", host)
	fmt.Println(firecrawlStatus)

	child := exec.Command(launch.cmd, launch.args...)
	child.Env = env
	child.Stdin = os.Stdin
	child.Stdout = os.Stdout
	child.Stderr = os.Stderr
	// Start the server first so its tunnel exists when the pairing details
	// are printed; the grant is one the running server will honour.
	if err := child.Start(); err != nil {
		return fmt.Errorf("start server: %w", err)
	}
	if options.Pair {
		WaitForRemote(daemon.ConsoleDir(), 15*time.Second)
		PrintPairing(daemon.ConsoleDir())
	}
	fmt.Println("Press Ctrl+C to stop")
	_ = child.Wait()
	os.Exit(0)
	return nil
}
