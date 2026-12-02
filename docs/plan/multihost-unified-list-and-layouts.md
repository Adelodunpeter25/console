# Multi-Host Unified Chat List & Per-Chat Workspace Layouts

## Goal

Eliminate manual machine switching in daily multi-machine workflows:
1. **Unified chat list with host badges:** Show chats/sessions from all configured environments in one sidebar list, with Paseo-style host badges (hidden for the local host, colored icon + label for remote hosts) and an environment filter.
2. **Per-chat server-persisted workspace layouts:** Store each chat's split/tab layout (`PersistedWorkspace`) on the server that owns that chat, so switching between chats—even across different machines or from another desktop—restores the exact layout (chat, files, browser, terminal splits).

Out of scope for this phase:
- Server-to-server `hosts` table in `console-global.db` and agent-to-agent delegation over iroh (Phase 2).
- Cross-server proxying/federation of transcripts or file trees (clicking a remote chat activates that environment's connection under the hood).

---

## Part 1: Per-Chat Workspace Layout on the Server (`apps/server-go`)

### 1.1 Storage (`console-global.db`)
Add a `session_layouts` table in `apps/server-go/internal/db/schema.go`:
```sql
CREATE TABLE IF NOT EXISTS session_layouts (
    session_id TEXT PRIMARY KEY,
    version    INTEGER NOT NULL DEFAULT 1,
    layout_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
```
- `layout_json` is an opaque JSON blob owned by the client (`PersistedWorkspace` serialized as JSON). The server does not parse or migrate split trees—it stores and returns the blob.
- `version` allows future client-side schema evolution without server changes.

### 1.2 HTTP API (`apps/server-go`)
Add two endpoints under the authenticated session routes:
- `GET /api/sessions/{id}/layout` → returns `{ version, layoutJson, updatedAt }` (or `404` / empty if none saved yet).
- `PUT /api/sessions/{id}/layout` → upserts `{ version, layoutJson }` for `session_id`.

### 1.3 Client SDK (`apps/desktop` / `console_core`)
- Add `get_session_layout(session_id)` and `put_session_layout(session_id, version, layout_json)` to the Rust API client.

---

## Part 2: Host Appearance & Multi-Environment Session Aggregation (`apps/desktop`)

### 2.1 Host Appearance on `Environment`
Extend `Environment` (`apps/desktop/src/state/environments.rs`) and `PersistedEnvironment` (`apps/desktop/src/persistence/store.rs`) with optional presentation fields (defaulting cleanly for existing configs):
- `icon`: `Option<HostIcon>` (`server`, `laptop`, `desktop`, `mini`, `cloud`, etc.; default `server`)
- `color`: `Option<HostColor>` (identity color palette; default `none`)
- `badge_display`: `Option<HostBadgeDisplay>` (`name` | `icon` | `hidden`)
  - Default rule (matching Paseo): `is_local_host ? Hidden : Name`.

### 2.2 Multi-Environment Session Pool
Instead of only fetching sessions from `active_env_id`:
- Keep a lightweight per-environment session cache in `ConsoleDesktopApp`:
  `sessions_by_env: HashMap<String, Vec<SessionSummary>>` (plus `env_probes` reachability state already present).
- On startup, environment add/update, and periodic/manual refresh, query `GET /api/sessions` against every configured environment using its own base URL and paired auth token (`server_auth_token(&env.url)`).
- Merge into a unified sidebar list sorted by `updated_at` (or grouped by status/project), tagging each row with `env_id`.
- Add an **Environment filter** dropdown in the sidebar header (`All environments` or a specific environment), plus a **HostBadge** on each row (hidden for local host by default, colored icon + name for remote hosts).

### 2.3 Seamless Cross-Machine Chat Switching
When the user clicks a chat row belonging to `(target_env_id, session_id)`:
1. **Save current chat's layout:** Serialize the current `workspace_root`, `active_pane_id`, `active_tab_id`, and script/terminal tab metadata into `PersistedWorkspace` and flush to the current server (`PUT /api/sessions/{current_id}/layout`) + local in-memory cache.
2. **Switch environment if needed:** If `target_env_id != active_env_id`, call `activate_environment(target_env_id)` with `target_session_id` as the post-switch target (instead of clearing to a blank `pane-main`).
3. **Restore target chat's layout:** Fetch `GET /api/sessions/{session_id}/layout` (using local cache immediately if warm, then reconciling with server response) and hydrate `workspace_root`, `active_pane_id`, and open tabs.
4. **Debounced auto-save:** Whenever splits/tabs change in the active chat, debounce a `PUT /api/sessions/{id}/layout` to the owning server.

---

## Verification Plan
- **Server (`apps/server-go`):** Unit/integration test for `session_layouts` CRUD and `GET/PUT /api/sessions/{id}/layout` via `go test ./tests/... -v`.
- **Desktop (`apps/desktop`):**
  - Unit tests for `HostBadge` resolution (local hidden vs remote name/icon) and unified session list merging/filtering.
  - Manual verification: configure 2 environments, open split panes in Chat A on Server 1 and Chat B on Server 2, click between them in the unified sidebar, and confirm automatic environment switch + exact layout restoration.
