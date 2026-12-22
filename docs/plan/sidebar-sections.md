# Sidebar sections — custom chat groupings

User-defined, server-synced sections that sit between Pinned and project grouping in the sidebar. Born from wanting a "stashed/Later" bucket without a new lifecycle state: sections are pure organization, no semantics.

## Status (2026-12-21)

Custom sections themselves are not started: there is no `section.proto`, no `/api/sections` routes, no `session_sections` table, no `section_id` on sessions, and no section header or section state on desktop or Android.

Built (the preparatory cleanups this plan folded in):
- **Date grouping removed.** `SidebarSortMode`, `sidebar_sort_mode`, `group_indices_by_date` and `SessionDateGroup` no longer exist anywhere. Grouping helpers moved to `apps/desktop/crates/console-shared/src/session_groups.rs` (`partition_settled`, `partition_snoozed`, `group_indices_by_project`).
- **Desktop Drafts section removed.** `SidebarRow` (`apps/desktop/crates/console-ui/src/layout/sidebar/mod.rs:125`) has no Drafts header. Rows with an unsent draft show a pencil `draft_badge` (`console-ui/src/layout/sidebar/item_row.rs:70`, used in `session_item.rs:425`). `draft_summaries()` (`apps/desktop/src/state/drafts.rs`) now only feeds those badges.
- **Android Drafts section removed.** `buildGroupedProjectSections` (`apps/android/app/src/main/kotlin/com/console/mobile/core/chat/DraftUtils.kt`) builds Pinned → projects → Snoozed → Settled; rows mark drafts via `draftIds` (`feature/home/HomeScreen.kt:488`).

Also landed separately (not part of this plan): a **snooze** state. `snoozed_until` is on `SessionHeader` (field 26) and `SessionListItem` (field 21), with a Snoozed sidebar group above Settled on desktop (`snoozed_group_header` in `console-ui/src/layout/sidebar/group_header.rs`) and Android. This is a lifecycle state, which the "No stashed state" decision below assumed would not exist.

Left: everything in §2 (proto, REST, DB, service, fixtures), §3.1-§3.3 section work on desktop (types, client, state, `section_header`, drop-to-assign, section reorder, "Remove from section", empty-section rendering), the `"new_chat"` draft row at the top of the list (no such row is rendered today), and §4 Android sections.

---

## 0. Decisions (settled in discussion)

- **Sections are global and top-level** — one list across all chats/projects, not nested inside project groups.
- **One section per chat.** `section_id` on the session header; null = unsectioned.
- **Sections do not replace project grouping.** Sidebar order: Pinned → custom sections (manual order) → project groups containing only unsectioned chats → Snoozed → Settled (both unchanged, collapsed at bottom).
- **Date grouping is removed entirely.** The Date/Project `SidebarSortMode` toggle disappears; project grouping is the only mode, chats inside each group sorted by recency. Custom sections are the escape hatch for status/cross-project organization.
- **No "stashed" state.** A section named "Later" *is* the stash. No badges, no reminders, no lifecycle coupling.
- **Drafts sidebar section is removed** on desktop and mobile. Draft state already lives per-chat; closed tabs with unsent text get a draft indicator on the session row instead — an edit/pencil icon, the way Conductor and Amp do it. Mobile already computes `isDraftSession`/`draftPreview`; it keeps the pill/indicator and drops the section.
- **v1 assignment is drag & drop**: drag a session row onto a section header. The context-menu "Move to section" submenu is deferred (current menu has no submenu support).
- **Pinned and section membership are mutually exclusive**, matching the existing pinned↔settled exclusivity: pinning a sectioned chat removes it from the section; moving a pinned chat into a section unpins it. Settled chats leave every section, same as they leave pinned today.
- **Deleting a section unsections its chats** (they fall back into project grouping). Empty sections still render — they are drop targets and keep their manual position.

---

## 1. What Already Exists (verified)

- **`SessionHeader`** (`proto/console/v1/session.proto`) carries `pinned_at`, `settled_at`, `snoozed_until`, `unread`, etc. Sessions PATCH (`apps/server-go/internal/routes/sessions.go`, body struct around `:515`) already accepts `pinned` and distinguishes omitted-vs-null via `bodyFieldsPresent` (`:1035`, used for `projectId`/`cwd` at `:520`) — the exact pattern `sectionId` needs.
- **Projects are the template for a new synced domain**: `proto/console/v1/project.proto` (`ProjectInfo` DTO, no service/rpc — this API is REST-shaped with protojson bodies), `internal/routes/projects.go` (`RegisterProjectRoutes`, called from `internal/routes/routes.go:160`), `internal/services/projects/project_service.go`, `internal/types/project.go`, `internal/db/schema.go` additive column list for `sessions` (around `:291`, the list `snoozed_until` was added through).
- **Sidebar grouping** lives in `apps/desktop/crates/console-shared/src/session_groups.rs`: `group_indices_by_project`, `partition_settled`, `partition_snoozed`. Date grouping (`group_indices_by_date`, `SidebarSortMode`, `SessionDateGroup`) is already gone.
- **Ordering/membership logic** is duplicated in `apps/desktop/src/state/sessions.rs::visible_session_ids` (`:1620`, drives rendering *and* cmd+1-9) and `console-ui/src/layout/sidebar/mod.rs` (`SidebarRow`/`SidebarRowKey` at `:125`/`:150`) — both must learn sections. Collapse state lives in `apps/desktop/src/state/sidebar_sections.rs` (`SidebarSections`: projects, pinned, workspaces, settled, snoozed), persisted through `src/state/layout.rs`.
- **Drag & drop already works**: session rows emit `WorkspaceDrag` (`console-ui/src/layout/sidebar/session_item.rs:247`, payload = `WorkspaceTabConfig::Chat`; type in `console-ui/src/workspace/drag.rs`), panes consume it via `.drag_over`/`.on_drop` (`console-ui/src/workspace/pane.rs`). Section headers can be drop targets with the same machinery; dropping on a section assigns instead of opening a tab. `source_pane_id: None` already marks sidebar-originated drags.
- **Drafts**: `draft_summaries()` (`apps/desktop/src/state/drafts.rs`) lists confirmed drafts (`sidebar_draft_ids`) only. The Drafts section and its exclusion are already removed and the pencil row indicator is in place (see Status).
- **Mobile**: `core/chat/DraftUtils.kt::buildGroupedProjectSections` builds grouped sections with pseudo-keys `"pinned"`, `"snoozed"`, `"settled"` (no Drafts section any more), rendered by `feature/home/HomeScreen.kt` via `SessionSectionHeader.kt`; `DraftUtils.kt` also has `isDraftSession`/`draftPreview`.

---

## 2. Server (server-go)

### 2.1 Proto — new `proto/console/v1/section.proto`

```proto
message Section {
  string id = 1;
  string name = 2;
  double position = 3;        // fractional ordering key; see §2.3
  int64 created_at = 4;
  int64 updated_at = 5;
}
message CreateSectionRequest { string name = 1; }
message UpdateSectionRequest {
  optional string name = 1;
  optional double position = 2;
}
message ReorderSectionsRequest { repeated string ids = 1; }  // full order, top to bottom
message DeleteSectionResponse { string id = 1; bool deleted = 2; }
```

Add to `SessionHeader`: `optional string section_id = 27;` and to `SessionListItem`: `optional string section_id = 22;` (the list rows drive the sidebar; field 20 is taken by `title_pending`).

### 2.2 REST domain — mirror projects

- `GET /api/sections` → bare JSON array of `Section` (protojson, same envelope conventions as projects).
- `POST /api/sections` { name } → created section, appended at end.
- `PATCH /api/sections/:id` { name?, position? } → refreshed section.
- `DELETE /api/sections/:id` → `{id, deleted}`; member sessions' `section_id` set to NULL in the same transaction.
- `POST /api/sections/reorder` { ids: [...] } → applies the full ordering atomically.
- `PATCH /api/sessions/:id` gains `sectionId` (string or explicit null; use `bodyFieldsPresent` like `projectId`). Setting it clears `pinned_at` (mutual exclusivity); the pin path clears `section_id`.

Files: `internal/routes/sections.go` (new), registration in `internal/routes/routes.go` next to `RegisterProjectRoutes`, `internal/services/sections/` (new package, like `internal/services/projects/`), `internal/types/section.go` (new).

### 2.3 DB — `internal/db/schema.go`

- New table `session_sections(id TEXT PK, name TEXT NOT NULL, position REAL NOT NULL, created_at INTEGER, updated_at INTEGER)`.
- `sessions` gains `section_id TEXT` (nullable; match how `project_id` is handled — verify FK conventions in schema.go).
- Position: fractional `REAL` keys (new section = max+1; reorder rewrites keys evenly) avoid a reorder-on-every-insert and keep `ReorderSectionsRequest` simple. If the codebase prefers integers, use int positions + the reorder endpoint rewriting all rows — pick one and stay consistent.

### 2.4 Fixtures

`proto/testdata/section/*.json` for list/create/patch/delete/reorder, plus a session-header fixture carrying `sectionId` in `proto/testdata/session/`, following the existing fixture pattern (tests in `apps/server-go/tests/api/`).

---

## 3. Desktop (apps/desktop)

### 3.1 console-core

- `types`: `Section` struct + `section_id: Option<String>` on the session header type.
- Client methods: `sections.list/create/update/delete/reorder`, session update accepting `section_id`.

### 3.2 State (`src/state/`)

- `sections: Vec<Section>` loaded alongside sessions on connect/refresh; collapsed custom sections added to `SidebarSections` (`src/state/sidebar_sections.rs`) and persisted like `collapsed_projects`.
- `move_session_to_section(session_id, Option<section_id>)` → optimistic update + PATCH; clears `pinned_at` locally when assigning (server enforces too).
- `create_section(name)`, `rename_section`, `delete_section`, `reorder_sections(ordered_ids)` — all optimistic with rollback, same pattern as `set_settled`.
- `visible_session_ids`: pinned → for each section in manual order (skip collapsed) its member sessions by recency → project groups over *unsectioned* chats → snoozed/settled tail in search mode. Search path includes sectioned chats.
- ~~**Remove**: `SidebarSortMode`, date grouping and the sort toggle.~~ Done.

### 3.3 console-ui sidebar

- New `layout/sidebar/section_header.rs` modeled on `project_header` (`layout/sidebar/group_header.rs:141`): name, count, collapse chevron, `.drag_over::<WorkspaceDrag>` highlight + `.on_drop` → assign session to section.
- Section rows render between the Pinned group and project groups; member sessions reuse `session_item.rs` unchanged (they already emit `WorkspaceDrag`).
- **Section reorder**: drag a section header with a small `SectionDrag { id }` payload onto another section header → `reorder_sections`. (GPUI drag machinery already in use; no new dependency.)
- ~~**Draft indicator**: session rows with a confirmed draft show a pencil/edit icon~~ Done (`draft_badge`). Still left: the `"new_chat"` draft has no session to badge: render it as a single row at the top of the main list (above project groups), since it *is* the next-chat composer.
- ~~Remove the Drafts section header/rows and the draft-session exclusion~~ Done.
- Context menu on a sectioned row gains **"Remove from section"**; "Move to section" submenu deferred.
- Empty sections render their header (drop target + stable position).

### 3.4 Edge cases

- Settled chat in a section: hidden with settled, returns to its section on unsettle (section_id untouched).
- Deleting the active session's section: chat stays open, just unsectioned in the sidebar.
- cmd+1-9 follows `visible_session_ids` — sectioned chats get slots in section order.
- Draft on a sectioned chat: badge renders on the row inside the section.

---

## 4. Android (apps/android)

- `ConsoleApi`/`SessionRepository`: sections endpoints + `sectionId` on session models.
- `DraftUtils.kt::buildGroupedProjectSections` / `HomeScreen.kt`: the `"Drafts"` pseudo-section is already gone and rows already show the draft state; add real section groups between pinned and projects, collapsible, ordered by `position`.
- Minimal section management: long-press section header → rename/delete; create via overflow menu. Drag & drop is desktop-first; mobile assignment can be a follow-up (context menu "Move to section" once submenu/simple-picker exists).
- Keep the existing draft pill behavior on the chat screen itself — only the *home/sidebar section* goes away.

---

## 5. Rollout order

1. **Proto + server**: section.proto, routes, service, schema migration, fixtures. Server ships first — old clients ignore `section_id`/`sections` entirely.
2. **Desktop**: core types → state → sidebar rendering → drag & drop. (Drafts-section and date-grouping removal already shipped.) Largest chunk; can land behind the new server alone.
3. **Android**: parity pass.

---

## 6. Open questions deferred

- Context-menu "Move to section" submenu (needs menu nesting support).
- Section icons/colors, section descriptions.
- Mobile drag & drop / section management depth.
- Whether sections should be per-device or account-global (spec assumes global like projects).
