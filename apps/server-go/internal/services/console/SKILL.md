# Console

The `console` tool is a persistent JavaScript kernel for operating Console: sessions, boxes, ports, project scripts, projects, automations and webhooks. Variables survive between calls until `console_reset`.

Do not guess method names or arguments. Discover them with:

- `console.help()` — list every method
- `console.help({query: "wait for session"})` — search by keyword
- `console.help({namespace: "session"})` — list one namespace
- `console.describe({name: "session.create"})` — arguments and an example call

Namespaces: `box`, `port`, `script`, `session`, `project`, `automation`, `webhook`. `models`, `approvalModes`, `help` and `describe` are top-level methods. Pull requests use `github.pr.*`; MCP servers use top-level `mcp.*`.

Methods take one object, never positional values; methods with no arguments take none. `session.create({prompt})` starts a run and notifies this session when it finishes, even across projects. The notice names the session id and carries its last reply; use `session.read` only if you need the full transcript. Do not call `session.wait` for a session you just started with a prompt. Use `session.wait` to watch sessions you did not start here. A run cannot abort, prompt, settle, delete or reconfigure itself. A run cannot grant more authority than it holds: approval modes are clamped to this run's ceiling, and the result says so in `clamped`.

Calls return their data directly and throw on failure. In code mode the script gets the whole value; what it prints or returns to you is what counts, so pick the fields you need and ask for less with `limit` where the method supports it. `print()` narrates; the final expression is returned to you as well.
