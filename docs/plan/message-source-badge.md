# Message source badge on user bubbles

## What exists today

- `AgentUserMessage` already has `source` (line 62 of `proto/console/v1/message.proto`) — a server-initiated turn tag (`"automation"`, `"webhook"`, `"compaction"`).
- Desktop already renders a source badge above the user bubble: `message_bubble.rs` maps `source` to `(IconName, label)` — "Scheduled run" / "Webhook event" / raw string fallback with a Bell icon (`source_badge`, lines 191-196). `row.rs` passes `source` through from the turn's user message (line 119).
- Android passes `source` into `UserBubble` in `MessageBubbles.kt` (line 32), but I have not confirmed whether `UserBubble` actually renders a badge — check `UserBubble` in the chat feature folder.
- `console.session.prompt` is the canonical singular name; plural `sessions.prompt` is an auto-generated alias (`withPluralAliases` in `registry.go`). There is no `source` argument on `session.prompt` today — the `PromptFunc` callback (session_control.go:200) only carries session_id, text, model, provider, approval, thinking.

## The gap

If a message is sent via `console.session.prompt` from another session/agent, its `source` field is unset. Both platforms' badge logic are no-ops for that prompt. The "Message from [X]" header the user wants can't render because the provenance never reaches `AgentUserMessage.source`.

## Proposed implementation

### 1. Server: accept an optional `source` on `session.prompt`

- `registry.go`: add `"source": str(false, "display label shown above the user message card")` to the `session.prompt` args map.
- `session_control.go`: read `source` from args (on top of the existing fields).
- `PromptFunc`: extend signature with a `source string` parameter.
- Every registration/implementation of `PromptFunc` (search for where it's assigned in `run`) must pass the source through to the run DTO's `Source` field.

Security note: `source` must be a plain display label with no markup interpretation. The desktop raw-string fallback already treats unknown values as literal text via `Bell` + `other`; keep that. A caller can tag its own messages with any label, which is fine — it's their session.

### 2. Desktop: no UI change needed

The badge rendering already exists in `message_bubble.rs`. Once `source` is populated on the message, the existing `source_badge` path renders it above the bubble. Verify the visual matches the requested design (icon + label, muted text) and adjust style only if needed.

### 3. Android: confirm and complete the badge

- Read `UserBubble` in `apps/android/app/src/main/kotlin/com/console/mobile/feature/chat/` to see whether `source` is rendered.
- If it isn't, add a small row above the bubble: icon + label in muted text, matching the desktop treatment and the image's layout ("Message from [icon] [label]"). Use the same source→label mapping as desktop.
- If it is rendered, just verify it handles the raw-label fallback.

### 4. Fixtures

- `proto/testdata/`: there are existing JSON decode fixtures. Since `AgentUserMessage` is not changing shape (we're only populating an existing field at runtime), no proto change is needed. No fixture update required.

### 5. Verification (per AGENTS.md)

- `make check` and `make build-server`
- `make desktop-check`
- `cd apps/android && ./gradlew :app:assembleDebug`
- Proto decode suites only if a proto file changes (none expected here).

## Open questions for the user

1. The image did not come through — need to confirm exact label format ("Message from" prefix vs bare label like desktop's current "Scheduled run"). If the prefix is required, change both platforms' badge strings.
2. Should `session.create` also accept `source`, or only `session.prompt`? The user asked about messages sent via `console.sessions.prompt`, so start there.
3. Should there be a fixed set of allowed source values (server-controlled) or arbitrary caller-supplied labels? Arbitrary labels are simpler and match the existing raw-string fallback, but could produce confusing UI if callers pass long strings. Consider a length cap.
