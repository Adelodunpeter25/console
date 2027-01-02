// SystemPromptBuilder — assemble the final system prompt from layered
// sources.
//
// The prompt has two parts. StableSystem holds what never changes within a
// session and is sent as the system prompt: identity/SYSTEM.md,
// what skills are for, one tool-use fact, and any appended prompt. Setup holds
// the per-session context sent as a leading user message: skills list, rules,
// repo context files (AGENTS.md, …), and workstation info (date/cwd/OS/git/model).
package systemprompt

import (
	"fmt"
	"runtime"
	"strings"
)

// ApprovalMode mirrors ApprovalMode by value (not by import, to avoid a
// tools -> systemprompt -> permissions -> tools cycle: readSkill lives in
// tools and needs systemprompt, permissions needs tools.ToolTier).
type ApprovalMode string

const (
	PlanMode   ApprovalMode = "plan-mode"
	FullAccess ApprovalMode = "full-access"
)

const defaultIdentity = `You are a coding agent.
Use the available tools to explore the codebase, edit files, run shell commands, and accomplish user tasks.`

// DiscoveredContext is everything discovery found for one build.
type DiscoveredContext struct {
	ContextFiles     []ContextFile
	SystemPromptFile *SystemPromptFile
	Rules            []Rule
	Skills           []Skill
	Environment      EnvironmentInfo
}

// BuildOptions configures one discovery + prompt-assembly run.
type BuildOptions struct {
	Cwd          string
	Home         string
	StopAt       string
	Model        string
	CustomPrompt string
	AppendPrompt string
	Identity     string
}

// Result is the outcome of BuildSystemPrompt.
type Result struct {
	// SystemPrompt is StableSystem and Setup joined, for callers that send
	// everything as one system prompt.
	SystemPrompt string
	// StableSystem has no per-session values (date, cwd, branch, …), so it
	// is identical across sessions with the same mode and tools.
	StableSystem string
	// Setup is the per-session context, sent as a leading user message.
	Setup    string
	Sections []Section
	Context  DiscoveredContext
}

// Section is one named, non-empty block of the assembled prompt. Setup
// marks blocks that belong to Result.Setup rather than StableSystem.
type Section struct {
	Name    string
	Content string
	Setup   bool
}

func section(name, content string) *Section {
	trimmed := strings.TrimSpace(content)
	if trimmed == "" {
		return nil
	}
	return &Section{Name: name, Content: trimmed}
}

// DiscoverContext runs every discovery loader and assembles the aggregate
// context for one cwd/home/stopAt.
func DiscoverContext(opts BuildOptions) DiscoveredContext {
	roots := ResolveRoots(opts.Cwd, opts.Home, opts.StopAt)

	return DiscoveredContext{
		ContextFiles:     DiscoverContextFiles(roots),
		SystemPromptFile: DiscoverSystemPromptFile(roots),
		Rules:            DiscoverRules(roots),
		Skills:           DiscoverSkills(roots),
		Environment:      CollectEnvironmentInfo(roots.Cwd, opts.Model),
	}
}

func renderIdentity(opts BuildOptions, systemMd string) string {
	if strings.TrimSpace(opts.CustomPrompt) != "" {
		return strings.TrimSpace(opts.CustomPrompt)
	}
	if strings.TrimSpace(systemMd) != "" {
		return strings.TrimSpace(systemMd)
	}
	if strings.TrimSpace(opts.Identity) != "" {
		return strings.TrimSpace(opts.Identity)
	}
	return defaultIdentity
}

func renderModel(model string) string {
	model = strings.TrimSpace(model)
	if model == "" {
		return ""
	}
	return "You are powered by the model " + model + "."
}

func renderSkills(skills []Skill) string {
	var lines []string
	for _, s := range skills {
		if s.Hide {
			continue
		}
		desc := strings.TrimSpace(s.Description)
		if desc == "" {
			desc = "(no description)"
		}
		lines = append(lines, fmt.Sprintf("- %s: %s", s.Name, desc))
	}
	if len(lines) == 0 {
		return ""
	}
	out := []string{"# Skills", "<skills>"}
	out = append(out, lines...)
	out = append(out, "</skills>")
	return strings.Join(out, "\n")
}

// renderSkillsGuide explains what skills are; the list itself is in setup.
func renderSkillsGuide(skills []Skill) string {
	for _, s := range skills {
		if !s.Hide {
			return "# Skills\nSkills are specialized knowledge. The available skills are listed in the setup message. When one matches the current task, call the `readSkill` tool with the skill name to load its full instructions before proceeding."
		}
	}
	return ""
}

func renderAlwaysApplyRules(rules []Rule) string {
	var blocks []string
	for _, r := range rules {
		if !r.AlwaysApply || strings.TrimSpace(r.Content) == "" {
			continue
		}
		blocks = append(blocks, fmt.Sprintf("<rule name=%q path=%q>\n%s\n</rule>", r.Name, r.Path, strings.TrimSpace(r.Content)))
	}
	if len(blocks) == 0 {
		return ""
	}
	out := []string{"# Always-apply rules", "<generic-rules>"}
	out = append(out, blocks...)
	out = append(out, "</generic-rules>")
	return strings.Join(out, "\n")
}

func renderDomainRules(rules []Rule) string {
	var lines []string
	for _, r := range rules {
		if r.AlwaysApply {
			continue
		}
		globs := ""
		if len(r.Globs) > 0 {
			globs = fmt.Sprintf(" (%s)", strings.Join(r.Globs, ", "))
		}
		desc := strings.TrimSpace(r.Description)
		if desc == "" {
			desc = "see rule file"
		}
		lines = append(lines, fmt.Sprintf("- %s%s: %s", r.Name, globs, desc))
	}
	if len(lines) == 0 {
		return ""
	}
	out := []string{"# Domain rules (request when relevant)", "<domain-rules>"}
	out = append(out, lines...)
	out = append(out, "</domain-rules>")
	return strings.Join(out, "\n")
}

func renderContextFiles(files []ContextFile) string {
	if len(files) == 0 {
		return ""
	}
	lines := []string{"# Repo rules", "Project rules from AGENTS.md and similar files:", "<repo-rules>"}
	for _, f := range files {
		lines = append(lines, fmt.Sprintf("<file path=%q>\n%s\n</file>", f.Path, strings.TrimSpace(f.Content)))
	}
	lines = append(lines, "</repo-rules>",
		"These files are already loaded.")
	return strings.Join(lines, "\n")
}

func renderWorkstation(env EnvironmentInfo) string {
	lines := []string{
		fmt.Sprintf("CWD: %s", env.Cwd),
		fmt.Sprintf("OS: %s", env.OS),
		fmt.Sprintf("Arch: %s", env.Arch),
		fmt.Sprintf("Shell: %s", env.Shell),
	}
	if env.BoxPath != "" {
		lines = append(lines,
			fmt.Sprintf("Box: this session runs inside an isolated copy of the project at %s.", env.BoxPath),
			"Box rules: writes outside the box are blocked and the original project folder is never modified — you are free to experiment, install, delete, and break things. Temp files and package caches are redirected inside the box automatically. Run console.box.status() for more details about the box.",
			boxMacHint())
	}
	if env.WorktreePath != "" {
		if env.WorktreeBranch != "" {
			lines = append(lines,
				fmt.Sprintf("Worktree: this session runs in a linked git worktree at %s, on branch %s.", env.WorktreePath, env.WorktreeBranch),
				fmt.Sprintf("Worktree rules: stay on branch %s — commit, push, and open pull requests from it. Do not create a new branch (git checkout -b / git switch -c) unless the user explicitly asks.", env.WorktreeBranch))
		} else {
			lines = append(lines,
				fmt.Sprintf("Worktree: this session runs in a linked git worktree at %s, at a detached HEAD.", env.WorktreePath),
				"Worktree rules: do not create a new branch unless the user explicitly asks; if one is needed to push or open a pull request, ask the user first.")
		}
	}

	out := []string{"# Workstation", "<workstation>"}
	for _, l := range lines {
		out = append(out, "- "+l)
	}
	out = append(out, "</workstation>")
	return strings.Join(out, "\n")
}

// ModeNotice is the short instruction for a permission mode. It is attached to
// the user message where the mode starts or changes, never to the system
// prompt, so a mode change does not rewrite the cached prefix.
func ModeNotice(mode ApprovalMode) string {
	switch mode {
	case PlanMode:
		return "You're in Plan mode: read-only. Discuss and ask questions; don't write files or implement. Shell runs sandboxed read-only.\n\nPlans: by default, answer in chat — don't save anything. Save a plan as a markdown artifact (createArtifact(kind: \"markdown\")) only when the user asks to keep, save, or share it. writePlan (docs/plan/<name>.md) is only for a plan the user wants committed in the repo.\n\nTo implement, you need Full Access: call await requestFullAccess(\"short reason\") in code and wait for approval. Do this only when the user explicitly asks you to implement."
	case FullAccess:
		return "You're in Full Access mode. Execute all necessary tools without asking. File writes are limited to the project folder, so don't retry paths outside it."
	default:
		return ""
	}
}

// boxMacHint warns about tools that spawn their own sandbox, which cannot
// run inside a box sandbox on macOS.
func boxMacHint() string {
	if runtime.GOOS != "darwin" {
		return ""
	}
	return "macOS note: `swift build` inside the box fails with `sandbox_apply: Operation not permitted` because SwiftPM sandboxes its own manifest compilation and nested sandboxes are blocked. Use `swift build --disable-sandbox` (and the same flag for other swift package commands)."
}

// BuildSystemPrompt runs discovery then assembles the final prompt string.
func BuildSystemPrompt(opts BuildOptions) Result {
	context := DiscoverContext(opts)
	identity := renderIdentity(opts, systemMdContent(context.SystemPromptFile))

	var stable, setup []Section
	add := func(dst *[]Section, s *Section) {
		if s != nil {
			*dst = append(*dst, *s)
		}
	}
	add(&stable, section("model", renderModel(opts.Model)))
	add(&stable, section("identity", identity))
	add(&stable, section("skills-guide", renderSkillsGuide(context.Skills)))
	add(&stable, section("tool-use", "Use tools or the repo to answer questions instead of asking the user."))
	add(&stable, section("progress", "Each response must advance the task with concrete work or a specific answer. Do not narrate resuming, inspecting, or continuing, and do not repeat a status preamble between tool calls."))
	add(&stable, section("file-paths", "Name files by the exact path a tool returned (repo-relative to CWD). Never guess or shorten a path; find unseen files with glob/grep first. Add :line only for lines you read."))
	add(&stable, section("append", opts.AppendPrompt))
	if context.Environment.Sandbox {
		add(&stable, section("sandbox-git", "This session runs in a remote sandbox whose git history may be shallow (`git rev-parse --is-shallow-repository`). If a task needs older commits or other branches, run `git fetch --deepen=100` or `git fetch --unshallow` first."))
	}

	add(&setup, section("skills", renderSkills(context.Skills)))
	add(&setup, section("always-apply-rules", renderAlwaysApplyRules(context.Rules)))
	add(&setup, section("domain-rules", renderDomainRules(context.Rules)))
	add(&setup, section("repo-rules", renderContextFiles(context.ContextFiles)))
	add(&setup, section("workstation", renderWorkstation(context.Environment)))
	for i := range setup {
		setup[i].Setup = true
	}

	stableText, setupText := joinSections(stable), joinSections(setup)
	full := stableText
	if setupText != "" {
		full = strings.TrimSpace(stableText + "\n\n" + setupText)
	}
	return Result{
		SystemPrompt: full,
		StableSystem: stableText,
		Setup:        setupText,
		Sections:     append(stable, setup...),
		Context:      context,
	}
}

func joinSections(sections []Section) string {
	joined := make([]string, len(sections))
	for i, p := range sections {
		joined[i] = p.Content
	}
	return strings.Join(joined, "\n\n")
}

func systemMdContent(f *SystemPromptFile) string {
	if f == nil {
		return ""
	}
	return f.Content
}
