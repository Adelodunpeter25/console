# OpenAI speech-to-text — plan

## What already exists (do not rebuild)

Speech-to-text dictation is already end-to-end for Cloudflare + Groq. OpenAI is a third provider in the same system:

- **Capture (clients, unchanged):** Desktop `apps/desktop/src/recording.rs` (cpal, 16 kHz mono WAV, 120s cap) and Android `apps/android/app/src/main/kotlin/com/console/mobile/core/audio/DictationRecorder.kt` (MediaRecorder AAC/M4A, 16 kHz mono). Both feed the composer mic button — desktop `crates/console-ui/src/common/mic_button.rs` + `src/state/stt.rs` (toggle/transcribe/insert), Android `feature/chat/Composer.kt` DictationButton. Mic enables only when `SttStatus.configured`.
- **Wire:** server `/api/stt/*` — `GET /status`, `PUT /config`, `POST /active`, `DELETE /config`, `POST /transcribe` (multipart `audio`, 4 MB cap). Proto `proto/console/v1/stt.proto` (provider is a free string; `SttStatus.accounts[]` is extensible). Clients call it via `console-core/src/services/stt.rs` (Desktop) and `ConsoleApi.kt`/`OkHttpConsoleApi.kt` (Android) — **no client transport changes needed**.
- **Server store:** `apps/server-go/internal/services/stt/stt.go` — one account per provider in `~/.console/stt.json` (0600, env shadows stored), one active provider, saving makes it active. `internal/routes/stt.go` registers the routes; `RegisterSttRoutes(app, stt.NewClient(""))` in `internal/routes/routes.go:157`.
- **Upstream clients:** `internal/services/stt/client.go` — `transcribeCloudflare` (raw audio body) and `transcribeGroq` (OpenAI-compatible multipart `POST /audio/transcriptions`, model+prompt fields, `{text}` response, `{error:{message}}` envelope, 401/403, 429, 413 mapping).

So the work is: add `openai` alongside `cloudflare`/`groq` in the server provider registry, one upstream client func, settings UI in both apps, and fixture coverage. No new endpoints, no proto field changes, no recording/composer changes.

## Decisions to confirm before implementing

1. **Model:** `gpt-transcribe` (OpenAI-recommended current model; `whisper-1`/`gpt-4o-*-transcribe` deprecated, shutdown 2027-02-26). Verified working with user's key.
2. **Filename/format gotcha:** desktop sends `dictation.wav`, Android sends `dictation.m4a` but current Groq client always uploads as `dictation.wav`. For OpenAI, pass through the real filename/extension (thread it through `Transcribe` or derive from content-type) — OpenAI identifies format by extension. Both WAV and M4A are supported upstream.
3. **Default active-provider order:** currently Cloudflare is historical default/fallback in `activeProvider()`/`accountStatuses()`. Keep Cloudflare first (back-compat), OpenAI appended — saving an OpenAI key still makes it active via `Set()`.
4. **No changes to** `MaxAudioBytes` (4 MB), routes, or response shape. `SttTranscript.model` will report `gpt-transcribe` when OpenAI is active (via `ProviderModel`).

## Step 1 — Server: credential store (`apps/server-go/internal/services/stt/stt.go`)

- Add `ProviderOpenAI = "openai"` and `OpenAIModel = "gpt-transcribe"`.
- `normalize()`: accept `openai` in the stored-accounts filter.
- `normalizeProvider()`: add `case ProviderOpenAI`.
- `ProviderModel()`: return `OpenAIModel` for openai.
- `Set()`: like Groq — no account ID (clear it), API key required. `ErrNotConfigured` text: mention OpenAI.
- `envCredentials()`: `OPENAI_API_KEY` (source `env`, shadows stored, same as Groq `GROQ_API_KEY`).
- `accountStatuses()` + `activeProvider()`: add `ProviderOpenAI` to the ordered provider lists (after cloudflare, groq).

## Step 2 — Server: upstream client (`apps/server-go/internal/services/stt/client.go`)

- Add `DefaultOpenAIBaseURL = "https://api.openai.com/v1"`, `openaiBaseURL` field on `Client`, env override `OPENAI_BASE_URL` (mirrors `GROQ_BASE_URL`).
- Extend `NewClientWithBases` (or add `NewClientWithProviders`) for tests; keep `NewClient("")` signature/behaviour.
- `Transcribe()`: `case ProviderOpenAI: return transcribeOpenAI(...)`.
- `transcribeOpenAI`: copy `transcribeGroq` shape — multipart `file` + `model=gpt-transcribe` + same dictation `prompt` hint — with real filename (Decision 2), `Authorization: Bearer <key>`, parse `{text}`, map errors with `openaiUpstreamError` (401/403 rejected key, 429 rate/quota, 413 too large, else capped `error.message`). Never log audio/key. Reuse `capDetail`/`shared.PooledClient(120s)`.
- Optional refactor: generalize Groq/OpenAI multipart into one helper taking (baseURL, model, filename) — only if simpler than duplicating ~50 lines.

## Step 3 — Server: env/CLI + routes touch-ups

- `apps/server-go/internal/cli/commands/env.go`: add `{service: "openai (speech to text)", envVar: "OPENAI_API_KEY"}` to `serviceKeys` (so `console env` prompts/lists it).
- `internal/routes/stt.go`: no shape change; update comment (omitted provider = Cloudflare stays true). Verify `PUT /config` with `{"provider":"openai","apiKey":"sk-..."}` (no accountId) round-trips.
- Proto comment only: `proto/console/v1/stt.proto:16` — add `"openai"`. No field changes, so no regen strictly required.

## Step 4 — Desktop UI

- `apps/desktop/crates/console-ui/src/settings/stt_section.rs`: `stt_provider_name` (`"openai" -> "OpenAI"`); header copy mention OpenAI; `SttConfigModal`: add OpenAI tab, API-key-only field (no account-ID field — reuse Groq branch).
- `apps/desktop/src/state/stt.rs`: allow `openai` in validation, clear `account_id` for openai like groq, update doc comments. Default `provider: "cloudflare"` unchanged.
- `apps/desktop/src/settings_window.rs`: submit guard already only requires account_id for cloudflare — verify openai path.
- `apps/desktop/crates/console-core/src/services/stt.rs` / `types/stt.rs`: **no change**.

## Step 5 — Android UI (`apps/android/.../feature/settings/SttAccountRow.kt`)

- Add `STT_OPENAI = "openai"`, label `sttProviderLabel -> "OpenAI"`.
- `SttConfigSheet`: third `TabPill` "OpenAI"; key-only field (label "OpenAI API key", placeholder `sk-...`); save path already sends null accountId for non-Cloudflare — verify enable condition covers openai.
- `initialProvider`: extend so re-opening preselects active provider if it is openai (currently groq-or-cloudflare only).
- Note text: mention OpenAI uses an API key.
- `ConsoleApi.kt`/`OkHttpConsoleApi.kt`/`AuthRepository.kt`: **no change**.

## Step 6 — Fixtures & verification (per AGENTS.md)

- Update `proto/testdata/stt/status_multi.json` to include an openai account (model `gpt-transcribe`) or add `status_openai.json`; update the three decode suites:
  - `apps/server-go/tests/api/stt_proto_test.go`
  - `apps/desktop/crates/console-proto/tests/stt_json_test.rs`
  - `apps/android/tests/SttFixtureTest.kt`
- Build checks: `make check && make build-server`, `make desktop-check`, `cd apps/android && ./gradlew :app:assembleDebug`. No new test files — verify by running.
- Manual E2E:
  1. `OPENAI_API_KEY=sk-... make dev-server` (or paste key in Settings > Providers > Speech to Text > OpenAI) — status shows OpenAI configured/active, `model=gpt-transcribe`.
  2. Record dictation in desktop + Android composers — text inserted; try M4A (Android) explicitly for filename handling.
  3. Negative: bad key gives "openai rejected the API key (HTTP 401)"; no key gives mic disabled; switch active back to Groq/Cloudflare via Use buttons.
- Commit single-line message, staging only touched files. **Rotate the shared temp key after testing** — never commit it (`stt.json`/`~/.console/env` are outside repo; ensure no fixture contains the real key).

## Out of scope

Live/realtime streaming transcription, diarization, translation endpoint, per-provider model picker, and any change to recording quality/format or the 4 MB/120s caps.
