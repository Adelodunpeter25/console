# Generic Wire Providers Architecture & Implementation Guide

## Status (2026-12-21)

Not implemented. Paths below are re-targeted from the removed TypeScript server
(`apps/server`) to the Go server (`apps/server-go`).

Already in `apps/server-go` (building blocks, all hard-wired to one provider):
- `internal/providers/opencode/` is a working Chat Completions (and Responses)
  client, but only for OpenCode Go: `stream.go` (`runChat`: SSE text,
  `reasoning_content`/`reasoning` → thinking, streamed `tool_calls`
  accumulator, usage), `tools.go` (`ConvertChatTools`), `messages.go`
  (`ConvertChatMessages`), `models.go` (`FetchModels(ctx, client, baseURL)`).
  Base URL, auth headers (`SetConversationHeaders`), model preflight and
  models.dev metadata are OpenCode-specific.
- `internal/providers/shared/` has the reusable pieces: `sse.go`
  (`ParseSSE`), `toolcall.go`, `client.go` (`Transport`), `HTTPError`.
- `internal/providers/apikeys/apikeys.go`: generic pasted-key store
  (`<storage>/provider-keys.json`), keyed by catalog provider id. Reads never
  return the key, not even a masked prefix.
- `internal/routes/providers.go`: `GET /api/providers`,
  `GET /api/providers/:id/models`, `GET /api/providers/credentials`,
  `PUT|DELETE /api/providers/:id/credential`.
- `internal/providers/registry.go` (`Lookup`) and `internal/providers/catalog.go`
  (`ListProviders`, `IsCatalogProvider`, `ResolveLiveModel`, `SupportsAPIKey`)
  are fixed switches over five providers: antigravity, codex, claude, devin,
  opencode.
- `internal/providers/claude/` speaks the Anthropic Messages API, but with
  subscription OAuth, not `x-api-key`.
- Clients already render a key field for any provider whose `authMethod` is
  `api-key`: `apps/desktop/crates/console-ui/src/settings/providers_page.rs`,
  `apps/android/app/src/main/kotlin/com/console/mobile/feature/settings/ProvidersSettings.kt`.

Left to do: all four phases. There is no generic OpenAI-compatible wire, no
presets (OpenRouter, DeepSeek, Groq, Ollama, LM Studio), no endpoint store, no
`custom:<id>` provider ids, no `/api/endpoints` routes and no
Anthropic-compatible (API-key) wire. Groq appears only as a speech-to-text
backend (`internal/services/stt/`), not as a chat provider.

Unifies third-party and user-defined LLM endpoints into a protocol-driven provider system.
Following the architecture proven in `oh-my-pi`, services like **OpenRouter, DeepSeek, Groq, Mistral, Together, Ollama, LM Studio, vLLM**, and arbitrary private proxies are **not** snowflake providers. They are declarative configurations running on top of a single **OpenAI-Compatible Wire Engine** (and eventually an Anthropic Messages Wire Engine).

Target layout (Go packages): `apps/server-go/internal/providers/wire/openaicompat/`,
`apps/server-go/internal/providers/wire/anthropiccompat/` and
`apps/server-go/internal/providers/endpoints/`.

---

## 1. Architectural Principles

### 1.1 Wire Protocol vs Provider Instance
- A **Wire Protocol** is the transport and serialization dialect:
  - `openai-compatible`: Standard `/v1/chat/completions` + `/v1/models` SSE stream with tool-call streaming and reasoning/thinking support.
  - `anthropic-compatible`: Anthropic Messages API (`/v1/messages` with `x-api-key`).
- A **Provider Instance** is simply a declarative configuration binding to a wire protocol.
  The sketch below describes the shape; in Go it becomes a struct in
  `internal/providers/endpoints` (JSON-tagged, stored like `apikeys`):
  ```ts
  interface ProviderEndpointConfig {
    id: string;               // e.g. "openrouter", "deepseek", "ollama", or "custom:<uuid>"
    label: string;            // Display name e.g. "OpenRouter", "DeepSeek", "Local Ollama"
    protocol: "openai-compatible" | "anthropic-compatible";
    baseUrl: string;          // e.g. "https://openrouter.ai/api/v1", "http://localhost:11434/v1"
    apiKey?: string;          // Stored securely, masked on client read
    headers?: Record<string, string>; // e.g. OpenRouter HTTP-Referer, X-Title
    models?: ProviderModelConfig[];   // Discovered or manually pinned models
    isBuiltinPreset?: boolean;// True for standard bundled presets, false for user custom
    createdAt: number;
    updatedAt: number;
  }

  interface ProviderModelConfig {
    id: string;               // e.g. "anthropic/claude-3.7-sonnet", "deepseek-reasoner"
    name?: string;            // Human-readable label
    contextWindow?: number;   // Default: 128_000
    supportsImages?: boolean; // Default: true
  }
  ```

### 1.2 Preset Catalog vs Custom Profiles
Both presets and custom endpoints share the exact same runtime pipeline:
- **Built-in Presets** (zero setup beyond setting an API key):
  - `openrouter`: `https://openrouter.ai/api/v1` (with `HTTP-Referer: ...` and `X-Title: ...`)
  - `deepseek`: `https://api.deepseek.com`
  - `groq`: `https://api.groq.com/openai/v1`
  - `ollama`: `http://127.0.0.1:11434/v1` (keyless by default)
  - `lm-studio`: `http://127.0.0.1:1234/v1` (keyless by default)
- **Custom Endpoints**:
  - Any URL entered by the user (self-hosted vLLM, corporate proxies, custom fine-tunes).
  - Addressed as `custom:<id>`.

---

## 2. Technical Invariants & Gotchas

1. **Tool Schema Shape**:
   Tools go through the existing `opencode.ConvertChatTools` logic (`schemaOrObject`
   substitutes a minimal object schema for an empty one). Move or share it
   rather than writing a second converter, so an empty schema never reaches
   the endpoint.
2. **Streaming Protocol Parity**:
   The engine emits the same `loop.Event` kinds as `opencode.runChat`:
   - `delta.content` -> `loop.EventText`
   - `delta.reasoning_content` / `delta.reasoning` -> `loop.EventThinking`
   - `delta.tool_calls` -> accumulated, then `loop.EventToolCall`
   - final `usage` -> `loop.EventUsage`
3. **Keyless Local Support**:
   Endpoints running on `localhost` or `127.0.0.1` (Ollama, LM Studio) do not require `Authorization` headers when no key is set.
4. **Key Handling**:
   Follow the existing `apikeys` rule: reads return whether a key is configured,
   never the key or a masked prefix. Plain keys are only read inside the
   provider's request path.
5. **Universal Discovery**:
   A single discovery function (generalising `opencode.FetchModels`) calls
   `GET {baseUrl}/models` with Bearer auth, normalizes models to `types.Model`,
   and falls back to manually pinned models when `/models` is disabled or
   blocked.

---

## 3. Phased Implementation Plan

### Phase 1: Shared OpenAI-Compatible Wire Engine
**Goal**: A rock-solid, reusable stream engine that powers any OpenAI-compatible endpoint.

- `apps/server-go/internal/providers/wire/openaicompat/stream.go`:
  - A `Provider{BaseURL, APIKey, Headers, HTTPClient}` implementing `loop.Provider`
    (`RunTurn`), lifted from `opencode.runChat` without the OpenCode-specific
    headers and model preflight.
  - Emits `EventText`, `EventThinking`, `EventToolCall` and `EventUsage`.
- `.../openaicompat/tools.go` and `.../openaicompat/messages.go`:
  - Shared tool and message converters, moved from `opencode/tools.go` and
    `opencode/messages.go` so OpenCode reuses them.
- `.../openaicompat/models.go`:
  - Generic `FetchModels(ctx, client, baseURL, apiKey, headers)`.
- **Verification**: `make check` and `make build-server`, then a manual turn
  against a local Ollama/LM Studio endpoint (text, tool call, thinking). No new
  test files (see `AGENTS.md`).

---

### Phase 2: Preset Definitions & Endpoint Store
**Goal**: Store credentials for presets (OpenRouter, DeepSeek, Groq, Ollama) and user custom endpoints.

- `apps/server-go/internal/providers/endpoints/presets.go`:
  - Declarative preset definitions:
    - `openrouter`: `https://openrouter.ai/api/v1`, headers, default model IDs.
    - `deepseek`: `https://api.deepseek.com`, models `deepseek-chat`, `deepseek-reasoner`.
    - `groq`: `https://api.groq.com/openai/v1`, fast inference models.
    - `ollama`: `http://127.0.0.1:11434/v1`, keyless local defaults.
- `apps/server-go/internal/providers/endpoints/store.go`:
  - Persisted under `utils.ConsoleStorageDir()/endpoints.json`, following
    `apikeys` (path override env var, 0700 dir, 0600 file).
  - CRUD: `List()`, `Get(id)`, `Save(cfg)`, `Delete(id)`.
  - A public view for API output that reports key presence only.
  - Preset keys can keep using `apikeys` (presets become catalog ids with
    `AuthMethod: "api-key"`); custom endpoints keep their key in this store.
- **Verification**: `make check`, `make build-server`; exercise CRUD through the
  routes and confirm the file survives a restart.

---

### Phase 3: Registry Integration & Dynamic Model Injection
**Goal**: Expose both presets and custom endpoints to the client without modifying front-end chat screens.

- `apps/server-go/internal/providers/registry.go` (`Lookup`) and `catalog.go`:
  - In `Lookup(id)`:
    - If `id` matches a preset (e.g. `openrouter`, `deepseek`, `groq`, `ollama`) or starts with `custom:`, resolve the endpoint from store/presets and return an `openaicompat.Provider`.
  - In `ListProviders` / `ListProvidersWithContext`:
    - Append active presets (those with configured keys or keyless local engines) and custom profiles.
    - Expose their models with correct context windows.
  - Extend `IsCatalogProvider`, `SupportsAPIKey`, `ResolveLiveModel` and
    `FindModel` for the new ids, so run resolution gets real context windows.
- `apps/server-go/internal/routes/endpoints.go` (registered from `routes.go`):
  - `GET    /api/endpoints` (list all configured presets & custom endpoints; key presence only)
  - `POST   /api/endpoints` (save/update endpoint configuration)
  - `DELETE /api/endpoints/:id` (delete custom endpoint)
  - `POST   /api/endpoints/:id/probe` (probe connection and fetch models)
- If the endpoint payloads become proto messages (like `catalog.proto`), add
  fixtures under `proto/testdata/` and run the three decode suites listed in
  `AGENTS.md`.
- **Verification**: `make check`, `make build-server`; `GET /api/providers`
  lists the new providers with models.

---

### Phase 4: Anthropic-Compatible Wire Engine
**Goal**: Support Anthropic Messages API format for compatible proxies.

- `apps/server-go/internal/providers/wire/anthropiccompat/stream.go`:
  - `Provider{BaseURL, APIKey}` implementing `loop.Provider`; reuse the
    request/convert code in `internal/providers/claude/` (`convert.go`,
    `stream.go`) but authenticate with `x-api-key` instead of OAuth.
  - Maps top-level system, `x-api-key`, and tool calls.
- `.../anthropiccompat/models.go`:
  - Probes `GET {baseUrl}/v1/models`.

---

## 4. Verification & Testing Matrix

| Test Case | Method | Expected Outcome |
| :--- | :--- | :--- |
| **Build** | `make check` and `make build-server` | Vet and build pass (no new test files, per `AGENTS.md`) |
| **OpenAI Wire** | Manual turn against a local endpoint | Streams text, tool calls, and thinking |
| **Local Ollama** | Keyless local test (`http://127.0.0.1:11434/v1`) | Connects and executes without Authorization header |
| **OpenRouter Preset** | Live or mock with Bearer token | Passes `HTTP-Referer` and executes chat + tools |
| **Client Model Picker** | `GET /api/providers` | Custom and active preset endpoints appear with models |
| **Key Handling** | API query verification | Never returns the key (or any part of it) in logs or JSON responses |
