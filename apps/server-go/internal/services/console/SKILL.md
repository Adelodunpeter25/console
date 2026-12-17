# Console

The `console` tool is a persistent JavaScript kernel for operating Console: sessions, boxes, ports, project scripts, projects, automations and webhooks. Variables survive between calls until `console_reset`.

Do not guess method names or arguments. Discover them with:

- `console.help()` — list every method
- `console.help({query: "wait for session"})` — search by keyword
- `console.help({namespace: "session"})` — list one namespace
- `console.describe({name: "session.create"})` — arguments and an example call

Namespaces: `box`, `port`, `script`, `session`, `project`, `automation`, `webhook`. `models`, `approvalModes`, `help` and `describe` are top-level methods. Pull requests use `github.pr.*`; MCP servers use top-level `mcp.*`.

Methods take one object, never positional values; methods with no arguments take none. `session.create({prompt})` starts work; call `session.wait` for the session. It returns immediately and notifies this session when the run finishes, so do not poll `session.read`. A run cannot abort, prompt, delete or reconfigure itself. A run cannot grant more authority than it holds: approval modes are clamped to this run's ceiling, and the result says so in `clamped`.

Calls return their data directly and throw on failure. Results over about 100,000 characters are truncated with a note saying how much was lost, so ask for less with `limit` where the method supports it. `print()` narrates; the final expression is returned to you as well.
