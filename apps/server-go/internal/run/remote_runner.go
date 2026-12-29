package run

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"time"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/codemode"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	githubauth "github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browseruse"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/cua"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/simuse"
	terminalsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/terminal"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// remoteRunner runs tools on this server for chats that live on another one.
// Its jobs are kept apart from this server's own: they announce nothing here
// and open no ports.
type remoteRunner struct {
	s      *Service
	jobs   *terminalsvc.BashJobManager
	hidden []string
}

// RemoteRunner is what the account's other servers reach once this server lets
// them in.
func (s *Service) RemoteRunner() remote.Runner {
	r := &remoteRunner{s: s, jobs: terminalsvc.NewBashJobManager(nil), hidden: consoleFolders()}
	r.jobs.Wrap = func(argv []string) []string {
		argv, _ = box.Hide(argv, r.hidden)
		return argv
	}
	return r
}

// consoleFolders are the places Console and its desktop app keep sign-ins,
// which nothing sent by another server may read or change.
func consoleFolders() []string {
	home, _ := os.UserHomeDir()
	dirs := []string{utils.ConsoleStorageDir(), filepath.Join(home, ".console"), filepath.Join(home, ".console-dev"), utils.GitHubCredentialsPath()}
	if dir := os.Getenv("CONSOLE_STATE_DIR"); dir != "" {
		dirs = append(dirs, dir)
	}
	var config string
	names := []string{"Console", "Console Dev"}
	switch runtime.GOOS {
	case "darwin":
		config = filepath.Join(home, "Library", "Application Support")
	case "windows":
		config = os.Getenv("APPDATA")
	default:
		names = []string{"console", "console-dev"}
		if config = os.Getenv("XDG_CONFIG_HOME"); config == "" {
			config = filepath.Join(home, ".config")
		}
	}
	for _, name := range names {
		dirs = append(dirs, filepath.Join(config, name))
	}
	return dirs
}

// RemoteFacts reports whether Plan mode commands and screen control work on
// this server, and whether commands are kept out of Console's folders.
func (s *Service) RemoteFacts() (sandbox, screen, protected bool) {
	_, err := s.cuaManager.Driver()
	// Root can undo what hides the folders.
	return tools.SandboxAvailable(), err == nil, box.CanHide() && os.Geteuid() != 0
}

// remotePlanTools is all a Plan mode chat may run on another server.
// github and mcp refuse what changes something themselves, as they do here.
var remotePlanTools = []string{"readFile", "listDir", "glob", "grep", "viewMedia", "bash", "webFetch", "webSearch", "github", "githubReset", "mcp"}

func (r *remoteRunner) tools(e remote.Exec, mode permissions.Mode) ([]tools.Tool, error) {
	images := tools.ViewMediaOptions{Cwd: e.Dir, CanSeeImages: true, SupportsPdfInput: true}
	switch e.Tool {
	case "readFile":
		return []tools.Tool{tools.NewReadFileTool(tools.ReadFileOptions{CanSeeImages: true, Cwd: e.Dir})}, nil
	case "listDir":
		return []tools.Tool{tools.NewListDirTool(e.Dir)}, nil
	case "glob":
		return []tools.Tool{tools.NewGlobTool(e.Dir)}, nil
	case "grep":
		return []tools.Tool{tools.NewGrepTool(e.Dir)}, nil
	case "viewMedia":
		return []tools.Tool{tools.NewViewMediaTool(images)}, nil
	case "bash":
		if mode != permissions.PlanMode {
			return []tools.Tool{tools.NewBashToolWithCwd(r.jobs, e.Dir, e.Owner)}, nil
		}
		// On its own server Plan mode runs commands even without a sandbox. A
		// chat on another machine gets no such benefit of the doubt.
		if !tools.SandboxAvailable() {
			return nil, errors.New("that server cannot run commands read-only, so plan mode can only read and search files there")
		}
		return []tools.Tool{tools.NewPlanModeBashToolWithCwd(r.jobs, e.Dir, e.Owner)}, nil
	case "bashJob":
		return []tools.Tool{tools.NewBashJobTool(r.jobs, e.Owner)}, nil
	case "writeFile":
		return []tools.Tool{tools.NewWriteFileTool(e.Dir)}, nil
	case "editFile":
		return []tools.Tool{tools.NewEditFileTool(e.Dir)}, nil
	case "batchWrite":
		return []tools.Tool{tools.NewBatchWriteTool(e.Dir)}, nil
	case "browser", "browserReset":
		registry := tools.NewRegistry()
		_, err := browseruse.NewLoader(r.s.browseruseManager, e.Owner, r.s.browserManager.HandlerFor(e.Owner)).Load(registry)
		return registry.Tools(), err
	case "webFetch":
		return []tools.Tool{tools.Fetch}, nil
	case "webSearch":
		return []tools.Tool{tools.WebSearch}, nil
	case "github":
		return []tools.Tool{github.NewGuestGitHubTool(r.s.githubManager, e.Owner, e.Repo, func() string { return string(mode) })}, nil
	case "githubReset":
		return []tools.Tool{github.NewGitHubResetTool(r.s.githubManager, e.Owner)}, nil
	case "sim":
		return []tools.Tool{simuse.NewGuestSimTool(r.s.simManager, e.Owner)}, nil
	case "simReset":
		return []tools.Tool{simuse.NewSimResetTool(r.s.simManager, e.Owner)}, nil
	case "computer", "computerReset":
		registry := tools.NewRegistry()
		_, err := cua.NewLoader(r.s.cuaManager, e.Owner).Load(registry)
		return registry.Tools(), err
	}
	return nil, fmt.Errorf("%s does not run on another server", e.Tool)
}

// Exec runs a tool. The sign-ins Console keeps here never leave with its answer.
func (r *remoteRunner) Exec(ctx context.Context, e remote.Exec) (remote.Result, error) {
	out, err := r.exec(ctx, e)
	out.Content, out.Data = []byte(r.redact(string(out.Content))), []byte(r.redact(string(out.Data)))
	if err != nil {
		err = errors.New(r.redact(err.Error()))
	}
	return out, err
}

func (r *remoteRunner) redact(text string) string {
	text = githubauth.RedactSecrets(text)
	if m := r.s.mcpManager(); m != nil {
		text = m.Redact(text)
	}
	return text
}

func (r *remoteRunner) exec(ctx context.Context, e remote.Exec) (remote.Result, error) {
	mode := permissions.Normalize(e.Mode)
	if mode == permissions.PlanMode && !slices.Contains(remotePlanTools, e.Tool) {
		return remote.Result{}, fmt.Errorf("plan mode is read-only on other servers too, so %s was not run", e.Tool)
	}
	if e.Tool == "mcp" {
		var in struct {
			Method string         `json:"method"`
			Args   map[string]any `json:"args"`
		}
		if err := json.Unmarshal(e.Args, &in); err != nil {
			return remote.Result{}, err
		}
		content, err := codemode.GuestMCP(ctx, r.s.mcpManager, mode, in.Method, in.Args)
		return remote.Result{Content: []byte(content), Value: true}, err
	}
	list, err := r.tools(e, mode)
	if err != nil {
		return remote.Result{}, err
	}
	guard := permissions.NewGuard(e.Dir)
	if guard == nil {
		return remote.Result{}, errors.New("the folder this chat works in there is missing")
	}
	if err := r.keepOut(e); err != nil {
		return remote.Result{}, err
	}
	executor := loop.NewExecutor(tools.NewRegistry(list...), mode)
	executor.Guard = guard
	ctx = tools.WithHiddenPaths(ctx, r.hidden)
	if e.Value {
		ctx = jskernel.WithRawValue(ctx)
	}
	res, err := executor.Execute(ctx, tools.ToolCall{ID: "remote", Name: e.Tool, Arguments: json.RawMessage(e.Args)})
	if err != nil {
		return remote.Result{}, err
	}
	out := remote.Result{IsError: res.IsError}
	defer func() {
		// Stopped while the command was moving to the background.
		if ctx.Err() != nil && out.JobID != "" {
			_ = r.KillJob(e.Owner, out.JobID)
		}
	}()
	content := res.Content
	if raw, ok := content.(jskernel.RawValue); ok {
		out.Value, content = true, raw.Value
	}
	encoded, err := json.Marshal(content)
	if err != nil {
		return out, err
	}
	out.Content = []byte(encoded)
	if res.Data != nil {
		if encoded, err = json.Marshal(res.Data); err != nil {
			return out, err
		}
		out.Data = []byte(encoded)
		if e.Tool == "bash" {
			var job struct {
				JobID string `json:"jobId"`
			}
			_ = json.Unmarshal(encoded, &job)
			out.JobID = job.JobID
		}
	}
	return out, nil
}

// keepOut refuses file tools aimed at Console's own folders, or at a search
// that would walk into them. Output saved for this same chat is the exception.
func (r *remoteRunner) keepOut(e remote.Exec) error {
	var in struct {
		Path, Root string
		Files      []struct{ Path string }
	}
	switch e.Tool {
	case "readFile", "viewMedia", "listDir", "writeFile", "editFile", "batchWrite", "glob", "grep":
	default:
		return nil
	}
	if err := json.Unmarshal(e.Args, &in); err != nil {
		return err
	}
	paths := []string{in.Path, in.Root}
	for _, f := range in.Files {
		paths = append(paths, f.Path)
	}
	own := realPath(utils.SpillDir(e.Owner))
	for _, path := range paths {
		if path == "" {
			continue
		}
		// Tools read "~" and file:// in different ways, so both readings of the
		// path are checked.
		for _, target := range []string{tools.ResolvePath(path, e.Dir), filepath.Join(e.Dir, path)} {
			target = realPath(target)
			if (e.Tool == "readFile" || e.Tool == "grep") && contains(own, target) {
				continue
			}
			for _, dir := range r.hidden {
				dir = realPath(dir)
				if contains(dir, target) || (e.Tool == "glob" || e.Tool == "grep") && contains(target, dir) {
					return fmt.Errorf("%s holds that server's own Console data, which other servers cannot reach", dir)
				}
			}
		}
	}
	return nil
}

// Locate finds a file that is about to be sent to the chat's own server.
func (r *remoteRunner) Locate(owner, dir, path string) (string, error) {
	if err := r.keepOut(remote.Exec{Tool: "readFile", Owner: owner, Dir: dir, Args: mustJSON(map[string]any{"path": path})}); err != nil {
		return "", err
	}
	return realPath(tools.ResolvePath(path, dir)), nil
}

// realPath resolves links in the part of path that exists.
func realPath(path string) string {
	rest := ""
	for cur := filepath.Clean(path); ; cur = filepath.Dir(cur) {
		if real, err := filepath.EvalSymlinks(cur); err == nil {
			return filepath.Join(real, rest)
		}
		if filepath.Dir(cur) == cur {
			return path
		}
		rest = filepath.Join(filepath.Base(cur), rest)
	}
}

func contains(dir, path string) bool {
	if runtime.GOOS != "linux" {
		// Other systems usually ignore case in file names.
		dir, path = strings.ToLower(dir), strings.ToLower(path)
	}
	rel, err := filepath.Rel(dir, path)
	return err == nil && rel != ".." && !strings.HasPrefix(rel, ".."+string(filepath.Separator))
}

const remoteJobOutput = 12_000

func (r *remoteRunner) Job(ctx context.Context, owner, jobID string, wait time.Duration) (remote.JobState, error) {
	snap, err := r.jobs.WaitSettled(ctx, jobID, owner, wait)
	if err != nil || snap.Status == terminalsvc.BashJobRunning {
		return remote.JobState{Running: err == nil, Status: string(snap.Status)}, err
	}
	state := remote.JobState{Status: string(snap.Status)}
	if snap.ExitCode != nil {
		state.ExitCode = *snap.ExitCode
	}
	// Read as the agent's own tool would, which removes saved credentials.
	res, err := r.Exec(ctx, remote.Exec{Owner: owner, Dir: snap.Cwd, Mode: string(permissions.FullAccess), Tool: "bashJob",
		Args: mustJSON(map[string]any{"action": "output", "jobId": jobID, "limit": remoteJobOutput})})
	if err == nil {
		state.Output = contentText(decodeContent(res.Content))
	}
	return state, nil
}

func (r *remoteRunner) KillJob(owner, jobID string) error {
	_, err := r.jobs.Kill(jobID, owner)
	return err
}

func (r *remoteRunner) Stop(owner string) { r.jobs.KillOwnedBy(owner) }

func (r *remoteRunner) Running(owner string) int {
	n := 0
	for _, job := range r.jobs.List(owner) {
		if job.Status == terminalsvc.BashJobRunning {
			n++
		}
	}
	return n
}

func (r *remoteRunner) Drop(owner string) {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	r.s.browseruseManager.CloseOwnedTabs(ctx, owner, r.s.browserManager.HandlerFor(owner), "chat deleted")
	r.s.browseruseManager.DropSession(owner)
	r.s.cuaManager.Drop(owner)
	r.s.simManager.Drop(owner)
	r.s.githubManager.Drop(owner)
	_ = os.RemoveAll(utils.SpillDir(owner))
}

func mustJSON(v any) []byte {
	raw, _ := json.Marshal(v)
	return []byte(raw)
}
