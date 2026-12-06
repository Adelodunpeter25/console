# Plan: Dedicated `renderImage` Builtin & Tool (and Removing `readFile` Auto-Render)

## Goal
1. Stop `readFile` from auto-rendering every image the agent inspects into the user's chat transcript (`readFile` becomes agent-only).
2. Add a dedicated `renderImage` tool and Code Mode builtin (with `showImage` alias) that takes a workspace image path, `http(s)://` URL, or `data:` URI plus optional `title` and `caption`, and renders it inline in chat via `VisualArtifact`—without requiring HTML boilerplate or `readSkill("render")`.
3. Fix Desktop `ChatImage`'s failed-fetch fallback so broken/missing images show a clear placeholder instead of silently dropping the image and leaving only caption text.

## Current State & Findings
- **`VisualArtifact` already exists end-to-end**:
  - Server (`apps/server-go/internal/agent/tools/tool.go`): `Envelope.Visual` / `ToolResult.Visual` carries `{Version: 1, Spec: json.RawMessage}`.
  - Proto & fixtures (`proto/testdata/visual/image.json`): `VisualSpec` v1 already defines `{version: 1, title?, subtitle?, blocks: [{type: "image", path, alt?}]}`.
  - Code Mode (`apps/server-go/internal/agent/codemode/runtime.go`): `dispatchCall` already captures `res.Visual` into `r.visual` and attaches it to the `Eval` result `Envelope`.
  - Desktop (`apps/desktop/crates/console-ui/src/chat/row.rs:365`) & Android (`apps/android/.../RunActivity.kt:355`): both already render `VisualCard` / `VisualResultCard` whenever `result.visual` is present.
- **Gaps to close**:
  1. `readFile` (`apps/server-go/internal/agent/tools/file_tools.go:131`) currently attaches a `VisualArtifact` with `alt: "Image read: <path> ..."` on every image read, cluttering the transcript with internal agent reads.
  2. There is no standalone tool to explicitly render an image to the user; `render` requires `readSkill("render")` + full HTML.
  3. Desktop `VisualCard` (`apps/desktop/crates/console-ui/src/chat/visual/mod.rs`) and Android `VisualResultCard` (`apps/android/.../VisualResultCard.kt`) currently ignore `spec.title` / `spec.subtitle`.
  4. Desktop `ChatImage` (`apps/desktop/crates/console-ui/src/chat/image.rs`) and Android `WorkspaceImage` (`apps/android/.../WorkspaceImage.kt`) currently assume `block.path` is always a workspace file path and fetch it via `/api/fs/file/raw`; they do not handle `http(s)://` URLs or `data:` URIs, and Desktop `ChatImage` renders nothing for the image box on `WorkspaceImageState::Failed`.

---

## Implementation Plan

### 1. Server: Remove Auto-Render from `readFile`
- **`apps/server-go/internal/agent/tools/file_tools.go`**:
  - Remove `visual := imageVisual(...)` and `Visual: visual` from the image branch of `readFile` (lines 129–147). `readFile` continues to return the inline image part (or vision description / placeholder) to the model, without attaching a `VisualArtifact` for the chat UI.
- **`apps/server-go/internal/agent/tools/image_view.go`**:
  - Remove `imageVisual` if no longer referenced (keep `resolveImagePath` for `renderImage` to reuse).

### 2. Server: `renderImage` Tool (`apps/server-go/internal/agent/tools/render_image.go`)
- **Tool definition**:
  - Name: `renderImage`, Tier: `tools.TierRead` (works in all modes including Plan Mode without `PlanSafe`).
  - Constructor: `NewRenderImageTool(cwd string) tools.Tool` (plus an unbound `RenderImage` default for `DefaultTools()`).
  - Input struct:
    - `Path string` (`json:"path" jsonschema:"required,description=Workspace image path, file:// path, http(s):// URL, or data:image/... URI."`)
    - `Title string` (`json:"title,omitempty" jsonschema:"description=Optional card title shown above the image."`)
    - `Caption string` (`json:"caption,omitempty" jsonschema:"description=Optional caption / alt text shown below the image."`)
- **Validation & resolution**:
  - Trim `Path`; error if empty.
  - **`http://` / `https://`**: validate with `url.Parse` (non-empty host). Pass URL through as `block.path`.
  - **`data:` URI**: validate `data:image/` prefix and reasonable size cap (e.g. `readMaxImageBytes`). Pass URI through as `block.path`.
  - **Workspace / `file://` / `~` path**: resolve via `resolveImagePath(path, cwd)` (reusing `image_view.go`), `os.Stat` to ensure it exists and is a regular file within `readMaxImageBytes`, and sniff magic bytes via `imageutil.SniffMime` (also allow `.svg` if valid XML/SVG) so non-image files fail fast with a clear error.
- **Output**:
  - Build `VisualSpec` v1: `{version: 1, title: title, blocks: [{type: "image", path: resolvedTarget, alt: caption}]}`.
  - Return `tools.Envelope` with concise text `Content` (e.g. `Rendered image "<label>" (<target>).`) and `Visual: &VisualArtifact{Version: 1, Spec: raw}`. No base64 image bytes are returned to the model.

### 3. Server: Registration & Classification
- **`apps/server-go/internal/agent/tools/file_tools.go`**:
  - Add `RenderImage` to `DefaultTools()` so it is always available without `readSkill("render")`.
- **`apps/server-go/internal/run/turns.go`**:
  - In the `DefaultTools()` loop, bind `case "renderImage": toolList = append(toolList, tools.NewRenderImageTool(header.Cwd))`.
- **`apps/server-go/internal/agent/tools/names.go`**:
  - Add aliases: `"render_image": "renderImage"`, `"showImage": "renderImage"`, `"show_image": "renderImage"`.
- **`apps/server-go/internal/agent/tools/classify.go`**:
  - `builtinLabel`: `case "renderImage": return "Render Image"`.
  - `ToolIconKey`: add `"renderImage"` to the `"chart"` case (alongside `"render"`, `"preview"`).
  - `ToolCallSummary`: already extracts `"path"` automatically.

### 4. Server: Code Mode Builtin (`apps/server-go/internal/agent/codemode/`)
- **`bootstrap.go`**:
  - Add `globalThis.renderImage = async function(pathOrOpts, opts) { ... }` supporting both `renderImage("assets/chart.png", { title, caption })` and `renderImage({ path: "assets/chart.png", title, caption })`, calling `bridge.call({ tool: "renderImage", input })`.
  - Alias `globalThis.showImage = globalThis.renderImage`.
- **`help.go`**:
  - Add `renderImage` to `builtinCatalog` under `group: "artifacts"` with signature `renderImage(path, [{title, caption}]) | renderImage({path, title?, caption?})`.
- **`tool.go`**:
  - Add `renderImage` to `SetupHint`'s builtins list.
- **`runtime.go`** (optional enhancement):
  - If a single `code` evaluation calls `renderImage` multiple times, merge `VisualSpec.blocks` into `r.visual` instead of overwriting, so multiple images in one script render together in one card.

### 5. Desktop Client (`apps/desktop/crates/console-ui/src/chat/`)
- **`visual/mod.rs` (`VisualCard`)**:
  - Render `spec.title` (and `spec.subtitle` if present) above the `blocks` column when non-empty.
- **`image.rs` (`ChatImage`)**:
  - Check `workspace_image_target(&self.path)`:
    - `Some(target)`: keep existing `resolve_workspace_path` + `workspace_image_state` (`fs.read_file_bytes`).
    - `None` with `http://` or `https://`: add `remote_image_state(url, cx)` using `reqwest` (or existing HTTP client) + `decode_image`, cached in `REGISTRY.states` with click-to-zoom support.
    - `None` with `data:`: decode base64 payload inline via `decode_image` (cached in `REGISTRY.states`) with click-to-zoom support.
  - On `WorkspaceImageState::Failed` or `None`, render a compact `"Image unavailable"` placeholder box instead of `_ => {}` so failed loads are visually clear.

### 6. Android Client (`apps/android/app/src/main/kotlin/com/console/mobile/feature/chat/visual/`)
- **`VisualResultCard.kt`**:
  - Render `parsed.spec.title` (and `subtitle` if present) above the image blocks when non-empty.
- **`WorkspaceImage.kt`**:
  - Detect `http://`, `https://`, or `data:` prefixes on `path`:
    - If remote URL or `data:` URI, pass `path` directly to Coil's `ImageRequest.Builder(context).data(path)` instead of calling `fsRepository.readFileRawForChat`.
    - Update `ImagePreviewDialog` (or pass `Any` model) so click-to-zoom works for URL/`data:` images as well as `ByteArray`.
    - Otherwise, keep the existing `readFileRawForChat` workspace fetch.

---

## Verification
Per `AGENTS.md`, no new behaviour/unit test files will be created; `proto/testdata/visual/image.json` already matches the `VisualSpec` v1 schema. Verify all targets build cleanly:
1. `make check` and `make build-server`
2. `make desktop-check`
3. `cd apps/android && ./gradlew :app:assembleDebug`
