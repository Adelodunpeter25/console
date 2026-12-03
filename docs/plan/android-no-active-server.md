# Android: no active server, only servers

## Goal

A flat list of servers and nothing special about any one of them. Today Android has an "active server": one saved id that decides where most calls go, which lists are the "live" copy, and what the app is gated on. The router work (`android-server-router.md`, stages 1 to 4, all shipped) routes chats by their own server but left "active" in place. This plan removes it.

After this work:

1. Every call names the server it is for. No call goes to "whichever one is active".
2. Every server's chats, projects and settings data are held the same way, keyed by server id. There is no second "active" copy of the lists.
3. Where a **new chat** goes is a choice the user makes in the composer, with a server dropdown, not a hidden default.
4. Which server a **settings page** shows is a selector on the page (Settings already has one), not an app-wide mode.
5. Nothing is wiped, parked or reloaded when you move between servers, because there is no switch.

Out of scope:
- **Desktop.** It is built around one `self.client` (143 uses) and a parked desk per server. Removing "active" there is a workspace redesign and a separate decision.
- **Merging same-named projects** across servers (the duplicate "Console" groups). Later.
- **A WebSocket per server.**

## Status

All five stages are implemented and pushed on PR #113. Each was built, and the full Android unit test run was read from fresh result files before the last two commits (88 files, 427 tests, 0 failures; 2 skipped in `LinkIconsTest`, untouched by this work). **None of it has been run on a device**: `adb` lost the emulator, so the manual checks under Verification are all still to do.

| Stage | Commit | Result |
|---|---|---|
| A: one list per server | `f14d51b3` | `ProjectState` holds only `sessionsByServer` / `projectsByServer`. Merged Home list is a pure function (`mergeServerLists`). |
| B: settings repositories take a server | `ac143e7c` | Providers, usage, auth, MCP, integrations and file caches are held per server (`PerServerState`). Every settings-like repository call names its server. |
| (extras) | `36506d7c` | The desktop `server.svg` is the server icon on Android. The Settings server pick is remembered across launches (own pref key). |
| C: new chat picks its server | `08571ac8` | Server chip in the composer's top strip; `commitNewChat` and worktree launch use the draft's server; add-project takes a server. |
| D and E: remove "active", per-server screens | `ecc28f58` | `activeId`, `backendUrl`, the shared `consoleApi` and `ConsoleApiClient`, the "Set as active" button and `EnvironmentSwitcher` are gone. |

`main` was merged in at `6bcfcce9` (no conflicts).

### What differs from the plan above

- **Settings selection** is remembered across launches, not just "held as screen state". It is a starting point only and gates nothing; a saved id for a removed server falls back to the first server.
- **Stage C dropdown** starts on Home's server filter if one is set, else the server of the chat opened last, else the first server. The "last chat opened" part is held in memory only, so after a cold start it falls through to the first server. The chip only shows on a new chat and only when more than one server is saved.
- **Changing the server on a new chat** drops the old server's project, branch, worktree and model picks (they do not exist on the new server) and picks the new server's first project. The approval mode is kept.
- **Deleted chats** load from every server and each is noted as belonging to the server that listed it, so restore and permanent delete reach the right one.
- **Stages D and E were done together**, because removing the shared client turned every leftover into a compile error. Per-server screens:
  - **Terminals, scripts:** the project's or chat's server.
  - **Ports:** the chat's server, else the Settings pick. One tunnel manager per server.
  - **Automations:** one stream pair per saved server, started, stopped or restarted by `sync()` as servers are added, removed or re-addressed.
  - **Computer, Devices:** a server chip in the header, sharing the Settings pick.
  - **Removing or re-addressing a server** stops only that server's tunnels, terminals and script runs.
- **Pairing** keeps one api that posts to the address it is given, because it needs no saved server and no credential.
- **Persistence:** `activeId` and `backendUrl` are no longer written. A saved `activeId` in old data is ignored on read (`PersistedEnvironmentsTest`).
- **Onboarding** shows when no server is saved. The first-run setup panel checks the first saved server.

## Why Paseo feels smooth (the model this copies)

I read `reference/paseo`. Three things, none of them clever:
- **The server is in the route:** `/h/[serverId]/...`. Where you are decides which server you talk to.
- **State is keyed by server:** `sessions[serverId]`. Every server's data sits side by side from the start.
- **One runtime per host, all live:** each host has its own client, connection status and loading state, so nothing reconnects on a move.
- The one thing that looks like an "active host", `resolveActiveHostServerId`, only picks which server a Settings section shows: the picker's choice, else the local host, else the first connected one. It is a selector's default, not an app mode.

## Where "active" was before this work (history; read from the code, not run)

- **42 reads of `activeId`** across 11 files: `HomeScreen`, `SessionRepository`, `ChatServerRouter`, `EnvironmentsRepository`, `NavGraph`, `SettingsScreen`, `ServersSettings`, `EnvironmentSwitcher` (dead code, nothing calls it), `PreferencesStore`, `MiscState`, `AppContainer`.
- **A shared client that follows the active server:** `ConsoleApiClient.baseUrl` and `authToken` read `PreferencesStore.backendUrl` on every call. 16 repositories are still built on the one `consoleApi`: project, provider, fs, assist, usage, mcp, integrations, git, chat, session, auth, setup, device, ports, scripts, automations. `TerminalRepository` uses the shared `apiClient`. Chat, session, git and fs are already routed by the chat's server for chat-scoped calls; their remaining calls (lists, creating a chat) are not.
- **Two copies of the lists:** `ProjectState` has `sessions`/`projects` (the "active" copy) and `sessionsByEnv`/`projectsByEnv` (per-server). That split is why `HomeScreen`, `SessionRepository` and the router all special-case "is this the active server", and why `switchActiveServer` and `resetServerState` exist.
- **Global holders for one server's data:** `ProviderState`, `AuthState`, `UsageState`, `McpState`, `IntegrationsState`, `FsState`, `TerminalState` each hold one server's data and are cleared on a switch.
- **`backendUrl` as a gate:** `NavGraph` shows onboarding when it is blank; `AppContainer` loads speech-to-text status only when it is set; `ComputerScreen` builds its stream URL from it.
- **Persistence:** `PreferencesStore` saves `activeId` and mirrors the active url into `backendUrl`.
- **UI:** a "Set as active" button in `ServersSettings`, an "Active server" sheet in `SettingsScreen`, a checkmark for active in the pickers.

## Stages

Each stage ends with `./gradlew :app:assembleDebug` clean, its tests passing, and its own commit. Each starts by listing every call site it moves and ends with a grep showing none are left.

### Stage A: one list per server (done, `f14d51b3`)

- `ProjectState` keeps only `sessionsByServer` and `projectsByServer`. The "active" `sessions`/`projects` fields go. Home, the notification refresh and the router read the keyed maps; Home's merged list is a pure function over them.
- `loadSessions()` and `loadProjects()` (no argument) become `load(serverId)`; "refresh everything" loops over the registry.
- `switchActiveServer`, `clearActiveServer` and the "is active" branches in `HomeScreen`, `SessionRepository` and `ChatServerRouter` are deleted.
- `findSessionHeader` and `owningServerId` lose their active-list parameter; an unlisted chat still has no owner until its server's list loads or a notification names it.
- Per-server load state replaces the single `sessionsLoading`/`error`, so Home shows each server's own loading and failure (it already shows "Can't reach X").

### Stage B: settings-like repositories take a server (done, `ac143e7c`)

- `ProviderRepository`, `AuthRepository`, `UsageRepository`, `McpRepository`, `IntegrationsRepository`, `ProjectRepository`, `SetupRepository`, `FsRepository`, `AssistRepository` take a `ServerConnection` (or a server id resolved through the registry) per call instead of one injected api.
- `ProviderState`, `AuthState`, `UsageState`, `McpState`, `IntegrationsState` become keyed by server id, so switching a Settings page's server shows that server's cached data instantly instead of clearing and reloading.
- Settings keeps one selector, held as screen state (default: the first server, or the last one chosen on that screen). The sheet's title changes from "Active server" to "Server" and nothing is "activated".
- `resetServerState()` is deleted.

### Stage C: new chat picks its server (done, `08571ac8`)

- The composer for a new chat gets a **server dropdown**: mobile's composer here, and (separately, on desktop) the floating and normal composers.
- `SessionViewState` for a new chat records its `serverId`. The project and branch pickers in the composer list the chosen server's projects. `commitNewChat`, `launchWorktreeSession` and `createSession` use that server's connection.
- A chat's server is fixed from the moment it is sent; the dropdown only exists on a new chat.
- **Decided:** the dropdown starts on the server of Home's filter if one is set, else the server of the last chat opened, else the first server. It is a starting value shown in the chip, not a hidden default.

### Stage D: remove the active concept (done, `ecc28f58`)

- Delete `activeId` from `EnvironmentsState`, `activeUrlOf`, `appState.backendUrl`, the "Set as active" button, the active checkmarks and `EnvironmentSwitcher.kt`.
- Replace the `backendUrl` gates: onboarding shows when there are **no saved servers**; speech-to-text status loads per server where it is shown; `ComputerScreen` takes its server explicitly (see Stage E).
- Delete the shared `consoleApi` and the single `ConsoleApiClient` that follows `backendUrl`. Anything still using them is a compile error, which is the point: the build finds every leftover.
- **Persistence:** stop writing `activeId` and `backendUrl`. On read, ignore a saved `activeId`. No migration step is needed because nothing else reads it. If Stage C settles on "last used server", that is stored under its own key.

### Stage E: screens that act on one server (done, `ecc28f58`)

`ComputerScreen`, Devices, Terminal, Ports and Scripts are per-server by nature and each read the shared client today. They need a server from somewhere:
- A screen reached from a chat or project takes that chat's or project's server.
- A screen reached from the nav bar (Computer, Devices) gets a server selector like Settings.
Terminals, port forwards and script runs are bound to the server they were opened against, so they are not torn down when the user looks at another server; they are closed only when their own server is removed or re-addressed.

## Risks

- **Many call sites.** Stage B and E touch most repositories. Missing one leaves a call on the shared client. Stage D turns that into a compile error rather than a runtime bug.
- **State shape change in Stage A** touches `HomeScreen` and every reader of `projectState.sessions`. Unit tests over the pure functions (merge, owner, lookup) carry most of the safety; the rest needs a device.
- **Memory:** every server's data is held at once. Same trade-off as before; drop a server's cache after it has been idle for a long time if it matters.
- **Id collisions:** chat ids are assumed unique across servers (the merged list keeps the first copy of a repeated id). Keying state by (server id, chat id) removes the assumption if it ever matters.
- **The shipped plan file is partly stale.** `android-server-router.md` still describes the "active server" as the default for new chats and the default for Settings. This plan supersedes those parts.

## Verification

- **Unit tests** (`apps/android/tests/`): the merged list over per-server maps; per-server load and error state; a server's settings data survives looking at another server; new-chat server choice reaches `commitNewChat`; the no-servers gate; reading old saved prefs that still contain `activeId`.
- **Manual, two servers, on a device or emulator:**
  - Open chats from both servers back to back. No reload, no flicker, correct titles.
  - Start a new chat on each server from the dropdown and send it. It lands on the chosen server.
  - Flip the Settings selector. Providers, usage and MCP change at once and nothing is cleared.
  - Take one server offline: the other still works and Home says which one is down.
  - A notification for either server opens its chat from a cold start.
- **Unit tests added:** `MergeServerListsTest`, `ServerSwitchStateTest`, `ChatOwnerTest`, `SessionHeaderLookupTest`, `ChatListDraftsTest`, `NotificationStreamsTest`, `PerServerStateTest`, `SettingsSelectionTest`, `NewChatServerTest`, `PersistedEnvironmentsTest`.
- **Not covered by anything here:** the app has not been run. `adb` lost the emulator, so every manual check above is still to do. The riskiest are the ones Stage D and E touched: terminals, port tunnels, script runs and the automation streams, plus the new-chat server chip and sending a chat to the chosen server.

## Still open

- Run everything above on a device with two servers.
- `android-server-router.md` is not updated and still describes the active server as the default for new chats and for Settings. This plan supersedes those parts.
- "Last chat opened" for the new-chat dropdown is not persisted across launches.
- Desktop is untouched and out of scope.
