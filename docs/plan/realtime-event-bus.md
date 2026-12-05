# Realtime Event Bus

Status: **accepted**.

## Goal

One SSE stream per server, `GET /api/events?since=<seq>`, that tells every
connected client about every change on that server. A chat created on mobile
shows up on desktop immediately, with no polling and no refetch on switch.

## Why

- Clients decide for themselves when to save and refetch. Nothing tells other
  clients or caches that something changed, so stale copies win (the closed
  browser tab that came back after a workspace switch).
- Each feature has its own SSE stream (fs, git, ports, notifications,
  scripts, automations, webhooks). Several connections per server, several
  cursors, no ordering between them.
- Only the run stream has sequence ids and `?since=` resume (`run.Hub`).

## Decisions

- **Transport: SSE.** Traffic is server to client; writes stay on REST. SSE
  gives `id:` / `?since=` resume, works through the iroh and opentunnel
  tunnels as plain HTTP, and `sse.go` plus the three clients already exist.
- **Envelope is transport-agnostic**, so a WebSocket could replace SSE later
  without changing the protocol.
- **One stream per server, all events.** No starter subset: the envelope is
  generic, so new entities are covered by default.
- **Old streams are removed outright**, with no overlap release.
- **Emit from the write layer** (store/service), never from route handlers, so a
  new mutation cannot skip publishing.

## Envelope

```
{ seq, entity, id, op, version, project_id?, origin?, data? }
```

- `entity`: session, layout, project, message, run (status), worktree, setting,
  and so on. `op`: created / updated / deleted.
- `version`: per-entity counter. Clients apply an event only if it is newer
  than what they hold.
- `origin`: client id of the writer, so the writing device can skip its own echo.
- `data`: small payload when cheap; otherwise clients fetch the entity by id.
- Define it in `proto/` and add a fixture in `proto/testdata/events/`.

## Server

1. **Event hub:** generalise `run.Hub` (ring buffer, per-subscriber queue,
   drop of dead clients) into a server-wide hub. Keep one `seq` per server.
2. **Publish in the write layer:** hook session, layout, project, message,
   settings and other stores so every write emits an event with a bumped version.
3. **Endpoint:** `GET /api/events?since=<seq>` using `SendSeqJSON`. If `since` is
   older than the ring, send a `reset` event telling the client to refetch.
4. **List endpoints return the current `seq`**, so a client can fetch, then
   open the stream with `since=<that seq>` and miss nothing in between.
5. **Layout writes carry a version**; reject or flag a write based on a stale
   version instead of blind last-write-wins.

## What stays separate

- **Run token stream** (per-token rate, opened only for the run being viewed).
  The bus carries run status (started, completed, failed).
- **Terminal and port tunnels:** WebSockets carrying raw bytes.
- **fs watch and git status watch:** keyed by path and only needed while the
  Files or Changes tab is open, so clients open them on demand.
- **Per-run script output** (`scripts/runs/:runId/stream`): high-volume log
  output, same reasoning as run tokens.

## Streams removed

Verify each against its callers before deleting.

- `GET /api/notifications/stream` (`routes/misc.go`)
- `GET .../ports/stream` (`routes/ports.go`)
- `GET .../automations/stream` (`routes/automations.go`)
- `GET .../webhooks/stream` (`routes/webhooks.go`)

fs watch and git watch are not removed; see "What stays separate".

## Clients

Order: server, then desktop, then Android. Each client keeps one connection
per server.

- Fetch the list, read its `seq`, open `/api/events?since=seq`.
- A server whose list has not loaded yet (it was down at launch) opens the
  stream anyway, starting from now, and fetches its list on connect; the
  list's `seq` then seeds the cursor.
- Apply events by entity and version; ignore older and own-origin events.
- On `reset` or a long disconnect, refetch once.
- Reconnect with the last seen `seq`.
- Desktop: connect to every configured server, not just the active one, so
  sessions and run status on background servers stay live. Replaces refetching
  the session list on switch.
- A dropped stream doubles as the per-server offline indicator.

## Tests and verification

- Golden fixtures for the envelope in `proto/testdata/events/`, decoded by Go,
  Rust and Kotlin.
- Builds: `make check`, `make build-server`, `make desktop-check`,
  `cd apps/android && ./gradlew :app:assembleDebug`.

## Out of scope

- Mobile push notifications (FCM/APNs) for a closed app; planned separately.
- Typing, presence and delivery receipts.
- WebSocket transport.
