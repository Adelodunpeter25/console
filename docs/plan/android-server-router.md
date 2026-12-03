# Android: a per-server router instead of one switched connection

## Goal

Stop treating "the active server" as the connection every screen talks through. Today Android has one API client whose address follows whichever server is active; opening a chat on another server repoints it, wipes chat state, and reloads. After this work:

1. Every server has its own client, token, tunnel and status, created once and never repointed.
2. Every chat carries its server id. Opening, loading, running, drafting and notifying all route by that id, so a chat on another server works without switching anything.
3. "Active server" shrinks to a default: where a new chat starts and what Settings shows first.
4. Each server has its own notification stream, so a banner for any server's chat arrives.
5. Per-chat state (drafts, transcripts, run state) is kept per server and survives going to another server and back.

Out of scope:
- Showing two servers' chats open at once on one screen.
- A shared Rust implementation. Desktop and Android stay separate codebases; they share the design, not the code.
- The duplicate "Console" project groups (merging same-named projects across servers). That is a later change.
- Moving to a WebSocket per server. Separate plan.

## Why it is tied to one server today

I read these in the code; none of it has been run.

- `ConsoleApiClient.baseUrl` and `authToken` read the active server from `PreferencesStore.backendUrl` on every call. About 20 repositories take that one client, and `ConsoleApi` has 118 methods.
- `EnvironmentsRepository.activateEnvironment` calls `resetServerState()` when the server differs: it clears chat state (including in-memory drafts and transcripts), session views and statuses, and the active server's project and session lists.
- `NotificationRepository.notifications()` opens one SSE stream to `apiClient.baseUrl`, the active server only. A banner for a chat on any other server never arrives. The notification tap fix already shipped (`7147ebac`) only covers a banner that arrived while its server was active.
- `RunStreamController` and draft pushes read `baseUrl()` and `authToken()` at call time, so a run or a pending push that outlives a switch lands on whichever server is active then.
- `SessionRepository.loadAllEnvironmentSessions` already builds a per-server `OkHttpConsoleApi` from `env.url` and `tokens.tokenFor(env.url)`. It is the pattern this plan generalizes, but it skips the iroh tunnel step that `ConsoleApiClient.baseUrl` does (`reachableUrl`). For a `console-iroh://` server it probably fails, and since `7147ebac` that failure shows as "Can't reach". Needs checking.

## Stages

Each stage ends with `./gradlew :app:assembleDebug` clean, its tests passing, and its own commit.

### Stage 1: ServerConnections registry

New class (data layer), with a test file under `apps/android/tests/`.

- **Entry per server id:** url, a `ConsoleApi`, the transport pieces (`baseUrl`, `authToken`) and a status (probing, online, offline, unauthorized).
- **API:** `upsert(env)`, `get(id)`, `remove(id)`, `status(id)`. A handed-out client is never mutated; a URL change builds a new entry.
- **Resolves the address once per entry through `reachableUrl`**, so iroh servers work the same as HTTP ones.
- **Token looked up by the server's own url** (`TokenStore.tokenFor`), never by "the active one".
- **`loadAllEnvironmentSessions` moves onto it**, replacing the one-off client it builds today. Status feeds the "Can't reach" line from `7147ebac`.

Ships alone. No behaviour change except iroh servers now loading in the merged list.

### Stage 2: route by the chat's server id

- A chat's server id comes from where it was listed (`sessionsByEnv`), which already exists. Add a small lookup that is the single answer to "which server owns this chat".
- `SessionRepository` (load, bootstrap, paging, actions), `ChatRepository` (runs, drafts, attach) and `ChatScreen`'s open path take the chat's client from the registry instead of the shared one.
- Tapping a chat on another server stops calling `activateEnvironment`. It opens the chat; the chat's calls go to its own server.
- Removes the double load from the old open path (Home loads detail, then `ChatScreen` loads it again) because there is no switch to wait for.
- **New chat:** goes to the server named by the Home server filter if set, otherwise the active server. Same rule as desktop.

### Stage 3: one notification stream per server

- `NotificationRepository` takes a server and opens that server's stream. A coordinator keeps one per registry entry, reconnecting with the same backoff the single stream has now, started and stopped as servers are added and removed.
- Events carry the server they came from. A banner's tap intent carries that server id, so `MainActivity` and the nav graph open the right chat without the lookup added in `7147ebac`.
- Foreground suppression ("you are already looking at this chat") compares server id and chat id.
- Polling every 30s (`loadSessions`) covers all servers, not only the active one.

### Stage 4: state kept per server

- `resetServerState()` stops being called on a switch. Chat state, session views and statuses are keyed by (server id, chat id), or held in one map per server.
- `activateEnvironment` becomes "change the default", with no clearing and no reload.
- Anything that is truly one-server (providers, models, usage, auth status, speech-to-text) is read through the registry for the **selected** server, which Settings already shows.

## Risks

- **Id collisions.** Chat ids are assumed unique across servers. Today the merged list already keeps only the first copy of a repeated id. Keying state by (server id, chat id) in Stage 4 removes the assumption; Stage 2 still relies on it for the owner lookup.
- **Memory.** Per-server state grows with the number of servers. Same trade-off desktop made; if it matters, drop a server's state after it has been idle for a long time.
- **Scope of Stage 2 and 4.** Many call sites read the shared client or the cleared state. Missing one leaves a chat talking to the wrong server, which is the bug this plan exists to remove. Each stage lists every call site it moves before it starts, and ends with a grep showing none are left.
- **Notification channel per server** (Stage 3): Android's notification dedupe and ids today use only the chat id. They need the server id folded in if ids can repeat.

## Verification

- **Unit tests** (`apps/android/tests/`): registry upsert, get, remove; a URL change on one entry does not touch another's client; tokens are isolated per server; an unreachable server classifies as offline; the owner lookup finds a chat's server; state keyed per server survives a default-server change.
- **Manual, two servers:**
  - Type a draft in a chat on server A, open a chat on server B, go back. The draft and transcript are still there, with no reload.
  - Start a run on A, open B's chat, switch back. The run kept going.
  - Take B offline: A still loads, Home shows "Can't reach B".
  - Get a notification for a chat on the non-default server. Tapping it opens that chat, from a cold start and while the app is running.
  - A `console-iroh://` server appears in the merged list.
- **Not covered by any of this:** I have not run the app. Every stage needs a device or emulator with two servers, which I do not have here.

## Needs checking before Stage 2

- Whether any repository other than the ones listed keeps its own copy of the server address or a cached token.
- Whether `ChatRepository`'s in-memory run controllers and `serverDrafts` map are safe keyed per server, or hold assumptions about a single server.
- Whether foreground suppression and the notification intent have any other consumers.
