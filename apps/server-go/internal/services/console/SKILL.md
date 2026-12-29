# Console

The `console` tool is a persistent JavaScript kernel for operating Console: sessions, boxes, ports, project scripts, projects, automations and webhooks. Variables survive between calls until `console_reset`.

Do not guess method names or arguments. Discover them with:

- `console.help()` — list every method
- `console.help({query: "wait for session"})` — search by keyword
- `console.help({namespace: "session"})` — list one namespace
- `console.describe({name: "session.create"})` — arguments and an example call

Namespaces: `box`, `port`, `script`, `session`, `project`, `automation`, `webhook`, and `server` when the user has other servers. `models`, `approvalModes`, `help` and `describe` are top-level methods. Pull requests use `github.pr.*`; MCP servers use top-level `mcp.*`.

Methods take one object, never positional values; methods with no arguments take none. `session.create({prompt})` starts a run and notifies this session when it finishes, even across projects. The notice names the session id and carries its last reply; use `session.read` only if you need the full transcript. Do not call `session.wait` for a session you just started with a prompt. Use `session.wait` to watch sessions you did not start here. A run cannot abort, prompt, settle, delete or reconfigure itself. A run cannot grant more authority than it holds: approval modes are clamped to this run's ceiling, and the result says so in `clamped`.

Calls return their data directly and throw on failure. In code mode the script gets the whole value; what it prints or returns to you is what counts, so pick the fields you need and ask for less with `limit` where the method supports it. `print()` narrates; the final expression is returned to you as well.

## Other servers

The user can have Console on several machines. If you were given a list of the user's other servers, you can work on them from this chat. `console.server.list()` shows each one's name, id, system, whether it is online and whether it has this project. Anywhere a server is named, its name or its id works; use the id when two share a name.

Choose where calls run in one of three ways, in this order of preference:

1. **A block**, for a piece of work there. Everything inside runs on that server, and calls after it run where they did before, also when it throws:

   ```js
   await server("macbook", async () => {
     await $({timeoutMs: 600000})`npm run build:ios`;
     await showMedia("build/report.png");
   });
   ```

2. **One call**: `await server("macbook").file("package.json")`.
3. **A switch**, only when all the work is there: `await console.server.use("macbook")`. It STAYS ON in later code calls and later turns. Go back with `await console.server.use("local")` as soon as you are done. `console.server.current()` tells you where you are.

`server("local")` is this chat's own server, in a block or for one call, also while a switch is on.

- Each result says which server its calls ran on. Check it before you report what you did.
- A call for a server that is offline fails. It never runs on this chat's server instead, so do not repeat it there unless that is what the user wants.
- Commands and files there use this chat's own copy of the project. It is sent before each command, uncommitted work and `.env` files included. Use relative paths. Files changed there come back only with `await server("macbook").pull()`.
- Git there may have the recent commits only. Commits, pushes and pull requests work as usual. When git needs something older (log, blame, or a merge or rebase onto an old commit), call `await server("macbook").sync({ fullHistory: true })` first.
- `showMedia`, `render({path})` and `renderPreview({path})` show a file from that server in this chat. Only that file is copied, so a page has to hold its own styles and images.
- `console.port.forward({port: 3000})` in a block or with a switch opens a dev server that runs there. The answer holds the `url` for the user and the `port` it has on this chat's server. It closes when that dev server ends.
- `fetch` and `webSearch` run from that server, so `fetch("http://localhost:3000")` reaches what runs there.
- `github` and `mcp` use that server's own sign-ins and its own MCP servers. Changing MCP settings or signing in is not possible from here. `github.pr.link` and `github.ci.watch` wake a chat, so call them as `server("local").github...`.
- `sim`, `browser` and `cua` drive that machine's simulators, browser and screen. `sim.install` needs a full path there: run `pwd` in the same block to get the project folder.
- A subagent started in a block or with a switch begins on that server. Its own switch is separate from yours.
- `ask`, plans, skills, sessions and the rest of `console.*` always belong to this chat.
- Plan mode allows the same there as here: read and search files, `browser`, `sim`, `fetch`, `webSearch`, and the reading methods of `github` and `mcp`. Writing files and screen control (`cua`) are refused. Commands are read-only, and refused on a server that cannot sandbox them. No code is sent in plan mode, so read that server's own copy by the `project_dir` from `console.server.list()`.
