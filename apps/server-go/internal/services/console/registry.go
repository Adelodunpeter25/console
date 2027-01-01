package console

import (
	"context"
	"fmt"
	"sort"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
)

// str is shorthand for a required-or-optional string argument spec.
func str(required bool, doc string) ArgSpec {
	return ArgSpec{Type: "string", Required: required, Doc: doc}
}

func integer(required bool, doc string) ArgSpec {
	return ArgSpec{Type: "integer", Required: required, Doc: doc}
}

func boolean(required bool, doc string) ArgSpec {
	return ArgSpec{Type: "boolean", Required: required, Doc: doc}
}

func object(required bool, doc string) ArgSpec {
	return ArgSpec{Type: "object", Required: required, Doc: doc}
}

func array(required bool, doc string) ArgSpec {
	return ArgSpec{Type: "array", Required: required, Doc: doc}
}

// consoleCatalog is every method the console object exposes, grouped by
// domain. Handlers are method expressions on *Runtime, so the catalog stays
// data: adding a capability means adding one entry here plus its handler.
func consoleCatalog() []methodDef { return catalogWith(remote.Enabled(), session.PilotEnabled()) }

// catalogWith adds what works on other servers, if servers is set, and what a
// pilot needs, if pilot is.
func catalogWith(servers, pilot bool) []methodDef {
	primaries := []methodDef{
		{name: "box.status", description: "Inspect the calling session's box (an isolated copy of the project folder): name, path, source folder, whether it exists on disk, disk use (usage is human-readable, usage_bytes is raw; top_dirs lists the three largest top-level entries), and forwarded ports. Pass session_id to inspect another session's box.", args: map[string]ArgSpec{"session_id": str(false, "session id; defaults to this session")}, handler: (*Runtime).boxStatus},
		{name: "port.list", description: "List the ports forwarded for this project.", handler: (*Runtime).portsList},
		{name: "port.forward", description: "Forward a local port so it is reachable from the user's machine. Console already forwards dev servers started from its terminals, jobs and scripts; use this for one in Docker or started elsewhere, or when one you started is still unreachable.", args: map[string]ArgSpec{"port": integer(true, "local port number, 1-65535")}, handler: (*Runtime).portsForward},
		{name: "port.unforward", description: "Remove a port forward.", args: map[string]ArgSpec{"port": integer(true, "local port number")}, handler: (*Runtime).portsUnforward},

		{name: "script.list", description: "List the project's runnable scripts.", handler: (*Runtime).scriptsList},
		{name: "script.run", description: "Run a project script by id.", requiresFullAccess: true, args: map[string]ArgSpec{
			"id":      str(true, "script id from scripts.list"),
			"wait_ms": integer(false, "milliseconds to wait for the run, capped at 10000"),
		}, handler: (*Runtime).scriptsRun},
		{name: "script.status", description: "Inspect one script run, or list recent runs when run_id is omitted.", args: map[string]ArgSpec{"run_id": str(false, "run id from scripts.run")}, handler: (*Runtime).scriptsStatus},
		{name: "script.output", description: "Read a run's output in pages; pass next back as cursor for only new output.", args: map[string]ArgSpec{
			"run_id": str(true, "run id"),
			"stream": str(false, "stdout (default) or stderr"),
			"cursor": integer(false, "byte offset to resume from"),
			"limit":  integer(false, "max bytes to return"),
		}, handler: (*Runtime).scriptsOutput},
		{name: "script.stop", description: "Stop a running script.", requiresFullAccess: true, args: map[string]ArgSpec{"run_id": str(true, "run id")}, handler: (*Runtime).scriptsStop},

		{name: "models", description: "List available providers and models, including thinking levels.", handler: (*Runtime).models},
		{name: "approvalModes", description: "List valid approval modes, their descriptions and the restriction order.", handler: (*Runtime).approvalModes},
		{name: "help", description: "Search console methods by keyword, or list a namespace's methods.", args: map[string]ArgSpec{
			"query":     str(false, "keywords to search names and descriptions"),
			"namespace": str(false, "limit results to one namespace, e.g. sessions"),
		}, handler: helpHandler},
		{name: "describe", description: "Full documentation for one console method: arguments, types and an example call.", args: map[string]ArgSpec{
			"name": str(true, "method name, e.g. sessions.create or console.sessions.create"),
		}, handler: describeHandler},

		{name: "project.list", description: "List registered projects.", handler: (*Runtime).projectsList},
		{name: "project.add", description: "Register a project directory.", requiresFullAccess: true, args: map[string]ArgSpec{
			"directory": str(true, "absolute or relative path to the project directory"),
			"name":      str(false, "display name; defaults to the directory base name"),
		}, handler: (*Runtime).projectsAdd},

		{name: "session.list", description: "List persisted, non-deleted sessions, optionally filtered by project or directory.", args: map[string]ArgSpec{
			"project_id": str(false, "only sessions of this project"),
			"cwd":        str(false, "only sessions with this working directory"),
		}, handler: (*Runtime).sessionsList},
		{name: "session.read", description: "Read a session's header and transcript; use limit/before to page.", args: map[string]ArgSpec{
			"session_id":      str(true, "session id"),
			"limit":           integer(false, "only the most recent N messages"),
			"before":          integer(false, "cursor from a previous read's nextCursor"),
			"include_deleted": boolean(false, "read a soft-deleted session"),
		}, handler: (*Runtime).sessionsRead},
		{name: "session.delete", description: "Soft-delete a session; it must not be running.", requiresFullAccess: true, args: map[string]ArgSpec{"session_id": str(true, "session id")}, handler: (*Runtime).sessionsDelete},
		{name: "session.settle", description: "Settle a finished chat: moves it to the Settled section, unpins and unsnoozes it, and closes its browser tabs. Chats left settled for 7 days are soft-deleted. It must not be running or have a queued prompt.", requiresFullAccess: true, args: map[string]ArgSpec{"session_id": str(true, "session id")}, handler: (*Runtime).sessionsSettle},
		{name: "session.unsettle", description: "Move a settled chat back to active.", requiresFullAccess: true, args: map[string]ArgSpec{"session_id": str(true, "session id")}, handler: (*Runtime).sessionsUnsettle},
		{name: "session.search", description: "Find messages containing every word of a query across this project's sessions, or every session with all_projects. When it stops early, note says how many sessions were covered and next_cursor carries on.", args: map[string]ArgSpec{
			"query":           str(true, "words to search for, case-insensitive"),
			"session_id":      str(false, "search one session"),
			"project_id":      str(false, "search one project's sessions"),
			"cwd":             str(false, "search sessions with this working directory"),
			"all_projects":    boolean(false, "search every session"),
			"roles":           array(false, "message roles to search, e.g. [\"user\",\"assistant\"]"),
			"limit":           integer(false, "max hits overall"),
			"per_session":     integer(false, "max hits per session"),
			"cursor":          str(false, "next_cursor from a previous search with the same arguments"),
			"include_deleted": boolean(false, "also search soft-deleted sessions"),
		}, handler: (*Runtime).sessionsSearch},
		{name: "session.fork", description: "Copy a session's history through a message into a new idle session.", args: map[string]ArgSpec{
			"session_id": str(true, "source session id"),
			"message_id": str(true, "message id from sessions.read; history is copied through it"),
		}, handler: (*Runtime).sessionsFork},

		{name: "session.create", description: "Create a persistent session; with prompt it starts a run and notifies this session when it finishes.", args: map[string]ArgSpec{
			"prompt":         str(false, "first prompt; starts the session working when given"),
			"project_id":     str(false, "project to run in; its path becomes cwd"),
			"cwd":            str(false, "working directory; defaults to this session's"),
			"model":          str(false, "model id; defaults to this session's model"),
			"provider":       str(false, "provider name; defaults to this session's provider"),
			"thinking_level": str(false, "thinking level, checked against the model"),
			"approval_mode":  str(false, "plan-mode or full-access; clamped to this run's ceiling"),
			"worktree":       object(false, "optional {branch, base_branch} to create a git worktree"),
			"box":            boolean(false, "create the session inside an isolated copy of the project folder; conflicts with worktree"),
		}, handler: (*Runtime).sessionsCreate},
		{name: "session.prompt", description: "Send a follow-up prompt to a session; it runs now or queues behind the current run.", args: map[string]ArgSpec{
			"session_id":     str(true, "target session id"),
			"prompt":         str(true, "the prompt text"),
			"model":          str(false, "per-turn model override"),
			"provider":       str(false, "per-turn provider override"),
			"thinking_level": str(false, "per-turn thinking level"),
			"approval_mode":  str(false, "per-turn mode, capped at this run's ceiling"),
		}, handler: (*Runtime).sessionsPrompt},
		{name: "session.wait", description: "Return immediately and notify this session when target sessions finish their current run; automatic for sessions started with prompt, use this for others.", args: map[string]ArgSpec{
			"session_id":  str(false, "one session to wait on"),
			"session_ids": array(false, "up to 20 session ids to wait on"),
			"mode":        str(false, "all (default) or any"),
		}, handler: (*Runtime).sessionsWait},
		{name: "session.abort", description: "Stop a session's active run and clear its queued prompts.", args: map[string]ArgSpec{"session_id": str(true, "session id")}, handler: (*Runtime).sessionsAbort},
		{name: "session.queue", description: "Show the prompt waiting to run on a session, if any.", args: map[string]ArgSpec{"session_id": str(true, "session id")}, handler: (*Runtime).sessionsQueue},
		{name: "session.clear_queue", description: "Discard every prompt waiting on a session.", args: map[string]ArgSpec{"session_id": str(true, "session id")}, handler: (*Runtime).sessionsClearQueue},

		{name: "session.set_model", description: "Change a session's model for future runs.", args: map[string]ArgSpec{
			"session_id": str(true, "session id"),
			"model":      str(true, "model id; check console.models()"),
			"provider":   str(false, "provider; defaults to the session's current one"),
		}, handler: (*Runtime).sessionsSetModel},
		{name: "session.set_approval", description: "Change a session's approval mode; never above this run's ceiling.", args: map[string]ArgSpec{
			"session_id": str(true, "session id"),
			"mode":       str(true, "plan-mode or full-access"),
		}, handler: (*Runtime).sessionsSetApproval},

		{name: "automation.create", description: "Schedule future work on this session (once or interval); runs in this same thread with full context.", args: map[string]ArgSpec{
			"prompt":           str(true, "prompt to run when the schedule fires"),
			"kind":             str(true, "once or interval"),
			"interval_seconds": integer(false, "repeat interval in seconds (required when kind is interval)"),
			"run_at":           integer(false, "unix timestamp in seconds to fire (for kind once)"),
			"in_seconds":       integer(false, "relative delay in seconds from now (alternative to run_at for kind once)"),
		}, handler: (*Runtime).automationCreate},
		{name: "automation.get", description: "Read one automation by id, or list this session's automations when id is omitted.", args: map[string]ArgSpec{
			"id": str(false, "automation id"),
		}, handler: (*Runtime).automationGet},
		{name: "automation.update", description: "Update an active, paused, or errored automation and re-arm its next run from now.", args: map[string]ArgSpec{
			"id":               str(true, "automation id"),
			"prompt":           str(false, "new prompt"),
			"kind":             str(false, "once or interval"),
			"interval_seconds": integer(false, "new interval in seconds"),
			"run_at":           integer(false, "new unix timestamp in seconds"),
			"in_seconds":       integer(false, "relative delay in seconds from now (alternative to run_at for kind once)"),
		}, handler: (*Runtime).automationUpdate},
		{name: "automation.pause", description: "Pause an active automation on this session.", args: map[string]ArgSpec{
			"id": str(true, "automation id"),
		}, handler: (*Runtime).automationPause},
		{name: "automation.resume", description: "Resume a paused or errored automation on this session.", args: map[string]ArgSpec{
			"id": str(true, "automation id"),
		}, handler: (*Runtime).automationResume},
		{name: "automation.delete", description: "Delete an automation (call when a monitoring task is complete).", args: map[string]ArgSpec{
			"id": str(true, "automation id"),
		}, handler: (*Runtime).automationDelete},

		{name: "webhook.subscribe", description: "Subscribe this session to incoming webhook events on a topic; wakes the session when a matching event arrives.", args: map[string]ArgSpec{
			"topic":              str(true, "event topic slug, e.g. github, ci, deploy, custom"),
			"prompt":             str(true, "prompt to run when a matching webhook arrives"),
			"filter":             object(false, `optional JSON dot-path matchers, e.g. {"action":"completed","conclusion":["failure","timed_out"]}`),
			"once":               boolean(false, "fire once and delete (default true), or false to keep listening"),
			"expires_in_seconds": integer(false, "optional TTL in seconds before the subscription expires"),
			"secret":             str(false, "optional shared secret / HMAC key; generated automatically when omitted"),
		}, handler: (*Runtime).webhooksSubscribe},
		{name: "webhook.list", description: "List all webhook subscriptions on this session.", handler: (*Runtime).webhooksList},
		{name: "webhook.get", description: "Read one webhook subscription on this session by id.", args: map[string]ArgSpec{
			"id": str(true, "subscription id"),
		}, handler: (*Runtime).webhooksGet},
		{name: "webhook.unsubscribe", description: "Delete a webhook subscription on this session.", args: map[string]ArgSpec{
			"id": str(true, "subscription id"),
		}, handler: (*Runtime).webhooksUnsubscribe},

		{name: "savedPrompt.list", description: "List saved prompts (reusable snippets shown as chips) with their full content. Defaults to this session's project plus global prompts; pass an empty project_id for every prompt. These are the user's saved prompts, not prompts you send to a session (that is session.prompt).", args: map[string]ArgSpec{
			"project_id": str(false, "project id; defaults to this session's project, empty string lists every prompt"),
		}, handler: (*Runtime).savedPromptsList},
		{name: "savedPrompt.get", description: "Read one saved prompt by id.", args: map[string]ArgSpec{
			"id": str(true, "saved prompt id from savedPrompt.list"),
		}, handler: (*Runtime).savedPromptsGet},
		{name: "savedPrompt.create", description: "Save a reusable prompt snippet the user can insert as a chip. Defaults to this session's project; pass an empty project_id to make it global. Names are unique.", args: map[string]ArgSpec{
			"name":       str(true, "short unique name shown on the chip"),
			"content":    str(true, "the reusable prompt text"),
			"project_id": str(false, "project id; defaults to this session's project, empty string saves globally"),
		}, handler: (*Runtime).savedPromptsCreate},
		{name: "savedPrompt.update", description: "Update a saved prompt's name, content, enabled state, or project scope. Only fields given change; an empty project_id makes it global.", args: map[string]ArgSpec{
			"id":         str(true, "saved prompt id"),
			"name":       str(false, "new name"),
			"content":    str(false, "new prompt text"),
			"enabled":    boolean(false, "enable or disable the prompt"),
			"project_id": str(false, "project id, or empty string to make it global"),
		}, handler: (*Runtime).savedPromptsUpdate},
		{name: "savedPrompt.delete", description: "Delete a saved prompt by id.", args: map[string]ArgSpec{
			"id": str(true, "saved prompt id"),
		}, handler: (*Runtime).savedPromptsDelete},
	}
	if pilot {
		withFamilyOptions(primaries)
		primaries = append(primaries,
			methodDef{name: "session.pilots", description: "List the other pilot chats: session_id, title, project and whether each is working. Write to one with session.prompt.", args: map[string]ArgSpec{
				"project_id": str(false, "only those of this project"),
			}, handler: (*Runtime).sessionsPilots},
			methodDef{name: "session.children", description: "List the sessions this one started and the ones those started: state (running, waiting for the user, finished, failed, stopped, interrupted, idle), branch, last report and tokens, and server for one on another server. Reports arrive by themselves, so never poll this.", handler: (*Runtime).sessionsChildren},
		)
	}
	if servers {
		withSessionsElsewhere(primaries)
		primaries = append(primaries,
			methodDef{name: "server.use", description: "Make another of the user's servers the one that calls go to when they name none. It stays on in later code calls and turns until console.server.use(\"local\"). For one piece of work prefer await server(\"name\", async () => { ... }), which goes back by itself. Call it in code as console.server.use(\"name\").", args: map[string]ArgSpec{"server": str(true, "a server's name or id, or \"local\" for this chat's own")}, handler: (*Runtime).serverInCode},
			methodDef{name: "server.current", description: "Where calls that name no server go now. Call it in code as console.server.current().", handler: (*Runtime).serverInCode},
			methodDef{name: "server.list", description: "List the user's other servers that you can work on with server(name): system, whether each is online, its version, whether it has this project and where, and whether screen control and plan mode commands work there.", handler: (*Runtime).serversList},
			methodDef{name: "session.answer", description: "Answer a question of a session you started on another server. Its id and text come with the notice that it asks.", args: map[string]ArgSpec{
				"session_id":  str(true, "session id"),
				"question_id": str(true, "question id from the notice"),
				"answer":      {Type: "string or array", Required: true, Doc: "the answer: free text or one of the options; an array of options when several may be chosen"},
			}, elsewhere: (*Runtime).answerElsewhere, handler: (*Runtime).sessionsAnswer},
		)
	}
	return withPluralAliases(primaries)
}

// withPluralAliases keeps old plural calls working while the canonical names
// stay singular. Aliases are registered as methods but omitted from the
// model-facing method list, so both spellings cost no extra prompt space.
func withPluralAliases(defs []methodDef) []methodDef {
	prefixes := []struct{ singular, plural string }{
		{"port.", "ports."},
		{"script.", "scripts."},
		{"project.", "projects."},
		{"session.", "sessions."},
		{"webhook.", "webhooks."},
	}
	out := append([]methodDef{}, defs...)
	for _, def := range defs {
		for _, p := range prefixes {
			if !strings.HasPrefix(def.name, p.singular) {
				continue
			}
			alias := def
			alias.name = p.plural + strings.TrimPrefix(def.name, p.singular)
			alias.alias = true
			out = append(out, alias)
			break
		}
	}
	return out
}

// kernelMethods renders the catalog as jskernel methods. Every call is
// wrapped in OnlyArgs so a typo'd key fails with the accepted names instead
// of being silently ignored.
func kernelMethods(r *Runtime) []jskernel.Method {
	// A kernel lives on when working on other servers or the pilot is turned on
	// or off, which those methods check themselves.
	catalog := catalogWith(true, true)
	methods := make([]jskernel.Method, 0, len(catalog))
	for _, def := range catalog {
		def := def
		allowed := def.argNames()
		methods = append(methods, jskernel.Method{
			Name: def.name,
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				if err := jskernel.OnlyArgs(args, allowed...); err != nil {
					return nil, err
				}
				if def.requiresFullAccess && permissions.Mode(r.ceiling) != permissions.FullAccess {
					return nil, fmt.Errorf("console.%s requires full-access (plan mode is read-only); call requestFullAccess to request write access", def.name)
				}
				if id, _ := args["session_id"].(string); id != "" {
					if server, err := r.elsewhere(id); err != nil {
						return nil, err
					} else if server != "" {
						if def.elsewhere == nil {
							return nil, fmt.Errorf("session %q is on %s, where console.%s does not reach; session.prompt, session.read, session.wait, session.abort and session.answer do", id, server, def.name)
						}
						return def.elsewhere(r, ctx, args)
					}
				}
				return def.handler(r, ctx, args)
			},
		})
	}
	return methods
}

// findMethod resolves a user-supplied name ("sessions.create" or
// "console.sessions.create") to its catalog entry.
func findMethod(name string) (methodDef, bool) {
	name = strings.TrimPrefix(strings.TrimSpace(name), "console.")
	for _, def := range consoleCatalog() {
		if def.name == name {
			return def, true
		}
	}
	return methodDef{}, false
}

// argSummary renders a method's arguments compactly for help listings:
// "session_id*, prompt, model?".
func (d methodDef) argSummary() string {
	if len(d.args) == 0 {
		return ""
	}
	parts := make([]string, 0, len(d.args))
	for _, name := range d.argNames() {
		if d.args[name].Required {
			parts = append(parts, name+"*")
		} else {
			parts = append(parts, name+"?")
		}
	}
	return strings.Join(parts, ", ")
}

// example renders a minimal call for describe: required args filled with a
// placeholder of their type.
func (d methodDef) example() string {
	var b strings.Builder
	b.WriteString("console.")
	b.WriteString(d.name)
	b.WriteString("({")
	first := true
	for _, name := range d.argNames() {
		spec := d.args[name]
		if !spec.Required {
			continue
		}
		if !first {
			b.WriteString(", ")
		}
		first = false
		b.WriteString(name)
		b.WriteString(": ")
		switch spec.Type {
		case "integer":
			b.WriteString("0")
		case "boolean":
			b.WriteString("true")
		case "object":
			b.WriteString("{}")
		case "array":
			b.WriteString("[]")
		default:
			b.WriteString("\"…\"")
		}
	}
	b.WriteString("})")
	return b.String()
}

// helpHandler implements console.help: keyword search over the catalog, or a
// namespace listing when only namespace is given.
func helpHandler(_ *Runtime, _ context.Context, args map[string]any) (*jskernel.Result, error) {
	query, err := optionalString(args, "query")
	if err != nil {
		return nil, err
	}
	namespace, err := optionalString(args, "namespace")
	if err != nil {
		return nil, err
	}

	var matches []methodDef
	for _, def := range consoleCatalog() {
		if def.alias {
			continue
		}
		if namespace != "" && def.namespace() != namespace {
			continue
		}
		if query == "" {
			matches = append(matches, def)
			continue
		}
		if scoreMethod(def, query) > 0 {
			matches = append(matches, def)
		}
	}
	if len(matches) == 0 {
		return marshalResult(map[string]any{"matches": []any{}, "note": "no methods matched; try console.help() to list everything"})
	}
	// Best matches first: name hits outrank description hits.
	sort.SliceStable(matches, func(i, j int) bool {
		return scoreMethod(matches[i], query) > scoreMethod(matches[j], query)
	})
	// A bare listing returns everything; a query is capped so a broad
	// search stays readable.
	if query != "" && len(matches) > 15 {
		matches = matches[:15]
	}
	out := make([]map[string]any, 0, len(matches))
	for _, def := range matches {
		entry := map[string]any{
			"name":        "console." + def.name,
			"description": def.description,
		}
		if s := def.argSummary(); s != "" {
			entry["args"] = s
		}
		out = append(out, entry)
	}
	return marshalResult(map[string]any{"matches": out})
}

// scoreMethod rates a method against a whitespace-separated query. Every
// word must appear somewhere in the name, description or argument docs;
// name hits score highest.
func scoreMethod(def methodDef, query string) int {
	words := strings.Fields(strings.ToLower(query))
	if len(words) == 0 {
		return 1
	}
	name := strings.ToLower(def.name)
	desc := strings.ToLower(def.description)
	var argText strings.Builder
	for argName, spec := range def.args {
		argText.WriteString(strings.ToLower(argName))
		argText.WriteString(" ")
		argText.WriteString(strings.ToLower(spec.Doc))
		argText.WriteString(" ")
	}
	args := argText.String()

	score := 0
	for _, w := range words {
		switch {
		case strings.Contains(name, w):
			score += 3
		case strings.Contains(desc, w) || strings.Contains(args, w):
			score++
		default:
			return 0
		}
	}
	return score
}

// describeHandler implements console.describe: the full contract for one
// method, including per-argument docs and a ready-to-adapt example call.
func describeHandler(_ *Runtime, _ context.Context, args map[string]any) (*jskernel.Result, error) {
	name, err := stringArg(args, "name")
	if err != nil {
		return nil, err
	}
	def, ok := findMethod(name)
	if !ok {
		return nil, fmt.Errorf("unknown console method %q; call console.help({query: %q}) to find it", name, strings.TrimPrefix(name, "console."))
	}
	argList := make([]map[string]any, 0, len(def.args))
	for _, argName := range def.argNames() {
		spec := def.args[argName]
		argList = append(argList, map[string]any{
			"name":     argName,
			"type":     spec.Type,
			"required": spec.Required,
			"doc":      spec.Doc,
		})
	}
	return marshalResult(map[string]any{
		"name":        "console." + def.name,
		"description": def.description,
		"args":        argList,
		"example":     def.example(),
	})
}
