# Web client logic (TypeScript): console-core + console-shared port

Status: proposed, ready to hand off. Scope is the headless client logic only. The Svelte UI is built afterwards by someone else on top of the surface in section 6, so nothing here may import Svelte or touch the DOM.

## 1. Goal and scope

A browser client for the existing Go server, sharing the protobuf schema with desktop, Android and the server. It lives in `apps/web` and does what `apps/desktop/crates/console-core` and `console-shared` do, plus the non-GPUI parts of desktop state (run streaming, event bus, transcript assembly).

In scope (critical features only):

- Account: sign up, sign in, sign out, saved session, server list, per-server access tokens.
- Connection: reachability, status (online / reconnecting / offline / unauthorized), reconnect policy.
- Sidebar data: session list, grouping (Pinned, projects, Snoozed, Settled), row status, live updates from the event bus.
- Chat transcript: open a chat, paginate older turns, live run streaming, thinking, tool calls, changed-file chips, ask-question prompts, queued prompts and steer, abort, context usage.
- Composer logic: send a prompt, providers and models, approval mode, thinking level, `$` `/` `@` autocomplete, attachments and pastes.

Out of scope for v1: terminal, browser / computer / device streams, iroh, egress, Chrome import, MCP, automations, webhooks, pull requests, ports, scripts, git and diff panels, settings pages, updates, push, speech-to-text.

## 2. Repo rules that apply (from AGENTS.md)

- Commit after every task, single-line message, stage only the files the task touched.
- Do not create test files, with one exception: protobuf fixture decode tests that read `proto/testdata/`. Put them in `apps/web/tests/`. No behaviour tests. Scratch tests are fine to check your own work, but delete them before committing.
- Everything else is verified by building (`npm run check`, `npm run build`).
- Minimal change, follow existing patterns. Comments only for a non-obvious why.
- Never touch, revert or discard changes you did not make. Report compile errors from other work instead of fixing them.

## 3. Wire facts (verified against the repo)

### Control plane (account)

Base URL default: `https://control-plane.adelodunpeter.workers.dev` (`console-core/src/account.rs`). Plain JSON, not proto. Errors are `{ "error": { "code", "message" } }`.

| Call | Body / reply |
|---|---|
| `POST /v1/auth/signup` | `{ email, password, display_name }`. Returns the account only; the desktop then signs in. Password must be 8 to 256 characters. |
| `POST /v1/auth/login` | `{ email, password, device_name?, platform?, device_id? }` returns `{ token, device_id, expires_at, account: { id, email, display_name } }` |
| `POST /v1/auth/logout` | Bearer account token |
| `GET /v1/me`, `PATCH /v1/me` | profile |
| `GET /v1/app/servers` | `{ servers: [{ id, name, platform, version, base_url, iroh_url, relay_url, last_heartbeat_at }] }` |
| `POST /v1/app/token` | `{ server_id }` returns `{ token, expires_at }` (milliseconds). A 15 minute token one server accepts as this account. |

Error codes seen: `invalid_credentials` (401), `email_taken` (409), `invalid_email`, `invalid_password`, `invalid_display_name`, `unauthorized` (401, the saved sign-in is dead), plus rate limiting.

Rules to copy from `apps/desktop/src/state/account.rs`: refresh a server token when less than 60 s remain (`TOKEN_MARGIN_MS`), and allow only one mint in flight per server (`mint_lock`). The account token has the shape `x.<sessionId>.y`; the id servers know this sign-in by is `acct:<sessionId>`. That id is also the `origin` on event-bus events this client causes, so it must be computed the same way for echo suppression.

### Server API

- Every `/api/*` route needs `Authorization: Bearer <server token>`. Pairing (`POST /api/auth/pair`) is public; the web client does not use it, but a paired device token is a handy way to test without the control plane.
- Most responses are the envelope `{ success, data, error?, cancelled?, seq?, hasMore? }` with protojson in `data` (int64 arrive as quoted strings). `seq` on list responses is the event-bus cursor to open `/api/events?since=` with.
- Binary protobuf (`application/x-protobuf`) is the default, and JSON only when `Accept: application/json`, for: `GET /api/sessions/:id/bootstrap`, `GET /api/sessions/:id` (paginated messages), and the tool-result route `GET /api/sessions/:id/messages/:messageId/results/:callId`. Everything else is JSON.
- Bootstrap query: `?lazy=scripts,changes`; optional delta `&have=<turn hashes>&haveChanges=<hash>` (see `utils/bootstrap_delta.rs`). Skippable in v1: fetch whole.
- Run: `POST /api/sessions/:id/run` with camelCase body `{ prompt, contextFiles, modelId, provider, approvalMode, thinkingLevel, attachments[{ data|path, mimeType }], annotations, clientMessageId }`. Answers 400, 404, 409 (a run is already active) or an SSE stream. `clientMessageId` makes a resend safe; support is advertised by `GET /api/version` `features` containing `clientMessageId`.
- Attach: `GET /api/sessions/:id/run/stream?since=<seq>`; 409 means no active run. Other run routes: `/abort`, `/answer`, `/queue` (GET, POST, PUT, DELETE), `/steer`, `/context`, `/compact`.
- SSE framing: `event:` name, `id:` is the hub sequence (resume cursor), `data:` is JSON with a `type` field. Heartbeats are comment lines (`: ping`). Send `X-Ping-Seconds: 5` (server clamps to 5..15 and echoes it) and `X-Text-Once: 1` (server leaves out the repeated step text; rebuild it as in `utils/step_text.rs`). A stream silent for 3 pings is dead.
- Event types (`AgentSessionEvent`, `console-core/src/types/events.rs`): sessionStart, turnStart, modelStreamStart, modelStreamPart, modelStreamEnd, toolExecutionStart, askQuestion, questionResolved, toolExecutionResult, toolExecutionEnd, streamReset, compaction, turnEnd, subagentStart / Activity / End, backgroundWork Started / Progress / Completed / Failed / Cancelled / Continue, sessionEnd, sessionTitleUpdated, sessionApprovalModeUpdated, error, queueUpdated, contextUpdate. Nested payloads (ToolCall, ToolResult, assistant turn, stream part) are proto messages in protojson.
- Event bus: `GET /api/events?since=<seq>`. Frames are a `BusEvent { seq, entity, id, op, version, projectId?, origin?, data? }` or a `reset` (cursor out of range: refetch lists and reconnect with the reset seq). Apply an event only when its version is newer than the held one; skip events whose `origin` is this device.
- Session sidebar status comes from the server: `rowStatus` is `running | needs_attention | unread | done | quiet | snoozed`, and local run state outranks it (desktop `RowStatus::resolve` in `session_item.rs`).

### Timing constants (copy, do not invent)

From `console-shared/src/realtime.rs`: offline only after 2 failures and 50 s; retry delay doubles up to 30 s; bus idle timeout 45 s. Run attach backoff and send retries: `apps/android/.../data/stream/RunStreamController.kt` (6 send tries, 3 for a server without `clientMessageId`; attach backoff 250 ms to 10 s). Desktop bus reconnect: 250 ms base, 10 s max, delay resets only after 10 s of stable stream.

## 4. Layout

```
apps/web/
  package.json  vite.config.ts  svelte.config.js  tsconfig.json  index.html
  src/main.ts  src/App.svelte        placeholder only, the UI comes later
  src/lib/gen/                       generated protobuf-es code (not hand-edited)
  src/lib/shared/                    console-shared port: pure functions, no I/O
  src/lib/core/                      console-core port: account, transport, SSE, services, types
  src/lib/state/                     headless controllers (run, bus, transcript, sidebar, composer)
  tests/                             fixture decode tests only
```

Hard rule: nothing under `src/lib/{shared,core,state}` imports `svelte` or uses the DOM. Web platform APIs that exist in Node 20 too (`fetch`, `AbortController`, `TextDecoder`, `crypto`) are fine; storage goes through an injected `Storage`-shaped object so the core stays portable. Reactive values use the Svelte store contract (an object with `subscribe(run)` returning an unsubscribe function) implemented by hand, so the UI can use `$store` without the core importing Svelte.

## 5. Source map (port the behaviour, not the structure)

| TypeScript | Source of truth |
|---|---|
| `shared/realtime.ts`, `cursors.ts` | `console-shared/src/realtime.rs`, `cursors.rs` |
| `shared/session-groups.ts` | `console-shared/src/session_groups.rs`, plus row status resolution in `console-ui/src/layout/sidebar/session_item.rs` |
| `shared/tool.ts`, `format.ts`, `path.ts`, `time.ts`, `usage.ts`, `change-summary.ts` | same-named files in `console-shared/src`, plus `console-ui/src/utils/time.rs` (working elapsed) |
| `shared/composer/*` | `console-shared/src/composer/{mentions,trigger,bubble,paste,file_comments}.rs` |
| `shared/markdown/{file-links,mend}.ts` | `console-shared/src/markdown/{file_links,mend}.rs` (`mend` closes hanging markdown while text streams) |
| `core/account.ts` | `console-core/src/account.rs` (`AccountApi`) |
| `core/server-token.ts` | `apps/desktop/src/state/account.rs` (margin and mint lock) |
| `core/transport.ts` | `console-core/src/utils/http_transport.rs` (envelope decode, `HttpStatusError`, `never_sent`, `reply_was_lost`) |
| `core/sse.ts`, `step-text.ts` | `utils/sse_reader.rs`, `utils/step_text.rs`; use `fetch` with a streamed body, since `EventSource` cannot send headers |
| `core/connections.ts` | `console-core/src/connections.rs` |
| `core/services/*` | `console-core/src/services/{session,run,events,provider,project,assist,drafts,usage}.rs`, session subset only |
| `core/types/*` | `console-core/src/types/*` (view models converted from proto at the boundary) |
| `state/run-controller.ts` | Android `data/stream/RunStreamController.kt`, desktop `state/run.rs` |
| `state/event-bus.ts` | desktop `state/event_bus.rs`, Android `core/realtime/EventBusCoordinator.kt` and `EventBusCursors.kt` |
| `state/transcript.ts` | desktop `console-ui/src/chat/transcript_view/`, `state/run_events.rs`, `state/transcript_wiring.rs`, `state/session_messages.rs` |
| `state/sessions.ts` | desktop `state/sessions.rs` (list, grouping, collapse state) |
| `state/composer.ts` | desktop `state/autocomplete.rs`, `drafts.rs`, `attachments.rs` |

## 6. Public surface the UI will consume

Shapes may be refined, but the UI needs all of these to exist and be reactive:

```ts
const app = createConsoleWeb({ storage, controlPlaneUrl })
app.account            // Readable: signedOut | busy | signedIn(profile) + error message
app.account.signIn(email, password) / signUp(name, email, password) / signOut()
app.servers            // Readable<ServerEntry[]> with name, status, address in use
app.server(id)         // ServerHandle
  .sessions            // Readable<SidebarModel>: grouped rows with resolved row status
  .openChat(sessionId) // ChatController
ChatController:
  transcript           // Readable<TranscriptView>: turns, hasMore, loadOlder()
  run                  // Readable<RunState>: idle | sending | working(startedAt) | reconnecting | error
  pendingQuestion, queue, context, draft
  send(prompt, opts) / abort() / answer(requestId, value) / steer(queueId)
  models, approvalMode, thinkingLevel, autocomplete(trigger, text, cursor)
```

A turn view holds: user message (display text with mention ranges), optional wake label, the run activity (status, startedAt, elapsed, ordered events of thinking / text / tool calls with label, icon, summary and result), final assistant responses, and changed-file chips. While a run streams, the live partial turn is part of the same view so the UI never stitches two sources.

## 7. Phases (one PR, commits per task)

### Phase 0: scaffold and codegen

- Vite + Svelte 5 + TypeScript app in `apps/web` with a placeholder `App.svelte`.
- protobuf-es v2 codegen: add `proto/buf.gen.web.yaml` (separate template so the Go output is untouched), run through `@bufbuild/buf` from npm so no system install is needed. `npm run proto` writes `src/lib/gen`; run it from `predev` and `prebuild`.
- Makefile targets `web-check` and `web-build`, matching `desktop-check`.
- First fixture tests (`tests/`): session list and bus event, decoding `proto/testdata/session/list.json` and `proto/testdata/events/event.json` with `fromJson`. Add a 4th decode command to the AGENTS.md test list.
- Accept when: `npm run check`, `npm run build`, `npm test` pass and `make proto` still works.

### Phase 1: shared logic

Port the pure functions from the table in section 5. The Rust source is the specification; keep behaviour identical, including edge cases.

- Accept when: it typechecks and a scratch comparison against known inputs from the Rust code matches. Delete scratch files.

### Phase 2: account, transport, token cache, connections

- Account client for the calls in section 3, with typed errors that carry `status` and `code`, and a `userMessage()` like `account.rs`.
- Saved sign-in in `localStorage` through the injected storage; also persist a stable `device_id` and send `platform: "web"` and a readable `device_name`.
- Server token cache with the 60 s margin and one mint in flight per server; on a 401 from a server drop the token and mint once more; a control plane `unauthorized` ends the sign-in.
- Transport: bearer header, envelope decode, `HttpStatusError`, idle read timeout through `AbortController`, failure classification (unreachable / unauthorized / server / other).
- Connections: one client per server, status machine and grace rules from `realtime.ts`. Use only `relay_url` (https). Skip an empty one and report "no public address" as its own status.
- Accept when: a scratch Node script signs in against a local control plane (`npm run dev` in `apps/control-plane`) and lists servers.

### Phase 3: REST services and types

Sessions (list with cursor, header, bootstrap in binary, older turns, tool result and call bodies, create, update, settle / unsettle, snooze / unsnooze, read / unread, delete / restore, fork, context, changes for chips), providers and models, projects (list), assist (`$` `/` `@`), uploads and pastes, drafts, version features.

- Convert proto types to plain view models at the boundary: int64 is `bigint` in protobuf-es, so turn epoch milliseconds into `number` there and nowhere else.
- Fixture tests for each message family used: session, message, event, notification, catalog, assist, drafts.
- Accept when: a scratch script, using a paired device token from a local `make dev-server`, lists sessions and opens a chat through the binary bootstrap.

### Phase 4: streams

- `sse.ts`: whole-line framing, `event` / `id` / `data`, comment pings, idle timeout of 3 pings, abort support.
- `run-controller.ts`: start, attach with `since`, resend with `clientMessageId`, 409 handling, `streamReset` leading to a transcript refetch, backoffs and retry limits from Android, user abort versus network drop.
- `event-bus.ts`: one stream per server, cursor from list `seq`, `reset` handling, version gate, own-origin skip, session event leading to a debounced header fetch (400 ms), reconnect delays above.
- Accept when: a scratch script drives a real run end to end (send, stream, abort, reconnect by killing the connection once).

### Phase 5: state and the public surface

Transcript assembly (turns from bootstrap plus live events plus finalize), sidebar model, composer logic, `createConsoleWeb`. Accept when the surface in section 6 exists, typechecks, and the scratch end-to-end script runs through sign-in, server list, sidebar, open chat, send, stream, answer a question, abort.

## 8. Server prerequisites (not part of this task; tracked separately)

Needed before the UI can work from a browser tab. The Node scratch scripts above do not need them.

1. CORS on the Go server. There is none today. Add a middleware next to compress and recover in `apps/server-go/internal/routes/routes.go`, registered before `RequireDeviceToken` so preflights are answered before auth. Origins from an env var (Pages domain and the Vite dev origin); allow GET POST PUT PATCH DELETE OPTIONS; allow headers `Authorization`, `Content-Type`, `Accept`, `X-Ping-Seconds`, `X-Text-Once`; expose `X-Ping-Seconds`. Check whether Chrome needs `Access-Control-Allow-Private-Network` when a public page calls `http://localhost`.
2. CORS on the control plane (`apps/control-plane/src/index.ts`): handle OPTIONS and add the headers to every response, same allowlist.
3. Public address in the heartbeat. `serve.go` fills `PublicURL` from `tunnel.ReadInfo`, which for iroh carries only the node ID, so the control plane stores an empty `public_url` and the web client has nothing to call. Report the OpenTunnel URL (`opentunnel.ReadInfo`, as `webhookBaseURLFromDir` in `routes/webhooks.go` already does) when it is ready. It runs next to iroh by default; `CONSOLE_WEBHOOK_TUNNEL=off` removes it, and then that server is unreachable from the web.
4. Later: accept `?token=` on `/api/terminals` (add it to `deviceStreamPath` in `device_auth.go`) when the terminal is added.

## 9. Verification

- Build checks only: `npm run check`, `npm run build`, plus the fixture decode suite. No behaviour tests are committed.
- Existing suites must stay green when a proto changes: Go, Rust and Kotlin commands from AGENTS.md, plus the new web one.
- Use scratch Node scripts (deleted before committing) for the end-to-end checks listed per phase.

## 10. Pitfalls

- Cross-origin response headers are hidden unless exposed; without `X-Ping-Seconds` the client must fall back to the 15 s default.
- `EventSource` cannot send `Authorization`; every stream uses `fetch`.
- A stream body can split a line across chunks; buffer to whole lines before parsing (see `whole_lines` in `sse_reader.rs`).
- Run and bus streams must stop cleanly on abort, sign-out and server switch; never leave a reader open.
- Never share one mutable client across servers (see the header comment in `connections.rs`).
- Optional proto fields are `undefined` when unset; the server relies on unset versus zero in places (for example `thinkingLevel`, `snoozedUntil`).

## 11. Defaults taken (change before starting if you disagree)

- Generated TypeScript is produced at build time, not committed, like Rust and Kotlin.
- Bootstrap delta caching and IndexedDB are left out of v1.
- Server changes in section 8 are done separately from this PR.
