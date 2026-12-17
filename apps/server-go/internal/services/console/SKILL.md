# Console

You have access to the `console` API through the `console` tool: a persistent
JavaScript kernel for operating the app: ports, project scripts, sessions, and
projects. Variables persist between calls until `console_reset` clears them.

## Calling

```js
var sessions = console.session.list();
print(sessions);
```

Methods already wait for their result. **Every method takes a single object,
never positional values**: `console.session.read({session_id: id})`, not
`read(id)`. A method with no arguments takes none. Unknown keys and wrong
types are refused with the names the method accepts, so a typo such as
`{projectId: ...}` fails instead of being ignored. Ports and counts must be
whole numbers (`{port: 3000}`). A call returns its data directly (an object or
array), so `console.session.list()` is the array of sessions, not a wrapper
around it. A failed call throws an error with the reason; read the message
before deciding what to do next. Results over about 100,000 characters are cut
off with a note saying how much was lost — ask for less (see `limit` on
`session.read`).

`print()` narrates and shows intermediate values. The final value is returned
to you as well.

## Discovering methods

The API is large; do not guess method names or arguments. Look them up:

- `console.help()` — list every method, grouped results
- `console.help({query: "wait for session"})` — search names and descriptions
- `console.help({namespace: "session"})` — list one namespace's methods
- `console.describe({name: "session.create"})` — full argument docs and an
  example call for one method

Namespaces: `port`, `script`, `session`, `project`, `automation`, and `webhook`. `models`, `approvalModes`, `help` and `describe` are top-level console methods. Pull requests use `github.pr.*` and MCP servers use top-level `mcp.*`.

## Rules that always apply

- A run can never grant a session more authority than it holds: approval modes
  are clamped to the run's own mode and the result says so in `clamped`.
- You cannot abort, prompt, delete or reconfigure the session you are running
  in — finish your turn instead.
- `session.create({prompt})` starts work; call `session.wait` for the session.
  It returns immediately and notifies you when the run finishes, so do not
  poll `session.read`.
