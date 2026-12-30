// Spike for boat.dev sandbox support: create or resume a no-env sandbox, stage
// a GitHub project by cloning it (or upload a local folder as one tar.gz), run
// a command, report usage and phase timings, then clean up.
//
//	BOAT_API_KEY=boat_... go -C apps/server-go run ./cmd/boatspike probe <project-folder>
package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/boat"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

func main() {
	command := flag.String("command", "pwd && ls -la && (git status --short | head -20)", "command to run in the sandbox")
	machineType := flag.String("type", "default", "boat machine size: small, default, large, xlarge")
	ttl := flag.Int("ttl", 600, "auto-stop TTL in seconds")
	stopOnly := flag.Bool("stop", false, "stop (archive) instead of deleting")
	keep := flag.Bool("keep", false, "leave the sandbox running for inspection")
	deleteAfter := flag.Bool("delete", false, "delete even when resuming")
	resumeID := flag.String("resume", "", "resume an existing archived sandbox instead of creating one")
	failFast := flag.Bool("fail-fast", true, "fail fast in ~1.5s when no warm machine is available")
	stream := flag.Bool("stream", false, "use the streaming NDJSON command channel")
	existingCwd := flag.String("cwd", "", "existing /home/user-relative workdir; skip staging (for resume)")
	cloneDepth := flag.Int("clone-depth", 100, "git clone --depth for GitHub projects; 0 = full history")
	flag.Parse()

	if flag.NArg() != 2 || flag.Arg(0) != "probe" {
		fmt.Fprintln(os.Stderr, "usage: boatspike probe <project-folder>")
		os.Exit(2)
	}
	source, err := filepath.Abs(flag.Arg(1))
	if err != nil {
		fail(err)
	}
	client, err := boat.NewClient(os.Getenv("BOAT_API_KEY"), os.Getenv("BOAT_API_BASE"))
	if err != nil {
		fail(err)
	}
	if err := probe(context.Background(), client, source, *command, *machineType, *ttl,
		*stopOnly, *keep, *deleteAfter, *resumeID, *failFast, *stream, *existingCwd, *cloneDepth); err != nil {
		fail(err)
	}
}

type archiveResult struct {
	path string
	size int64
	err  error
}

func probe(ctx context.Context, client *boat.Client, source, command, machineType string, ttl int,
	stopOnly, keep, deleteAfter bool, resumeID string, failFast, stream bool, existingCwd string, depth int) error {
	cwd := existingCwd
	if cwd == "" {
		cwd = "console/" + utils.RandomCodename()
	}
	marker := "/tmp/console-boatspike-" + utils.RandomCodename() + ".txt"
	var id string

	if resumeID != "" {
		t0 := time.Now()
		sb, err := client.Resume(ctx, resumeID)
		if err != nil {
			return fmt.Errorf("resume sandbox: %w", err)
		}
		id = sb.ID
		fmt.Printf("resumed sandbox %s in %s (state %s)\n", id, time.Since(t0).Round(time.Millisecond), sb.State)
	} else {
		t0 := time.Now()
		sec := ttl
		var sb *boat.Sandbox
		var err error
		for attempt := range 5 {
			sb, err = client.Create(ctx, boat.CreateOptions{
				IdempotencyKey: "console-boatspike-" + utils.RandomCodename() + fmt.Sprint(time.Now().UnixNano()),
				Type:           machineType,
				TTLSeconds:     &sec,
				Labels:         map[string]string{"console_spike": "boatspike"},
				FailFast:       failFast,
				Files:          map[string]string{marker: "ok\n"},
			})
			if err == nil {
				break
			}
			var apiErr *boat.APIError
			if !failFast || !errors.As(err, &apiErr) || apiErr.Code != "no_ready_machine" || attempt == 4 {
				return fmt.Errorf("create sandbox: %w", err)
			}
			select {
			case <-ctx.Done():
				return ctx.Err()
			case <-time.After(2 * time.Second):
			}
		}
		id = sb.ID
		fmt.Printf("created sandbox %s in %s (type %s, state %s, noEnv true)\n",
			id, time.Since(t0).Round(time.Millisecond), machineType, sb.State)
	}

	cleanup := "delete"
	if resumeID != "" {
		cleanup = "keep"
	}
	if stopOnly {
		cleanup = "stop"
	}
	if keep {
		cleanup = "keep"
	}
	if deleteAfter {
		cleanup = "delete"
	}
	defer func() {
		var err error
		switch cleanup {
		case "stop":
			err = client.Stop(context.Background(), id)
		case "delete":
			err = client.Delete(context.Background(), id)
		}
		if err != nil {
			fmt.Fprintf(os.Stderr, "cleanup (%s) failed: %v\n", cleanup, err)
			return
		}
		if cleanup != "keep" {
			fmt.Printf("PASS cleanup (%s)\n", cleanup)
		} else {
			fmt.Printf("kept sandbox %s (delete with -delete when done)\n", id)
		}
	}()

	var repoURL string
	var archiveCh chan archiveResult
	if existingCwd == "" {
		var err error
		repoURL, err = boat.LocalGitHubURL(source)
		if err != nil {
			return err
		}
		// Compression runs while boat boots the machine; both paths overlap.
		if repoURL == "" {
			archiveCh = make(chan archiveResult, 1)
			go func() {
				path, size, err := boat.PrepareArchive(source, cwd)
				archiveCh <- archiveResult{path, size, err}
			}()
		}
	}

	tReady := time.Now()
	ready, err := client.WaitReady(ctx, id, 2*time.Minute)
	if err != nil {
		return fmt.Errorf("wait ready: %w", err)
	}
	fmt.Printf("PASS ready in %s (state %s, hydrated %v)\n",
		time.Since(tReady).Round(time.Millisecond), ready.State, ready.Hydrated)

	if existingCwd == "" {
		tStage := time.Now()
		if repoURL != "" {
			if err := client.CloneFromGitHub(ctx, id, repoURL, cwd, depth); err != nil {
				return fmt.Errorf("clone %s: %w", repoURL, err)
			}
			fmt.Printf("PASS cloned %s to /home/user/%s in %s\n", repoURL, cwd, time.Since(tStage).Round(time.Millisecond))
		} else {
			archive := <-archiveCh
			if archive.err != nil {
				return fmt.Errorf("prepare archive: %w", archive.err)
			}
			defer os.Remove(archive.path)
			if err := client.InstallArchive(ctx, id, archive.path, cwd, archive.size); err != nil {
				return fmt.Errorf("stage project: %w", err)
			}
			fmt.Printf("PASS staged %s (%.1f MiB) to /home/user/%s in %s\n",
				source, float64(archive.size)/(1<<20), cwd, time.Since(tStage).Round(time.Millisecond))
		}
	}

	if resumeID != "" {
		if err := client.WriteText(ctx, id, marker, "ok\n"); err != nil {
			return fmt.Errorf("write marker: %w", err)
		}
	}

	fullCommand := "cat '" + marker + "' && " + command
	opts := boat.CommandOptions{Command: fullCommand, Cwd: cwd, TimeoutSeconds: 120}
	tCmd := time.Now()
	var res *boat.CommandResult
	if stream {
		var stdout, stderr string
		err = client.StreamCommand(ctx, id, opts, func(frame boat.StreamFrame) error {
			switch frame.Type {
			case "stdout":
				stdout += frame.Data
			case "stderr":
				stderr += frame.Data
			case "exit":
				code := frame.ExitCode
				res = &boat.CommandResult{ExitCode: code, Stdout: stdout, Stderr: stderr, TimedOut: frame.TimedOut}
			}
			return nil
		})
		if err != nil {
			return fmt.Errorf("stream command: %w", err)
		}
		if res == nil {
			return fmt.Errorf("stream ended without an exit frame")
		}
	} else {
		res, err = client.RunCommand(ctx, id, opts)
		if err != nil {
			return fmt.Errorf("run command: %w", err)
		}
	}
	if err := boat.CheckResult(res); err != nil {
		return fmt.Errorf("command failed: %w", err)
	}
	fmt.Printf("PASS command in %s\nstdout:\n%s", time.Since(tCmd).Round(time.Millisecond), res.Stdout)
	if res.Stderr != "" {
		fmt.Printf("stderr:\n%s", res.Stderr)
	}

	usage, err := client.Usage(ctx, id)
	if err != nil {
		return fmt.Errorf("usage: %w", err)
	}
	fmt.Printf("usage: %.0f billable seconds, $%.6f (running %v)\n", usage.Seconds, usage.Dollars, usage.Running)
	return nil
}

func fail(err error) {
	fmt.Fprintln(os.Stderr, "FAIL:", err)
	os.Exit(1)
}
