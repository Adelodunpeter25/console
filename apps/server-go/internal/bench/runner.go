package bench

import (
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/codemode"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/systemprompt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browser"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browseruse"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Options configures one bench invocation.
type Options struct {
	Provider   loop.Provider
	ProviderID string
	Model      string
	Tasks      []Task
	Runs       int
	// Repo is the git repo to copy; Commit pins the worktree (default HEAD).
	Repo   string
	Commit string
	// Flags are harness feature flags, recorded with the results.
	Flags map[string]string
	// Budget, when set, is checked before the first run and between runs.
	Budget *Budget
	// Timeout bounds one agent run (default 10 minutes).
	Timeout time.Duration
	// Log receives progress lines (default os.Stderr).
	Log io.Writer
	// BrowserFixtureURL is exported to browser task setup/check shells.
	BrowserFixtureURL string
	// CodeMode loads the production Code Mode setup, tools and capability
	// gates instead of the base tool list.
	CodeMode bool
	// NoChainHint removes the chaining line from the setup A/B.
	NoChainHint bool
	// OnProgress, when set, receives the results after every run so a
	// crash or stop never loses finished work.
	OnProgress func(*Results)
}

// RunResult is one task attempt.
type RunResult struct {
	Task     string                   `json:"task"`
	Run      int                      `json:"run"`
	Success  bool                     `json:"success"`
	Error    string                   `json:"error,omitempty"`
	Usage    loop.RunUsage            `json:"usage"`
	CostUSD  float64                  `json:"costUsd"`
	Tools    map[string]loop.ToolStat `json:"tools"`
	Sources  map[string]int           `json:"sources"`
	WallMs   int64                    `json:"wallMs"`
	CheckOut string                   `json:"checkOutput,omitempty"`
	// Answer is the final assistant text (trimmed), for failed checks.
	Answer string `json:"answer,omitempty"`
}

// Results is a full bench run, written as JSON.
type Results struct {
	Provider    string            `json:"provider"`
	Model       string            `json:"model"`
	Commit      string            `json:"commit"`
	Flags       map[string]string `json:"flags,omitempty"`
	CodeMode    bool              `json:"codeMode,omitempty"`
	NoChainHint bool              `json:"noChainHint,omitempty"`
	Started     time.Time         `json:"started"`
	Aborted     string            `json:"aborted,omitempty"`
	PriceKnown  bool              `json:"priceKnown"`
	Runs        []RunResult       `json:"runs"`
}

// ErrBudget marks a run stopped by the usage guard.
var ErrBudget = errors.New("budget")

// Run executes every task Runs times. Partial results are always returned;
// a budget stop sets Aborted to "budget".
func Run(ctx context.Context, opts Options) (*Results, error) {
	if opts.Runs <= 0 {
		opts.Runs = 1
	}
	if opts.Timeout <= 0 {
		opts.Timeout = 10 * time.Minute
	}
	if opts.Log == nil {
		opts.Log = os.Stderr
	}
	commit, err := resolveCommit(opts.Repo, opts.Commit)
	if err != nil {
		return nil, err
	}
	needsBrowser := false
	for _, task := range opts.Tasks {
		if task.Browser {
			needsBrowser = true
		}
	}
	var fixture *FixtureServer
	if needsBrowser {
		var err error
		fixture, err = StartFixtureServer()
		if err != nil {
			return nil, err
		}
		defer fixture.Close()
		opts.BrowserFixtureURL = fixture.URL
		if opts.Flags == nil {
			opts.Flags = map[string]string{}
		}
		opts.Flags["browser"] = "true"
	}
	var browserMgr *browser.Manager
	if needsBrowser {
		browserMgr = browser.NewManagerWithDir("")
		defer browserMgr.Close()
	}
	_, known := PriceFor(opts.Model)
	results := &Results{
		Provider: opts.ProviderID, Model: opts.Model, Commit: commit, Flags: opts.Flags,
		CodeMode: opts.CodeMode, NoChainHint: opts.NoChainHint,
		Started: time.Now().UTC(), PriceKnown: known,
	}
	for _, task := range opts.Tasks {
		for run := 1; run <= opts.Runs; run++ {
			if used, err := opts.Budget.Headroom(ctx); err != nil {
				fmt.Fprintf(opts.Log, "stopping: %v\n", err)
				results.Aborted = ErrBudget.Error()
				return results, fmt.Errorf("%w: %v", ErrBudget, err)
			} else if opts.Budget != nil {
				fmt.Fprintf(opts.Log, "usage %.0f%%\n", used)
			}
			fmt.Fprintf(opts.Log, "[%s run %d] starting\n", task.ID, run)
			result := runOne(ctx, opts, commit, task, run, browserMgr)
			fmt.Fprintf(opts.Log, "[%s run %d] success=%v turns=%d cost=$%.4f %s\n",
				task.ID, run, result.Success, result.Usage.Total().Turns, result.CostUSD, result.Error)
			results.Runs = append(results.Runs, result)
			if opts.OnProgress != nil {
				opts.OnProgress(results)
			}
			if isRateLimited(result.Error) {
				results.Aborted = ErrBudget.Error()
				return results, fmt.Errorf("%w: rate limited after retries", ErrBudget)
			}
			if ctx.Err() != nil {
				results.Aborted = "cancelled"
				return results, ctx.Err()
			}
		}
	}
	return results, nil
}

func isRateLimited(errText string) bool {
	lower := strings.ToLower(errText)
	return strings.Contains(lower, "429") || strings.Contains(lower, "rate limit")
}

func runOne(parent context.Context, opts Options, commit string, task Task, run int, browserMgr *browser.Manager) (result RunResult) {
	result = RunResult{Task: task.ID, Run: run, Sources: map[string]int{}}
	start := time.Now()
	defer func() { result.WallMs = time.Since(start).Milliseconds() }()

	dir, cleanup, err := newWorktree(opts.Repo, commit)
	if err != nil {
		result.Error = err.Error()
		return result
	}
	defer cleanup()

	// File tools resolve relative paths against the process cwd, so each
	// run executes inside its worktree (runs are sequential).
	prevWD, _ := os.Getwd()
	if err := os.Chdir(dir); err != nil {
		result.Error = err.Error()
		return result
	}
	defer os.Chdir(prevWD)

	envPrefix := ""
	if task.Browser {
		envPrefix = "export BENCH_BROWSER_URL=" + shellQuote(opts.BrowserFixtureURL) + "\n"
	}
	if task.Setup != "" {
		if out, err := shell(parent, dir, envPrefix+task.Setup); err != nil {
			result.Error = fmt.Sprintf("setup failed: %v: %s", err, tail(out))
			return result
		}
	}

	ctx, cancel := context.WithTimeout(parent, opts.Timeout)
	defer cancel()
	var browseruseMgr *browseruse.Manager
	if task.Browser {
		browseruseMgr = browseruse.NewManager()
		defer browserMgr.DropSession("bench-" + task.ID)
		defer browseruseMgr.DropSession("bench-" + task.ID)
	}
	agentPrompt := task.Prompt
	if task.Browser {
		agentPrompt = strings.ReplaceAll(agentPrompt, "$BENCH_BROWSER_URL", opts.BrowserFixtureURL)
	}
	sessionID := fmt.Sprintf("bench-%s-%d", task.ID, run)
	agent, toolDefs := buildAgent(opts, dir, task, browserMgr, browseruseMgr, sessionID)
	agent.OnRequest = func(b loop.Breakdown) { addSources(result.Sources, b) }
	events, err := agent.Run(ctx, "bench-"+task.ID, agentPrompt, toolDefs)
	answer := ""
	if err == nil {
		for {
			event, streamErr, ok := events.Next()
			if !ok {
				err = streamErr
				break
			}
			if event.Kind == loop.EventTurnDone {
				answer = finalText(event.Message)
			}
		}
	}
	result.Usage = agent.Usage.Snapshot()
	result.Tools = agent.ToolStats.Snapshot()
	if price, ok := PriceFor(opts.Model); ok {
		result.CostUSD = Cost(price, result.Usage.Total())
	}
	if err != nil {
		result.Error = err.Error()
		return result
	}
	// Checks see the final answer via $BENCH_ANSWER (question tasks).
	answerPath := filepath.Join(filepath.Dir(dir), "answer.txt")
	if err := os.WriteFile(answerPath, []byte(answer), 0o644); err != nil {
		result.Error = err.Error()
		return result
	}
	out, checkErr := shell(parent, dir, envPrefix+"export BENCH_ANSWER="+answerPath+"\n"+task.Check)
	result.Success = checkErr == nil
	if !result.Success {
		result.CheckOut = tail(out)
		result.Answer = tail(answer)
	}
	return result
}

// buildAgent mirrors the app's run setup (run/turns.go): same system
// prompt builder and default tools, full-access mode, auto-answered asks.
func buildAgent(opts Options, dir string, task Task, browserMgr *browser.Manager, browseruseMgr *browseruse.Manager, sessionID string) (*loop.Agent, []tools.Definition) {
	prompt := systemprompt.BuildSystemPrompt(systemprompt.BuildOptions{
		Cwd: dir, Model: opts.Model,
	})
	if task.Browser {
		prompt.Setup += "\n\n" + browseruse.SkillText() + "\n\n## Browser task\nUse the `browser` tool (a JavaScript kernel with a preinstalled `browser` object) to complete this task. Open pages with `browser.open({url})`; use `browser.query`, `browser.content`, `browser.snapshot`, `browser.find`, `browser.waitFor`, `browser.click`, and `browser.paginate` as needed. `print()` shows intermediate values; the final expression is the answer. Put the final answer in your last response so it can be checked. The fixture site URL is in $BENCH_BROWSER_URL if the task mentions it."
	}
	ask := func(ctx context.Context, req tools.AskQuestionRequest) (tools.AskAnswer, error) {
		return tools.AskAnswer{Text: "No preference. Use your best judgment and continue."}, nil
	}
	usage := &loop.UsageTracker{}
	var toolList []tools.Tool
	for _, t := range tools.DefaultTools() {
		switch t.Name() {
		case "ask":
			toolList = append(toolList, tools.NewAskTool(ask))
		case "askMany":
			toolList = append(toolList, tools.NewAskManyTool(ask))
		default:
			toolList = append(toolList, t)
		}
	}
	if task.Browser && browserMgr != nil && browseruseMgr != nil {
		handler := browserMgr.HandlerFor("bench-" + task.ID)
		toolList = append(toolList,
			browseruse.NewBrowserTool(browseruseMgr, "bench-"+task.ID, handler),
			browseruse.NewResetTool(browseruseMgr, "bench-"+task.ID, handler),
		)
	}
	subagent := &loop.SubagentContext{}
	for i, t := range toolList {
		if t.Name() == "subagent" {
			subagent = &loop.SubagentContext{
				Provider: opts.Provider, Model: opts.Model, Tools: toolList, SystemPrompt: prompt.StableSystem, Setup: prompt.Setup, Usage: usage,
				// The harness itself runs unrestricted, so the subagent does too.
				ApprovalMode: permissions.FullAccess,
			}
			toolList[i] = loop.NewSubagentTool(subagent)
		}
	}
	registry := tools.NewRegistry(toolList...)
	if opts.CodeMode {
		subagentCodeMode(subagent, registry)
	}
	executor := loop.NewExecutor(registry, permissions.FullAccess)
	setup := prompt.Setup
	hint := codemode.SetupHint
	if opts.CodeMode {
		state := &parityState{}
		if err := loadParityTools(registry, state, sessionID, "", dir); err != nil {
			fmt.Fprintf(os.Stderr, "bench parity load failed: %v\n", err)
		}
		if opts.NoChainHint {
			hint = strings.ReplaceAll(hint, codemode.ChainingHint+"\n", "")
		}
		setup = paritySetup(prompt.Setup, hint)
	}

	agent := loop.New(opts.Provider, executor, nil)
	agent.Usage = usage
	agent.SystemPrompt = prompt.StableSystem
	agent.Setup = setup
	for _, s := range prompt.Sections {
		agent.SystemSections = append(agent.SystemSections, loop.NamedText{Name: s.Name, Content: s.Content})
	}
	if opts.CodeMode {
		agent.SystemSections = append(agent.SystemSections,
			loop.NamedText{Name: "code-mode-setup", Content: hint},
			loop.NamedText{Name: "builtin-skills", Content: run.BuiltinSkillsSetup(string(permissions.FullAccess))},
		)
		cm := codemode.NewManager(nil, func() permissions.Mode { return permissions.FullAccess })
		if rt, err := cm.Get(sessionID, executor); err == nil {
			registry.Add(codemode.NewCodeTool(rt), codemode.NewCodeResetTool(rt))
		} else {
			fmt.Fprintf(os.Stderr, "bench codemode init failed: %v\n", err)
		}
		agent.ToolDefs = func() []tools.Definition { return codeDefinitions(registry) }
	}
	agent.Model = opts.Model
	agent.CacheRetention = loop.CacheShort
	agent.ConversationID = fmt.Sprintf("%s:%s:%s", sessionID, opts.ProviderID, opts.Model)
	return agent, registry.Definitions()
}

// subagentCodeMode gives subagents Code Mode as the app does: the parent's
// current tools, reached through a REPL of their own.
func subagentCodeMode(subagent *loop.SubagentContext, parent *tools.Registry) {
	subagent.ToolSource = parent.Tools
	subagent.ToolDefs = func() []tools.Definition { return codeDefinitions(parent) }
	subagent.NestedTools = func(nested *tools.Registry, executor *loop.Executor, _ string) error {
		rt, err := codemode.NewRuntime(executor, codemode.Options{})
		if err != nil {
			return err
		}
		nested.Add(codemode.NewCodeTool(rt), codemode.NewCodeResetTool(rt))
		return nil
	}
}

// codeDefinitions lists the only tools a Code Mode provider request carries.
func codeDefinitions(registry *tools.Registry) []tools.Definition {
	var defs []tools.Definition
	for _, def := range registry.Definitions() {
		switch def.Name {
		case "code", "codeReset", "code_reset":
			defs = append(defs, def)
		}
	}
	return defs
}

// addSources folds one request's estimate into per-source totals, keyed
// "system:<section>", "tools", "history:<bucket>", "results:<tool>".
func addSources(into map[string]int, b loop.Breakdown) {
	for name, v := range b.System {
		into["system:"+name] += v
	}
	for _, v := range b.Tools {
		into["tools"] += v
	}
	into["history:user"] += b.UserText
	into["history:assistant"] += b.AssistantText
	into["history:toolCallArgs"] += b.ToolCallArgs
	into["history:summaries"] += b.Summaries
	for name, v := range b.ToolResults {
		into["results:"+name] += v
	}
}

// finalText joins the text parts of the final assistant message.
func finalText(message any) string {
	assistant, ok := message.(loop.AssistantMessage)
	if !ok {
		return ""
	}
	var b strings.Builder
	for _, part := range assistant.Content {
		if text, ok := part.(loop.TextPart); ok {
			b.WriteString(text.Text)
		}
	}
	return b.String()
}

func resolveCommit(repo, commit string) (string, error) {
	if commit == "" {
		commit = "HEAD"
	}
	out, err := exec.Command("git", "-C", repo, "rev-parse", commit).Output()
	if err != nil {
		return "", fmt.Errorf("resolve commit %s: %w", commit, err)
	}
	return strings.TrimSpace(string(out)), nil
}

// newWorktree checks out commit into a fresh detached worktree.
func newWorktree(repo, commit string) (string, func(), error) {
	parent, err := os.MkdirTemp("", "console-bench-*")
	if err != nil {
		return "", nil, err
	}
	dir := filepath.Join(parent, "repo")
	if out, err := exec.Command("git", "-C", repo, "worktree", "add", "--detach", dir, commit).CombinedOutput(); err != nil {
		os.RemoveAll(parent)
		return "", nil, fmt.Errorf("worktree add: %v: %s", err, out)
	}
	cleanup := func() {
		exec.Command("git", "-C", repo, "worktree", "remove", "--force", dir).Run()
		os.RemoveAll(parent)
	}
	return dir, cleanup, nil
}

func shell(ctx context.Context, dir, command string) (string, error) {
	argv := utils.ShellArgv(command)
	cmd := exec.CommandContext(ctx, argv[0], argv[1:]...)
	cmd.Dir = dir
	out, err := cmd.CombinedOutput()
	return string(out), err
}

func tail(s string) string {
	const max = 2000
	if len(s) > max {
		return s[len(s)-max:]
	}
	return s
}
