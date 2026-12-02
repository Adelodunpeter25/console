# Server Connections: per-server clients and a switch that keeps your desk

## Goal

Stop treating "which server am I on" as one shared, repointable connection. Today a click on a chat from another server repoints the single shared client, clears the open tabs and splits, and reloads everything. After this work:

1. Every server has its own client, token, tunnel and status, created once and never repointed.
2. Moving to another server's chat parks the desk you leave (tabs, splits, selection) and restores the target server's desk. Nothing is cleared, and no list reloads.
3. Settings has a server selector; settings-like screens (providers, models, usage, auth, speech-to-text, integrations, MCP) act on the selected server.
4. The same connection layer is where a later WebSocket-per-server transport plugs in, without touching callers.

Out of scope:
- Two servers' chats visible side by side (a pane choosing its own server). Wanted: no.
- Moving to a WebSocket per server. Separate plan; it needs a server rewrite and an Android change.
- Server-to-server delegation.

## Decision: level B

| Level | What it is | Verdict |
|-------|------------|---------|
| A | Connection layer only; replaces the one-off clients. No UI change. | Stage 1 of B, not enough alone. |
| B | A, plus park and restore each server's desk on a switch. One server in front at a time. | **Chosen.** Removes the "reset" without touching most of the app. |
| C | Every pane picks its own server (Paseo). Touches the ~128 `self.client` uses across ~40 files. | Not wanted. A is its foundation if ever needed. |

## Why it is tied to one server today

- `HttpTransport` keeps its base URL, token and tunnel flag behind shared `Arc<RwLock<..>>` fields, so `set_base_url` on any clone repoints all clones. That is why a request in flight, or an open terminal, can end up on the wrong server after a switch.
- `connect_env_client` builds a new `reqwest::Client` on every call: no connection reuse, no connect timeout. The 10-second `select` workarounds exist only because of that.
- Failures are plain `anyhow` strings, so nothing can say "this server is unreachable" or "this request may or may not have arrived".

## Stage 1: ServerConnections (console-core)

New module in `console-core` (with its own test file under `crates/console-core/tests/`).

- **Entry per server id:** url, token, a `ConsoleClient`, and a status (`Probing`, `Online`, `Offline`, `Unauthorized`).
- **API:** `upsert(id, url, token)`, `get(id) -> Option<ConsoleClient>`, `set_token`, `remove`, `status(id)`. Clones handed out are never mutated afterwards; a URL change builds a new entry.
- **One shared `reqwest::Client`** for the pool, with a connect timeout. No total-request timeout on it, because SSE streams must stay open; short calls set their own per-request timeout.
- **`HttpTransport` gets a constructor that takes the shared client.** The tunnel registry is already global by node id, so an iroh address is resolved once per entry.
- **Error classification** at the manager boundary (connect failure, timeout, 401, server error, outcome unknown for a mutation that was sent). Services keep returning `anyhow`; the manager classifies and feeds status. No rewrite of every service.
- **Shared across windows:** one process-wide manager, so secondary windows reuse the pool and tunnels.

Callers moved onto it: `load_environment_sessions`, branch lookups, layout save and restore, notification streams, remote session actions, `probe_environment` (status feeds the existing `ProbeState` in Settings and a per-server "unreachable" mark in the sidebar). `connect_env_client` is deleted.

Ships as its own commit. No UI change; `cargo check` clean.

## Stage 2: activate by swapping, park and restore the desk

- `self.client` stops being repointed. Activating a server swaps which manager client is "active", so an old request or terminal can never land on the new server.
- The fields `activate_environment` clears today (sessions, projects, workspace tree, per-project desks, selection, file tree, git badges, branches, media and diff caches, transcript positions) become a `ServerDesk` struct. Leaving a server moves them into `parked_desks[server_id]`; arriving moves them back, or starts a clean desk the first time.
- This is deliberately a whole-desk move, not re-keying every workspace key with a server id. It reuses the idea behind `switch_desk` for projects.
- A cross-server click on a chat becomes: park, activate, restore, open the chat. The sidebar keeps showing cached lists throughout (already true), so nothing flickers.
- Layouts stay on the owning server; saves and restores already resolve the server at call time and use that server's client.
- **New chat goes to:** the sidebar's server filter if one is set, otherwise the server of the focused chat.

## Stage 3: Settings server selector

- Settings gets a server selector (default: the active server). Settings pages read `manager.get(selected)` instead of one fixed client.
- The Servers page keeps add, edit, remove and the status shown from the manager.
- The settings window currently holds its own `ConsoleClient` (`settings_window.rs`); it takes the manager instead.

## Stage 4: Follow-ups from the review

- **Restore must not overwrite newer edits.** Capture the workspace tree when a restore starts; apply the response only if the tree is unchanged. (Paseo: a late read never replaces state that has moved on.)
- **Layout size limit.** Server rejects a PUT over 256 KiB or not valid JSON; the desktop skips the save and logs. Test in `tests/api/layouts_test.go`.
- **Branch freshness.** Update a chat's branch right after an in-app checkout, when a chat finishes (its notification), and when a chat is opened, in addition to the poll. A branch changed from a terminal outside the app still waits for the poll; true live updates arrive with the WebSocket.
- **Linux and Windows banners.** Keep the platform-specific code to the single OS call; verify on those platforms or in CI, since this machine builds only for macOS.

## Follow-ups (after the stages above)

- **One owner for background streams.** Each window is its own app with its own client, so notification streams and the polling of non-active servers multiply: three servers across three windows is nine streams. Move them into the process-wide manager and fan events out to windows.
- **"Open in new window" for a chat on another server.** The launch target carries only the chat id, so the new window starts on its default server and may not find the chat. Add the server id to the launch target.
- **Terminals owned by the server** (like `~/Developer/Projects/gorex`: PTYs that outlive any client, a snapshot on attach, the layout kept server-side). Separate plan. First check whether our server's terminals survive a client disconnect. Until then each terminal is only bound to its own server's client.
- **WebSocket per server**, plugged in under the manager.

## Settled by the review

- A running chat stream and a running terminal on a parked desk keep running. They are bound to their own server's client, which is never repointed, so no extra work is needed. The switch no longer clears the old server's port forwards.
- Each window is its own app with its own active server and its own parked desks (`Fresh { environment_id }` already hands a new window its server). Windows can show different chats from different servers independently. Only the connection manager is shared.
- "Banners" means the OS notification pop-ups, not the icon. The Linux and Windows code path cannot be compiled or run on this machine.

## Needs checking before Stage 2

I have not read these yet, and each decides how much Stage 2 costs:
- Whether terminal and browser views of a parked desk stay alive and keep draining output while hidden.
- That the list of fields `activate_environment` clears is complete. A missed field leaks one server's state into another.

## Verification

- **console-core tests:** upsert, get, remove; a URL change on one entry does not affect another entry's clone (the regression this fixes); tokens are isolated; an unreachable port classifies as offline within the connect timeout; a 401 classifies as unauthorized.
- **Server:** layout size cap and invalid-JSON tests.
- **Desktop, manual:** two servers; open splits and a terminal on server 1, click a chat on server 2, click back. The desk is exactly as left, no reload, no flicker. One server unreachable: the others still load and the sidebar marks it.
- Each stage ends with `cargo check` clean and its own commit.
