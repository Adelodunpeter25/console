# Desktop: remove server parking, hold every server side by side

## Goal

Do on desktop what `android-no-active-server.md` did on Android. Today desktop has an "active server": `self.client`, `self.sessions`, `self.projects` and ~65 other fields belong to whichever server is in front, and opening a chat on another server **parks** the whole desk (`ServerDesk`, 68 fields) and restores the target's. This plan removes the active server and the parking.

After this work:

1. Every call names the server it is for. No call goes to "whichever one is active".
2. Every server's chats, projects and settings data are held side by side, keyed by server id. There is no live copy plus a cache.
3. Where a **new chat** goes is a choice in the composer (floating and normal), a server dropdown, not a hidden default.
4. Which server a **Settings page** shows is a selector on the page, not an app-wide mode.
5. Nothing is parked, restored or reloaded when you open a chat on another server, because there is no switch.

Out of scope:
- **Mixed-server splits.** One desk on screen holds one chat's tabs, so it is always one server (see Design). A single split tree mixing servers is not wanted.
- **WebSocket per server**, **server-to-server delegation**, **terminals owned by the server** (listed under Still open).
- **Mixed-server desks** are still out of scope; merging the same project across servers is Stage G (optional, can ship after F).

## Status

Stages A to G are implemented on PR #113, each its own commit, each with `cargo check` clean and its tests passing (desktop `console-core`, `console-app` and the composer and workspace `console-ui` suites: 215 tests, 0 failures; server project tests pass). **None of it has been run as an app.** Every manual check under Verification is still to do.

| Stage | Commit | Result |
|---|---|---|
| A: one list per server | `41a57868`, `5eeb4b0c` | `self.sessions` and `self.projects` are gone; chats and projects live only in `sessions_by_env` / `projects_by_env`. `merge_server_lists` is a pure function in `console-core`. Desk keys carry the server (`server_workspace_key`). |
| B: every call names its server | `56d175c2`, `0f1a19c1` | `client_for_session` / `_pane` / `_project` / `_desk` / `_server`. `remote_session_action` and `inactive_env_for_session` deleted; one path for every server. |
| C: Settings selector | `e4cf4808` | Selector in the Settings sidebar; `starting_server` rule in `console-core` with tests. |
| D: new chat picks its server | `33225314`, `48999294` | Server chip in the floating composer; chats and projects are created on the chosen server. |
| E: delete parking | `e2301b8f` | `ServerDesk`, parking, the switch, the pending-open id and the parked-browser unload are gone. |
| F: remove the active concept | `0ebffb1a` | `active_env_id`, "Set as active", the ACTIVE badge and the saved active id are gone. |
| G: group the same project across servers | `8e49f56b` (server), `078da20c` (desktop) | `ProjectInfo.project_key` from the origin remote; the sidebar merge joins projects by it. |

### What differs from the plan above

- **Settings pages hold one server's data and clear it on a selector change**, then reload. They do not keep every server's copy side by side. Providers, usage, models, credentials, GitHub, integrations and STT status are single fields. **Decided to keep this:** the brief empty state on a switch is acceptable and not worth a per-server cache.
- **Ports, automations and webhooks are per server.** One stream per saved server, opened, replaced or closed as servers are added, removed or re-addressed (`sync_server_streams`). Their data is keyed by server, and pause, resume and delete go to the server that owns the item.
- **The last chat's server is saved** in `state.json` and restored at launch (a removed server is ignored), so the starting rule survives a restart.
- **Computer and Devices** use one view per server, created when a chat on that server opens one and closed with its last tab. Both are disabled in the `+` menu when no chat is selected, and the palette entries do nothing.
- **New chats come only from the floating composer.** The docked composer never creates a chat: a prompt with no chat open does nothing, "New worktree…" only converts a chat that has no messages, and its project picker lists only its own chat's server's projects. It has no server chip, by design.
- **Image and HTML preview clients** for chat images are per chat (images load from the chat's own server). The shared widgets (palettes, workspace image and HTML preview) still follow the starting server.
- **Group header** does not list which servers hold a project, by design. A new chat from a group header starts on the server of the group's most recent chat.
- **Project key:** computed on every project read from the folder's origin remote, cached on the server for 30 seconds per folder, and the whole list is looked up at once. A remote added later shows up within the half minute. A server that predates the field sends no key and joins nothing, so every server must run a build with it for the same repo to group.
- **No desktop migration** of old data, as decided: an old `workspace.json` with unprefixed desk keys is not matched and its desks start empty.
- **Pre-existing failures, not caused by this work:** five server tests (`TestMessageProtoMatchesFixtures`, `TestSessionSettleRoutes`, `TestFreshChatIsNotUnread`, `TestFinishedRunIsUnreadUntilRead`, `TestSessionHeaderRoutes`) fail identically on a checkout without these changes, and `console-ui` has a stale `[[test]]` entry for a deleted file (`browser_driver_script_test`) that stops `cargo test -p console-ui` and `--workspace` from starting.

## Why: the bugs parking causes (read from the code, not run)

These come from a review of `apps/desktop/src/state`. They are one defect: async work started for one server lands on the single live slot after the slot has been given to another server.

1. **A run that finishes while you are on another server is never marked done.** `park_current_desk` moves `running_sessions` and `session_run_tokens` into the desk. The run task keeps going against live state: its loop (`run.rs` ~1543) sees the chat is no longer running and breaks, and its settle step (~1603) fails the run-token check and returns. The parked copy still says "running", `restore_parked_desk` puts it back, and the attach on open only fires when the chat is *not* in `running_sessions`, so the chat stays "Working".
2. **`load_sessions` has no "still the same server" check** (`sessions.rs` ~68). Its result is applied unconditionally, so a switch mid-request stores server A's list as the live list and as `sessions_by_env[B]`. `load_environment_sessions` already has the guard; this one does not.
3. **Settle or delete on a parked server leaves its tab open.** The local path closes tabs and sweeps the workspace; `remote_session_action` and the `session_deleted` handler only edit `sessions_by_env`. The parked desk still has the tab and restores it.
4. **Parking does not write back to `sessions_by_env`**, so optimistic edits are lost from the sidebar and Dock badge until a refresh.
5. **`pending_open_session_id`** is consumed only by a successful `load_sessions`; a failed or superseded load leaves it set and a later load on any server opens it.
6. **Inactive servers drop `resumed`, `suggestions` and `background_work` events.**

With no live slot and no parking, 1 to 5 stop existing as a class. Patching them inside the parking model would be thrown away.

## Decision this reverses

The earlier plan (`server-connections.md`, deleted with this change) chose "level B: one server in front, others parked" and rejected "level C: every pane picks its own server" with "Wanted: no". The conversation behind this plan went the other way: no active server on either app. This plan is that decision. A pane choosing its own server stays out of scope (see Design), so the cost is closer to Android's than to a full rewrite.

## How Paseo does it (read from `reference/paseo`)

- **The server is in the route:** `/h/[serverId]/...`, with a `HostRouteProvider` supplying the id. Where you are decides which server you talk to.
- **State keyed by server:** `session-store` holds `sessions: Record<serverId, SessionState>`. One `HostRuntimeController` per host, each with its own connection status (online, connecting, offline, error). Nothing reconnects on a move.
- **Workspace keys carry the server:** the key is `${serverId}:${workspaceId}`, and every layout, tab and split map is keyed by it (`layoutByWorkspace[workspaceKey]`). Two servers can never share a desk.
- **One workspace is one host.** There are no mixed-server splits, same as this plan.
- **The one thing that looks like an "active host"** is `resolveActiveHostServerId`, used only to pick which server a Settings section shows: the picker's choice, else the local host, else the first connected one. It only accepts a host that is currently connected, because a stale id renders "host not found". Add-project does the same: hosts listed local first, only an online one is picked.
- **The last selection is remembered across launches** (`last-workspace-selection`: `{serverId, workspaceId}`).
- **The same project on two hosts is one group.** See below.

### Same project on two servers, five chats across them

Paseo shows them in **one project group, one list**, with the host named on a row only when you have more than one host.
- Each server reports its own projects with an opaque `projectKey`. The server derives it from the git remote (`remote:github.com/owner/repo`, host and path normalised, GitHub paths lowercased). A repo with no remote falls back to `host:<serverId>:<path>`, which can never match another server.
- `buildWorkspaceStructureProjects` groups every server's projects by `projectKey`. A project becomes one entry with a `hosts[]` list (one placement per server: its own project id and root path). All five chats sit under that one entry, each tagged with its own `serverId:workspaceId`, sorted together (by name, created time or last prompt).
- A key is used for grouping only if it is unique within its own server. If one server has two projects with the same key, both fall back to a per-server placement key so they are never merged by accident.
- Opening a chat, creating a worktree or adding a project goes to that chat's own host. The group only decides where the row is drawn.

**Desktop today does not do this.** `ProjectInfo` is `{id, name, path, created_at, updated_at}`: no remote, no key. The sidebar groups by `project_id` (`group_indices_by_project`), and `merged_sidebar_data` concatenates every server's projects and dedups by id. Project ids are random per server (`utils.RandomID()`), so the same repo on two servers is **two groups, both called the same**, with their chats split between them. That is the duplicate-"Console" problem noted on Android. Stage G fixes it the Paseo way.

## Design

**The server comes from the thing you are looking at, not from a mode.**

- A **chat** has a server (it was listed by one; `env_id_for_session` already finds it).
- A **project** has a server (it was listed by one).
- A **desk** (one entry in `project_workspace_roots`, keyed by project, project + chat, or project + worktree) belongs to one chat or project, so it belongs to one server. Desktop already swaps desks on every chat click with `switch_desk`. That stays. What goes is swapping *server* state on top of it.
- **Tabs in a desk** (terminal, file, diff, browser, changes review, computer, device) use the desk's server. The file tree, branches and git badges follow the desk on screen.
- **No-chat surfaces** (new-chat composer, Settings) take a server from a selector. Starting value: the sidebar's server filter if set, else the server of the chat opened last (**persisted across launches**, as Paseo does), else the local server, else the first. Only a server that is currently online is used as a starting value, so a stale id never lands on "host not found". The starting value is shown in the control, never hidden.
- **Computer and Devices always belong to a chat.** They are opened only from the new-tab menu (`new_tab_menu.rs`) and the global actions (`global_actions.rs`), both of which act on the focused pane. So they never need a selector: they use the server of the chat whose desk they are opened in. When no chat is selected, the two entries are disabled in the menu and the actions do nothing, instead of opening on some default server. (This is a small behaviour change from today, where they open into any pane.)

What replaces `self.client`: `console_core::connections::shared()` already holds one client per server, never repointed. Callers look it up by server id at the point of use: `client_for_server(id)`, `client_for_session(id)`, `client_for_desk()`.

## Where "active" is today (counted by grep)

- **`self.client`: 127 uses in 38 files**, led by `sessions.rs` (13), `projects.rs` (9), `run.rs` (7), `automations.rs` (6).
- **`self.sessions`: 68 uses in 16 files. `self.projects`: 37 uses in 11 files.** The live copy next to `sessions_by_env` and `projects_by_env`.
- **48 reads of `active_env_id` / `is_env_active` / `active_env()`**, 29 of them in `environments.rs`. Others: `sessions.rs`, `layout.rs` (layout save and restore pick the server from it), `notifications.rs`, `global_actions.rs`, `bootstrap.rs` (startup load and the poll), `app.rs`, `view/mod.rs`, `keybindings.rs`, `settings.rs`, `onboarding.rs`.
- **`inactive_env_for_session`: 6 uses.** Pin, rename, settle, read and delete each have a local branch and a "remote" branch (`remote_session_action`).
- **Singletons repointed on a switch:** `set_workspace_image_client` and `set_html_render_client` in `console-ui`, plus `set_client` on the quick-open, global-search and project-browse palettes and the Computer and Device views. 12 setter sites in all. A chat image or HTML preview on another server would use the wrong server's client.
- **`ServerDesk` and parking:** `park_current_desk`, `restore_parked_desk`, `reload_visible_chats`, `parked_desks`, `parked_since`, the 2-hour parked-browser unload (`unload_expired_parked_browsers`, `PARKED_BROWSER_TTL`, `tests/workspace/parked_unload_test.rs`), and the parked-desk walks in `sweep_unreferenced_browser_views`.
- **Single streams for one server's data:** `port_stream`, `automation_stream`, `webhook_stream`, usage, providers, favorites, provider credentials, GitHub, integrations, STT status. They sit in the desk because they are per server.
- **Settings window** (`settings_window.rs`) holds its own `ConsoleClient` taken at open.
- **Already per-server and kept:** `ServerConnections`, `sessions_by_env`, `projects_by_env`, `notification_streams`, `session_layouts_cache` keyed by (server, chat), `merged_sidebar_data`, `session_env_hint`, the command palette listing chats from every server.

## Stages

Stages A to F are desktop only. Stage G also touches the server and proto. Each stage ends with `cd apps/desktop && cargo check` clean, its tests passing, and its own commit. Each starts by listing the call sites it moves and ends with a grep showing none are left. Deleting a field and letting the compiler list the leftovers is the main tool, as on Android.

### Stage A: one list per server

- `sessions_by_env` and `projects_by_env` become the only copies. `self.sessions` and `self.projects` go; readers call small accessors (`sessions_of(server)`, `session(id)`, `all_sessions()`).
- `load_sessions()` and `load_projects()` become `load(server)`. Every response is applied only if the server's address is unchanged, the check `load_environment_sessions` already has. Fixes bug 2.
- `ServerDesk` loses `sessions` and `projects`. Fixes bug 4.
- `merged_sidebar_data` becomes a pure function over the keyed maps, with unit tests (order follows the server list, filter, a repeated id keeps one copy).
- The Dock badge is a sum over every server's list with no "others" special case.
- Per-server load state (loading, error) replaces the single flag.
- **Desk keys get the server prefix** (see "Decision: desk keys carry the server"). No migration of old data. It is done here so every later stage already works on server-qualified keys.

### Stage B: every call names its server

- Add `client_for_server`, `client_for_session` and `client_for_desk`. Delete the `client` field, `set_active_client` and `restart_active_server_work`.
- The 127 uses move in this order: session and run calls (the chat's server), project and git calls (the project's server), file tree, terminal, file and diff tabs (the desk's server), then the rest. The compiler lists what is left.
- Run, attach, steer and queue tasks capture the chat's server client once at start and use it for the whole run, so a run on server A finishes correctly while server B is on screen. Bug 1 is only gone for good after Stage E.
- `remote_session_action` is deleted. One `session_action(id, action)` resolves the chat's server and works the same for every server. The 6 `inactive_env_for_session` sites go with it.
- `set_workspace_image_client` and `set_html_render_client` become lookups by server (those views already know their chat) instead of one global that is repointed. The palettes take a server when opened. `computer_view` and `device_view` are single shared entities today, repointed by `set_client` and `set_base_url`; they become one view per server (a map keyed by server id), created on first use by a chat on that server, so two desks on two servers never share a surface.
- Layout save and restore use the chat's server, not `active_env_id`.

### Stage C: settings-like state per server, Settings selector

- Providers, models, favorites, usage, auth status, STT status, provider credentials, GitHub, integrations, automations, webhooks and port forwards become keyed by server (one `PerServer<T>` map, like Android's `PerServerState`). A page shows the selected server's cached data at once and nothing is cleared when the selector changes.
- `port_stream`, `automation_stream` and `webhook_stream` become one set per saved server, started, stopped or restarted as servers are added, removed or re-addressed, the way `sync_notification_streams` already works.
- `open_computer_tab` and `open_device_tab` need a selected chat: disable both entries in the new-tab menu and make the two global actions a no-op without one. Their tab and view use the chat's server.
- The Settings sidebar gets the server selector. The settings window takes the connections registry and a selected server instead of one `ConsoleClient`.
- Composer pickers that need providers or models (model, thinking level) read the draft's or the chat's server.

### Stage D: new chat picks its server

- The **floating composer** and the **normal composer** show a server chip on a new chat, before the project chip, only when more than one server is saved. It opens a list of servers. Once a chat is sent its server is fixed and the chip is gone.
- Starting value: the rule in Design (filter, else last chat opened, persisted, else local, else first; online only).
- Changing the server drops the old server's project, branch, worktree and model picks (they do not exist on the new one) and picks the new server's first project. Approval mode is kept.
- `create_session_from_floating`, the worktree launch and retry, draft sync and `refresh_draft_session_ids` use the draft's server. Drafts are per server.
- "Add project" from the composer adds to the chosen server.

### Stage E: delete parking

- Delete `ServerDesk`, `parked_desks`, `parked_since`, `park_current_desk`, `restore_parked_desk`, `reload_visible_chats`, `activate_environment`, and the parked-desk walks in `sweep_unreferenced_browser_views`.
- Opening a chat on another server is `select_and_open_session` with nothing in front of it: resolve the chat's server, `switch_desk` to its workspace key as today, load its transcript through that server's client. `open_session_across_environments` becomes an alias for it and `pending_open_session_id` is deleted (bug 5).
- Run state (`running_sessions`, run tokens, queued prompts, pending questions, subagents, background work) stays in the live maps for every server, so a run on any server finishes and marks its chat done wherever you are (bug 1).
- Settle and delete on any server go through the one path that closes tabs and sweeps the workspace (bug 3). `session_deleted` does the same.
- Notification events act on any server: `resumed`, `suggestions` and `background_work` stop being gated on "is active" (bug 6).
- The 2-hour parked-browser unload has nothing to key on without parked servers. Decide whether to delete it or generalise it to "any hidden browser tab idle for 2 hours".

### Stage F: remove the active concept

- Delete `active_env_id`, `is_env_active`, `active_env()`, `active_environment_url`, and the "Set as active" actions and active markers in the Servers page and the sidebar.
- `bootstrap.rs` startup load and the poll loop over every saved server instead of "the active one".
- `onboarding_env_id` and `maybe_show_onboarding` check per server; the first-run panel shows when no server is saved.
- Persistence: stop writing the active id. No compatibility with old saved data (desktop keeps none).
- `keybindings.rs` and `view/mod.rs` read the server of the focused chat instead.

## Decision: desk keys carry the server (do in Stage A, before E)

Paseo keys every workspace as `${serverId}:${workspaceId}`. Desktop keys `project_workspace_roots` by the bare project id (plus chat id or worktree path, see `workspace_key_test.rs`). Project ids are random per server, so a collision is very unlikely, but the id is opaque, `Create` accepts a caller-supplied id, and a key that does not name its server is exactly the kind of hidden "active server" this plan removes. So:

- Every desk key gets the server id as a prefix. `session_workspace_key`, `worktree_workspace_key`, `split_workspace_key`, `project_id_of_workspace_key` and the other helpers in `console-core` learn it, with tests in `workspace_key_test.rs`.
- **No migration.** Desktop does not keep backward compatibility: an old `workspace.json` with unprefixed keys is simply not matched and its desks start empty.
- Tab configs keep their `project_id`; the server comes from the desk key, not from each tab.

### Stage G: one group for the same project across servers (optional)

Needs the server first, then the desktop. This is the only stage that changes `apps/server-go`.

- **Server:** add `project_key` to `ProjectInfo` (proto field, then `proto` testdata so Android and desktop decode it). Derive it from `git remote get-url origin` (`pull_request/repo.go` already runs that command): `remote:<host>/<path>`, GitHub paths lowercased, `.git` and scheme stripped. No remote: `host:<server id>:<path>`, so it never joins another server. Stored in `projects`, refreshed when the project is listed so a later `git remote add` is picked up. Test in `tests/` for URL forms (ssh, https, `.git`, port, GitHub case).
- **Desktop:** `merged_sidebar_data` and the sidebar group by project key instead of project id: one header, chats from every server under it, sorted together by activity. A key counts only if unique within its server, otherwise that project stays a per-server group (Paseo's rule). The header keeps showing which servers hold the project.
- **A project's actions go to the chat's own server.** New chat from a group header uses the composer's server chip (the group has several), starting on the server of the group's most recent chat.
- **Android** reads the same field in `mergeServerLists` afterwards; separate commit.
- A server that does not send the key keeps one group per server project (nothing to join on).

## Risks

- **Size.** Stage B moves 127 uses across 38 files. The compiler finds every leftover, but the diff is large. Keep it mechanical and split it into commits by area.
- **Stage E is the only stage with a change a user can see** (no reload, no flicker on a cross-server click). The rest is plumbing. It needs the manual run.
- **Memory.** Every server's lists and settings data are held at once. Same trade-off as Android.
- **Singletons.** Anything process-wide that was "repointed on a switch" is a hidden active server. The 12 setter sites are the known ones; grep for others (`OnceLock`, `static`) at the start of Stage B.

## Verification

- **Tests** (dedicated `tests/` files, never inline `#[cfg(test)]`): the merged sidebar list over per-server maps; a stale `load(server)` response is dropped when the address changed; a session action reaches the owning server's client and closes tabs on any server; a run ending while another server's desk is on screen clears the running mark and the Dock badge; new-chat server starting rule and the pick reset; keyed settings data survives changing the selector. Remove or rewrite `tests/workspace/parked_unload_test.rs`, per the decision above.
- **Stage G tests:** the same repo on two servers is one group with chats from both; a repo with no remote never merges; two projects with the same key on one server stay separate; an old server with no key falls back to per-server groups; remote URL forms normalise to one key.
- **Manual, two servers:**
  - Add the same repo on both servers. One group in the sidebar, chats from both, each row naming its server.
  - Start a long run on server 1, open a chat on server 2, wait for the run to end. The chat on server 1 shows done and unread, and the Dock badge counts it.
  - Open chats from both servers back to back. No reload, no flicker, right titles, right file tree.
  - Start a new chat on each server from the composer dropdown (floating and normal) and send it. It lands on the chosen server.
  - Settle and delete chats on the server you are not looking at. Their tabs close.
  - With no chat selected, Computer and Devices are disabled in the new-tab menu. With a chat on each server, each opens its own server's surface.
  - Flip the Settings selector. Providers, usage and MCP change at once and nothing is cleared.
  - Take one server offline: the other still works and the sidebar says which one is down.
  - A banner click for either server opens its chat.

## Still open

- **Run the rest of the manual checks** under Verification with two servers. The grouping of one repo across servers, new chats on each server and Computer and Devices have been run and work.

### Carried from the deleted plans

- **One owner for background streams.** Each window is its own app, so notification streams and the polling of other servers multiply by the number of windows. Move them into the process-wide connections manager and fan events out.
- **"Open in new window" for a chat on another server.** The launch target carries only the chat id; add the server id.
- **Terminals owned by the server** (PTYs that outlive any client). Separate plan; first check whether our server's terminals survive a client disconnect.
- **WebSocket per server**, plugged in under the connections manager.
- **Linux and Windows banners** are only built and run on those platforms. This plan touches that code only to remove "is active" gates in the shared path.

## What shipped from the plans this replaces

- Per-server connection manager (`console_core::connections`), shared by every window.
- Unified sidebar across servers with the server name on each row and a server filter.
- Per-chat workspace layouts stored on the chat's own server (`session_layouts`, `GET/PUT /api/sessions/{id}/layout`), with the restore-must-not-overwrite-newer-edits guard and a size cap.
- One notification stream per server and a Dock badge counted across servers.
- Command palette listing chats from every server.
