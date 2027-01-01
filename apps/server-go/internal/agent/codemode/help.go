package codemode

import (
	"fmt"
	"github.com/MoeForge/moego/json"
	"slices"
	"sort"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
)

// builtinDoc is one JavaScript builtin's model-facing documentation. The
// catalog is the single source of truth for help(), describe(), the code tool
// description and the setup inventory, so those views cannot drift apart.
type builtinDoc struct {
	name            string
	group           string
	signature       string
	doc             string
	omitFromSummary bool
}

// builtinCatalog documents every global the bootstrap script installs, plus
// the bridge namespaces (mcp, tools, console, browser). Group is the
// namespace help({group}) filters on.
var builtinCatalog = []builtinDoc{
	{name: "$", group: "shell", signature: "$`cmd` | $(\"cmd\") | $({cwd:\"dir\", env, timeoutMs, background:true})`cmd`", doc: "Run a shell command. For dev servers and long builds use $({background:true})`cmd`: it returns the job text (with a jobId) immediately and you are notified when the job finishes; never start them with & or nohup. In the tagged form, ${values} are shell-quoted (arrays become space-separated words) and backslashes pass through untouched; use $(\"...\") to splice raw shell. Returns {code, exitCode, stdout, stderr, ok, truncated, durationMs, text(), json()} with the whole output, minus one trailing newline. Throws on non-zero exit unless .nothrow() is called: await $`npm test`.nothrow(). A command still running after timeoutMs (default 30000) moves to the background and the call throws, .nothrow() included, because there is no result yet: pass $({timeoutMs: 600000})`cmd` to wait longer"},

	{name: "bashJob", group: "shell", signature: "bashJob(action, [jobId], [opts])", doc: "Manage background jobs started with $({background:true}). action is output (peek at partial output; opts {cursor, limit}), kill, or list. Returns text."},

	{name: "file", group: "files", signature: "file(path, [startLine], [endLine]) | file(path, {startLine, endLine})", doc: "Read a file FOR DISPLAY: the result has a 'File:/Showing:/Size:' header and 'N: ' line-number prefixes, so NEVER pass it to write()/edit(); use fileRaw() for that. Default cap is 300 lines, so pass a 1-based inclusive range to page through larger files. Relative to the session project directory or absolute. Aliases: readFile."},
	{name: "fileRaw", group: "files", signature: "fileRaw(path, [{startLine, endLine}])", doc: "Read a file's exact bytes: no header, no line numbers, no JSON parsing. The only safe read for read-modify-write: await write(p, (await fileRaw(p)).replace(old, () => newText)) — the function replacer keeps dollar patterns ($&, $$, $1) in newText literal instead of expanding them. Errors instead of truncating when the file is over 512KB. Aliases: readRaw."},
	{name: "write", group: "files", signature: "write(path, content)", doc: "Write/overwrite a file, creating parent directories. Content is the JS string value: escape backticks and dollar-brace sequences and double every backslash (so a regex backslash-s stays backslash-s), or build content from single-quoted lines joined with newline. Throws if content is undefined or null instead of writing the text undefined. Aliases: writeFile."},
	{name: "edit", group: "files", signature: "edit(path, oldStr, newStr)", doc: "Exact string replacement in a file; throws if oldStr is missing or not unique, or if oldStr/newStr is undefined or null. Same JS escaping rules as write: escape backticks and dollar-brace, double every backslash, or build from single-quoted lines joined with newline. Aliases: editFile."},
	{name: "glob", group: "files", signature: "glob(pattern, [root]) | glob(pattern, {root, maxResults})", doc: "Array of every file path matching a glob pattern, relative to root. Throws above 20000 matches; with maxResults it returns at most that many and sets .truncated on the array."},
	{name: "grep", group: "files", signature: "grep(pattern, [options])", doc: "Search file contents. Returns text to read, first 50 matches. In a script pass {data:true} for an array of {path, line, text, before?, after?} instead: up to 5000 matches, with .truncated set when there are more. Paths are relative to root. Options: root, include (*.go, or src/**/*.ts), maxResults, mode (regex|plain|fuzzy), caseMode (smart|sensitive|insensitive), wholeWord, contextLines (default 0), data."},
	{name: "list", group: "files", signature: "list(path, [{showHidden, data}])", doc: "List directory entries as text, or as an array of {name, dir, size} with {data:true}. A relative path is relative to the session project directory. Pass {showHidden:true} for dotfiles. Aliases: listDir."},

	{name: "batchWrite", group: "files", signature: "batchWrite(files, [{stopOnError}])", doc: "Write many files at once; files is [{path, content}, ...]. Throws if any path/content is undefined or null; same JS escaping rules as write."},

	{name: "fetch", group: "web", signature: "fetch(url, [options])", doc: "Fetch a web page as text to read. The result is a string, not a Response: for an API or an exact body pass {data:true} and get {status, ok, headers, truncated, text(), json()}, which does not throw on an error status. Network failures always throw. Other options: timeoutMs, maxBytes. Aliases: webFetch."},
	{name: "webSearch", group: "web", signature: "webSearch(query, [options])", doc: "Search the web (DuckDuckGo/Brave)."},

	{name: "ask", group: "user", signature: "ask(question, [options], [isMultiSelect]) | ask({question, options, isMultiSelect, skippable})", doc: "Ask the user a clarifying question; returns their answer. Pass skippable:false for a required question."},
	{name: "askMany", group: "user", signature: "askMany(questions)", doc: "Ask the user multiple questions in sequence."},

	{name: "createArtifact", group: "artifacts", signature: "createArtifact({title, kind?, html|markdown, note?})", doc: "Create a persistent, revisable artifact: kind html (prototype, dashboard) or kind markdown (plan, report). Returns its slug and revision."},
	{name: "updateArtifact", group: "artifacts", signature: "updateArtifact({slug, edits|html|markdown, baseRevision?, note?})", doc: "Update an existing artifact in place: exact old/new text replacements, or a full rewrite matching its kind."},
	{name: "listArtifact", group: "artifacts", signature: "listArtifact({kind?})", doc: "List the project's artifacts with slugs, kinds, revisions and owners, including ones other chats created. Call this when the user refers to an artifact you have not seen."},
	{name: "readArtifact", group: "artifacts", signature: "readArtifact(slug)", doc: "Read an artifact's current content and revision history."},
	{name: "shareArtifact", group: "artifacts", signature: "shareArtifact(slug)", doc: "Publish an artifact to a public, unguessable URL that works outside this machine. Returns the URL to give the user; later updates refresh the shared copy."},
	{name: "unshareArtifact", group: "artifacts", signature: "unshareArtifact(slug)", doc: "Revoke an artifact's public share URL."},
	{name: "deleteArtifact", group: "artifacts", signature: "deleteArtifact(slug)", doc: "Permanently remove an artifact and its revision history; revokes its public share first. Cannot be undone."},
	{name: "showMedia", group: "artifacts", signature: "showMedia(path, [{title}]) | showMedia({path, title?})", doc: "Show an image, PDF, audio file, or video inline in the chat. Images you read or receive from tools are visible only to you; call this to show them to the user. Also accepts inline {data, mimeType} or an image part. Aliases: renderImage, showImage."},
	{name: "viewMedia", group: "artifacts", signature: "viewMedia({path, objective?, startSeconds?, endSeconds?, fps?, crop?, page?, pages?})", doc: "Inspect a media file so you can answer about it. Sends PDFs, audio, and video natively when the model supports them, otherwise extracts text, transcripts, or frames."},
	{name: "renderPreview", group: "artifacts", signature: "renderPreview({html|path, appearance?, click?, type?})", doc: "Verify an HTML page in the desktop browser and return a screenshot + console errors."},
	{name: "readChat", group: "artifacts", signature: "readChat(ref, [limit]) | readChat(ref, {limit, before})", doc: "Read a previous chat transcript, most recent first; pass the returned cursor as before to read older messages."},
	{name: "readSkill", group: "skills", signature: "readSkill([name], [{cwd}])", doc: "Read a skill's full instructions before first use; cwd sets where project-level skills are discovered (default: the session project directory)."},
	{name: "writePlan", group: "plan", signature: "writePlan(name, content)", doc: "Save a Markdown design plan to docs/plan/<name>.md (plan mode)."},
	{name: "requestFullAccess", group: "plan", signature: "requestFullAccess(reason)", doc: "Request user approval to escalate from plan mode to Full Access. Call only after the user explicitly asks you to implement."},

	{name: "browser", group: "browser", signature: "browser.open({url}) | browser.snapshot() | browser(code)", doc: "Drive the built-in browser: navigate, observe, extract, and clean up. Also browser.tabs(), browser.close({tabId})."},

	{name: "github", group: "github", signature: "github.<method>(args)", doc: "Operate GitHub pull requests, Actions CI (ci.runs/ci.jobs/ci.logs/ci.rerun/ci.cancel/ci.dispatch/ci.watch), issues (issues.list/read/create/comment/update), releases (releases.list/read), branches (branch) and PR files/diffs. Use this instead of gh or the GitHub API. Use github.help({query}) and github.describe({name}) to discover methods and arguments."},

	{name: "sim", group: "sim", signature: "sim.<method>(args)", doc: "Drive iOS simulators and Android emulators: sim.devices(), sim.boot(), sim.snapshot() (accessibility tree with refs), sim.tap({ref}), sim.fill, sim.press, sim.screenshot(), sim.launch. Use sim.help({query}) and sim.describe({name}) to discover methods."},
	{name: "console", group: "console", signature: "console.<method>(args)", doc: "Operate the app: sessions (create, prompt, wait, read, fork), ports (listening dev servers are forwarded automatically; port.forward fixes a missed one), scripts, projects, boxes (isolated project copies: box.status), automations, webhooks, models and approval modes. Discover methods with console.help() or console.help({query}), and arguments with console.describe({name}). console.log/print still work for narration."},

	{name: "cua", group: "computer", signature: "cua.<method>(args) | cua(code)", doc: "Drive the computer: read app windows and operate them with keyboard and mouse. Needs the computer-use skill switched on; read it first with readSkill(\"computer-use\"). Use cua.help({query}) and cua.describe({name}) to discover methods."},

	{name: "mcp.servers", group: "mcp", signature: "mcp.servers() | mcp.list()", doc: "List configured MCP servers. Returns [{id, label, status, error, toolCount}]."},
	{name: "mcp.tools", group: "mcp", signature: "mcp.tools({id}) | mcp.tools(id)", doc: "Discover an MCP server's tools. Returns {id, status, tools: [{name, description, inputSchema}]}. A tool with uiResourceUri renders its mcp.call results as an MCP App card."},
	{name: "mcp.call", group: "mcp", signature: "mcp.call({id, tool, args})", doc: "Call an MCP tool directly. Returns {id, tool, content, is_error}; content is the tool's text, and data holds it parsed when it is JSON. Do NOT use fetch/webSearch for configured MCP services."},
	{name: "mcp.connect", group: "mcp", signature: "mcp.connect({id})", doc: "Connect an MCP server and report when it is ready or needs user sign-in."},
	{name: "mcp.add", group: "mcp", signature: "mcp.add({id, transport, ...})", doc: "Register an MCP server. Local servers stop after 15 idle minutes and restart on the next call; keep_alive: true keeps one running, e.g. a browser. Needs full-access; tokens are managed in Settings, never passed here."},
	{name: "mcp.update", group: "mcp", signature: "mcp.update({id, ...})", doc: "Change a server's config; absent keys keep their stored value. Changed connection settings restart the server on its next use; keep_alive: true exempts a local server from the idle stop. Needs full-access."},
	{name: "mcp.remove", group: "mcp", signature: "mcp.remove({id})", doc: "Delete a server's config. Needs full-access."},
	{name: "mcp.disconnect", group: "mcp", signature: "mcp.disconnect({id})", doc: "Close a server's live session without deleting its config."},
	{name: "mcp.reset_auth", group: "mcp", signature: "mcp.reset_auth({id})", doc: "Drop a server's stored credential so the next connect signs in afresh."},

	{name: "tools", group: "tools", signature: "tools.<name>(input)", doc: "Invoke any registered harness tool directly; results with JSON text are auto-parsed."},
	{name: "listTools", group: "tools", signature: "listTools()", doc: "List all registered harness and MCP tools with summaries."},
	{name: "searchTools", group: "tools", signature: "searchTools(query)", doc: "Find tools by keyword; help({query}) searches these and everything else.", omitFromSummary: true},
	{name: "describeTool", group: "tools", signature: "describeTool(name)", doc: "Inspect one tool's full schema; describe(name) does the same.", omitFromSummary: true},
	{name: "tools.loadTools", group: "tools", signature: "tools.loadTools({group:\"mcp:<id>\"})", doc: "Load a configured MCP server's tools into tools.* (group \"mcp:<id>\"); fallback when mcp.* is unavailable."},

	{name: "store", group: "session", signature: "store(key, value)", doc: "Keep a value for later calls. Like a variable, it lasts only as long as this REPL."},
	{name: "load", group: "session", signature: "load(key)", doc: "Read a value kept with store()."},
	{name: "log", group: "session", signature: "log(...args)", doc: "Output narration / intermediate text."},
	{name: "spawnContext", group: "subagents", signature: "spawnContext({prompt, name, role, background?, model?})", doc: "Start an isolated subagent. It runs in the background by default and returns immediately; you are notified automatically with a summary when it finishes, so do not poll or wait — keep working or end your turn. Set background:false only when you need its result inline before continuing. model is a bare ID on the parent's provider, or provider/model (e.g. opencode/muse-ember-1.1) to run on another provider."},
	{name: "help", group: "core", signature: "help([query]) | help({query, group})", doc: "Search builtins, tools and their methods by keyword, or document a whole group. help() lists every name by group."},
	{name: "describe", group: "core", signature: "describe(name | {name})", doc: "Full documentation for one builtin, alias, tool or method, e.g. describe(\"showImage\") or describe(\"github.pr.list\")."},
}

// catalogGroups returns advertised groups in first-appearance order, so adding
// an entry needs no second ordering list.
func catalogGroups() []string {
	order := make([]string, 0)
	seen := map[string]bool{}
	for _, d := range builtinCatalog {
		if d.omitFromSummary || seen[d.group] {
			continue
		}
		seen[d.group] = true
		order = append(order, d.group)
	}
	return order
}

// builtinGroupLabels gives the code tool description a compact inventory.
func builtinGroupLabels() string {
	return strings.Join(catalogGroups(), ", ")
}

// builtinGroupLines renders the same catalog as grouped discovery lines.
func builtinGroupLines() string {
	byGroup := map[string][]string{}
	for _, d := range builtinCatalog {
		if d.omitFromSummary {
			continue
		}
		byGroup[d.group] = append(byGroup[d.group], d.name)
	}
	lines := make([]string, 0, len(byGroup))
	for _, group := range catalogGroups() {
		lines = append(lines, "- "+group+": "+strings.Join(byGroup[group], ", "))
	}
	return strings.Join(lines, "\n")
}

// serverDocs documents working on other servers. They stay out of the setup
// inventory, which has to read the same with and without other servers.
var serverDocs = []builtinDoc{
	{name: "server", group: "servers", signature: "await server(\"name\", async (mac) => { ... }) | server(\"name\").$`cmd` | server(\"local\")", doc: "Work on another of the user's servers, given by name or id. With a function, everything called inside it runs there, then calls run where they did before, also after an error; use this for a piece of work. Without one it returns an object with the same functions, for a single call: .$, .bash(cmd, opts), .file, .fileRaw, .write, .edit, .batchWrite, .glob, .grep, .list, .viewMedia, .bashJob, .fetch, .webSearch, .showMedia, .renderPreview, .spawnContext, .browser, .cua, .sim, .github, .mcp, .console.port, .tools. It also moves code: .changes() shows what changed there, .pull() brings it here, .sync() sends this chat's code (which happens by itself before a command); a large project arrives with its recent commits only, and .sync({fullHistory: true}) adds the older ones. server(\"local\") is this chat's own server. ask, plans, skills, chats and the rest of console.* always stay with this chat. Plan mode allows the same there as here, browser and sim included, but commands only where that server can sandbox them."},
	{name: "console.server.use", group: "servers", signature: "await console.server.use(\"name\") | await console.server.use(\"local\")", doc: "Make another server the one that calls go to when they name none. It STAYS ON in later code calls and later turns until you call console.server.use(\"local\"), so prefer await server(\"name\", async () => { ... }) unless all the work is there. A server(\"name\") call or block still goes where it says. Fails and changes nothing when that server is offline. Not allowed inside a server block."},
	{name: "console.server.current", group: "servers", signature: "await console.server.current()", doc: "Where calls that name no server go now: {server: \"local\"} or {server, id}."},
	{name: "console.server.list", group: "servers", signature: "await console.server.list()", doc: "The user's other servers: name, id, system, online, version, whether each has this project and where, and whether screen control and plan mode commands work there."},
}

// builtins documents what this REPL has and can use now.
func (r *Runtime) builtins() []builtinDoc {
	r.mu.Lock()
	withServers := r.withServers
	r.mu.Unlock()
	if !withServers || !remote.Enabled() {
		return builtinCatalog
	}
	return slices.Concat(builtinCatalog, serverDocs)
}

// helpArgs reads the optional query/group arguments help() accepts.
func helpArgs(args map[string]any) (query, group string) {
	if s, ok := args["query"].(string); ok {
		query = s
	}
	if s, ok := args["group"].(string); ok {
		group = s
	}
	return query, group
}

// scoreBuiltin rates a doc against a whitespace-separated query; every word
// must appear in the name, signature or doc. Name hits score highest.
func scoreBuiltin(d builtinDoc, query string) int {
	words := strings.Fields(strings.ToLower(query))
	if len(words) == 0 {
		return 1
	}
	name := strings.ToLower(d.name)
	hay := strings.ToLower(d.name + " " + d.signature + " " + d.doc + " " + d.group)
	score := 0
	for _, w := range words {
		switch {
		case strings.Contains(name, w):
			score += 3
		case strings.Contains(hay, w):
			score++
		default:
			return 0
		}
	}
	return score
}

func builtinEntry(d builtinDoc) map[string]any {
	return map[string]any{
		"name":      d.name,
		"group":     d.group,
		"signature": d.signature,
		"doc":       d.doc,
	}
}

// helpHandler implements help({query?, group?}) in the REPL.
//
// The inventory is the static catalog plus the run's live registry. A
// capability's tools (computer, browser, console) are not builtins and have no
// bootstrap global, so they are only reachable as tools.<name>; without unioning
// the registry, help() claimed they did not exist and the model would retry a
// direct call that can never work.
func helpHandler(args map[string]any, registered []registeredTool, builtins []builtinDoc, servers []map[string]any) (*jskernel.Result, error) {
	query, group := helpArgs(args)
	if query == "" && group == "" {
		return marshalDocs(helpIndex(registered, builtins))
	}
	var matches []builtinDoc
	for _, d := range builtins {
		if group != "" && d.group != group {
			continue
		}
		if scoreBuiltin(d, query) > 0 {
			matches = append(matches, d)
		}
	}
	harness := matchRegistered(registered, query, group)
	sort.SliceStable(matches, func(i, j int) bool {
		return scoreBuiltin(matches[i], query) > scoreBuiltin(matches[j], query)
	})
	if query != "" && len(matches) > 15 {
		matches = matches[:15]
	}
	out := make([]map[string]any, 0, len(matches)+len(harness))
	for _, d := range matches {
		out = append(out, builtinEntry(d))
	}
	out = append(out, harness...)
	out = append(out, matchMethods(registered, query, group)...)
	out = append(out, servers...)
	if len(out) == 0 {
		return marshalDocs(map[string]any{
			"matches": []any{},
			"note":    "nothing matched; call help() to list everything, or listTools() for harness tools",
		})
	}
	return marshalDocs(map[string]any{"matches": out})
}

// helpIndex lists every name by group. The docs of all of them together would
// be longer than most tasks need.
func helpIndex(registered []registeredTool, builtins []builtinDoc) map[string]any {
	groups := map[string][]string{}
	for _, d := range builtins {
		groups[d.group] = append(groups[d.group], d.name)
	}
	names := make([]string, 0, len(registered))
	for _, t := range registered {
		names = append(names, t.Name)
	}
	return map[string]any{
		"groups": groups,
		"tools":  names,
		"next":   "describe(name) documents one name, help({query}) searches, help({group}) documents a group. The names under tools are called as tools.<name>({...}).",
	}
}

// maxMethodMatches keeps a broad query from listing whole method catalogs.
const maxMethodMatches = 15

// matchMethods searches the methods of tools that carry their own object, such
// as github.pr.list, which no other catalog lists.
func matchMethods(registered []registeredTool, query, group string) []map[string]any {
	words := strings.Fields(strings.ToLower(query))
	if len(words) == 0 {
		return nil
	}
	var out []map[string]any
	for _, t := range registered {
		if group != "" && group != t.Name {
			continue
		}
		for _, signature := range t.Methods {
			hay := strings.ToLower(signature)
			missing := slices.ContainsFunc(words, func(w string) bool { return !strings.Contains(hay, w) })
			if !missing && len(out) < maxMethodMatches {
				out = append(out, methodEntry(t.Name, signature))
			}
		}
	}
	return out
}

// registeredTool is one harness tool the run's registry exposes, reduced to the
// fields a discovery answer needs.
type registeredTool struct {
	Name        string
	Description string
	// Methods are the signatures callable on the tool's own object.
	Methods []string
}

// matchRegistered filters registered harness tools by the same query/group
// contract as builtins, presenting them with the tools.<name> signature so the
// call shape is unambiguous.
func matchRegistered(registered []registeredTool, query, group string) []map[string]any {
	if group != "" && group != "tools" {
		return nil
	}
	words := strings.Fields(strings.ToLower(query))
	out := make([]map[string]any, 0, len(registered))
	for _, t := range registered {
		name := strings.ToLower(t.Name)
		hay := name + " " + strings.ToLower(t.Description)
		ok := true
		for _, w := range words {
			if !strings.Contains(hay, w) {
				ok = false
				break
			}
		}
		if !ok {
			continue
		}
		out = append(out, map[string]any{
			"name":      t.Name,
			"group":     "tools",
			"signature": "tools." + t.Name + "(input)",
			"doc":       t.Description,
		})
	}
	return out
}

// findBuiltin looks a builtin up by its name or one of its aliases.
func findBuiltin(name string, builtins []builtinDoc) (builtinDoc, bool) {
	// console.log and console.print are the plain ones, not session control.
	if name == "print" || name == "console.log" || name == "console.print" {
		name = "log"
	}
	for _, d := range builtins {
		if d.name == name {
			return d, true
		}
	}
	for _, d := range builtins {
		_, aliases, _ := strings.Cut(d.doc, "Aliases: ")
		for _, alias := range strings.Split(strings.TrimSuffix(aliases, "."), ", ") {
			if alias == name {
				return d, true
			}
		}
	}
	return builtinDoc{}, false
}

// methodName is the callable name in a signature such as "github.pr.list(…)".
func methodName(signature string) string {
	name, _, _ := strings.Cut(signature, "(")
	return name
}

func methodEntry(tool, signature string) map[string]any {
	name := methodName(signature)
	entry := map[string]any{"name": name, "group": tool, "signature": signature}
	if root, method, ok := strings.Cut(name, "."); ok {
		entry["doc"] = fmt.Sprintf("Argument docs and an example: %s.describe({name: %q})", root, method)
	}
	return entry
}

func marshalDocs(v any) (*jskernel.Result, error) {
	data, err := json.Marshal(v)
	if err != nil {
		return nil, err
	}
	return &jskernel.Result{StructuredContent: data}, nil
}
