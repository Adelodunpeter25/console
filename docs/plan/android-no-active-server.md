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

## Why Paseo feels smooth (the model this copies)

I read `reference/paseo`. Three things, none of them clever:
- **The server is in the route:** `/h/[serverId]/...`. Where you are decides which server you talk to.
- **State is keyed by server:** `sessions[serverId]`. Every server's data sits side by side from the start.
- **One runtime per host, all live:** each host has its own client, connection status and loading state, so nothing reconnects on a move.
- The one thing that looks like an "active host", `resolveActiveHostServerId`, only picks which server a Settings section shows: the picker's choice, else the local host, else the first connected one. It is a selector's default, not an app mode.

## Where "active" is today (read from the code, not run)

- **42 reads of `activeId`** across 11 files: `HomeScreen`, `SessionRepository`, `ChatServerRouter`, `EnvironmentsRepository`, `NavGraph`, `SettingsScreen`, `ServersSettings`, `EnvironmentSwitcher` (dead code, nothing calls it), `PreferencesStore`, `MiscState`, `AppContainer`.
- **A shared client that follows the active server:** `ConsoleApiClient.baseUrl` and `authToken` read `PreferencesStore.backendUrl` on every call. 16 repositories are still built on the one `consoleApi`: project, provider, fs, assist, usage, mcp, integrations, git, chat, session, auth, setup, device, ports, scripts, automations. `TerminalRepository` uses the shared `apiClient`. Chat, session, git and fs are already routed by the chat's server for chat-scoped calls; their remaining calls (lists, creating a chat) are not.
- **Two copies of the lists:** `ProjectState` has `sessions`/`projects` (the "active" copy) and `sessionsByEnv`/`projectsByEnv` (per-server). That split is why `HomeScreen`, `SessionRepository` and the router all special-case "is this the active server", and why `switchActiveServer` and `resetServerState` exist.
- **Global holders for one server's data:** `ProviderState`, `AuthState`, `UsageState`, `McpState`, `IntegrationsState`, `FsState`, `TerminalState` each hold one server's data and are cleared on a switch.
- **`backendUrl` as a gate:** `NavGraph` shows onboarding when it is blank; `AppContainer` loads speech-to-text status only when it is set; `ComputerScreen` builds its stream URL from it.
- **Persistence:** `PreferencesStore` saves `activeId` and mirrors the active url into `backendUrl`.
- **UI:** a "Set as active" button in `ServersSettings`, an "Active server" sheet in `SettingsScreen`, a checkmark for active in the pickers.

## Stages

Each stage ends with `./gradlew :app:assembleDebug` clean, its tests passing, and its own commit. Each starts by listing every call site it moves and ends with a grep showing none are left.

### Stage A: one list per server

- `ProjectState` keeps only `sessionsByServer` and `projectsByServer`. The "active" `sessions`/`projects` fields go. Home, the notification refresh and the router read the keyed maps; Home's merged list is a pure function over them.
- `loadSessions()` and `loadProjects()` (no argument) become `load(serverId)`; "refresh everything" loops over the registry.
- `switchActiveServer`, `clearActiveServer` and the "is active" branches in `HomeScreen`, `SessionRepository` and `ChatServerRouter` are deleted.
- `findSessionHeader` and `owningServerId` lose their active-list parameter; an unlisted chat still has no owner until its server's list loads or a notification names it.
- Per-server load state replaces the single `sessionsLoading`/`error`, so Home shows each server's own loading and failure (it already shows "Can't reach X").

### Stage B: settings-like repositories take a server

- `ProviderRepository`, `AuthRepository`, `UsageRepository`, `McpRepository`, `IntegrationsRepository`, `ProjectRepository`, `SetupRepository`, `FsRepository`, `AssistRepository` take a `ServerConnection` (or a server id resolved through the registry) per call instead of one injected api.
- `ProviderState`, `AuthState`, `UsageState`, `McpState`, `IntegrationsState` become keyed by server id, so switching a Settings page's server shows that server's cached data instantly instead of clearing and reloading.
- Settings keeps one selector, held as screen state (default: the first server, or the last one chosen on that screen). The sheet's title changes from "Active server" to "Server" and nothing is "activated".
- `resetServerState()` is deleted.

### Stage C: new chat picks its server

- The composer for a new chat gets a **server dropdown**: mobile's composer here, and (separately, on desktop) the floating and normal composers.
- `SessionViewState` for a new chat records its `serverId`. The project and branch pickers in the composer list the chosen server's projects. `commitNewChat`, `launchWorktreeSession` and `createSession` use that server's connection.
- A chat's server is fixed from the moment it is sent; the dropdown only exists on a new chat.
- **Open product question:** what the dropdown starts on. Options: the server of the project filter on Home if one is set, else the server of the last chat you opened, else the first server. It is a starting value shown in the dropdown, not a hidden default.

### Stage D: remove the active concept

- Delete `activeId` from `EnvironmentsState`, `activeUrlOf`, `appState.backendUrl`, the "Set as active" button, the active checkmarks and `EnvironmentSwitcher.kt`.
- Replace the `backendUrl` gates: onboarding shows when there are **no saved servers**; speech-to-text status loads per server where it is shown; `ComputerScreen` takes its server explicitly (see Stage E).
- Delete the shared `consoleApi` and the single `ConsoleApiClient` that follows `backendUrl`. Anything still using them is a compile error, which is the point: the build finds every leftover.
- **Persistence:** stop writing `activeId` and `backendUrl`. On read, ignore a saved `activeId`. No migration step is needed because nothing else reads it. If Stage C settles on "last used server", that is stored under its own key.

### Stage E: screens that act on one server

`ComputerScreen`, Devices, Terminal, Ports and Scripts are per-server by nature and each read the shared client today. They need a server from somewhere:
- A screen reached from a chat or project takes that chat's or project's server.
- A screen reached from the nav bar (Computer, Devices) gets a server selector like Settings.
This stage needs a short look at each screen before it is scoped. Terminals, port forwards and script runs are bound to the server they were opened against, so they must not be torn down when the user looks at another server.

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
- **Not covered by anything here:** I have not run the app. `adb` lost the emulator earlier in this session, so every manual check above is still to do.

## Needs checking before Stage B and E

- Whether any repository other than the ones listed keeps its own copy of the server address or a cached token.
- How `TerminalRepository`, `PortsRepository` and `ScriptsRepository` hold their long-lived connections, and whether they assume one server.
- Whether `SetupRepository`'s onboarding dismissal (keyed by server id today) still reads sensibly with no active server.
- What the dropdown should start on (Stage C).
