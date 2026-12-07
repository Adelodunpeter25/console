# Porting the Desktop App to zgx

Status: draft for review
Owner: desktop
Baseline: `apps/desktop` @ `cac0b19d` (110,344 lines of Rust across 392 files)
Target: [zeronsh/zgx](https://github.com/zeronsh/zgx) 0.2.x, edition 2024, Rust 1.95+

---

## 0. The decision

We move the desktop UI layer from GPUI to zgx. The data layer does not move at all.

Concretely:

- **Stays as-is (17,954 lines, zero GPUI):** `console-proto`, `console-shared`, `console-iroh`, and effectively all of `console-core` (two GPUI mentions, both comments). The protobuf types, HTTP/SSE transport, session model and iroh tunnel are untouched.
- **Rewritten (~88,000 lines):** `console-ui` (56,763) and `apps/desktop/src` (35,627). Every file is rewritten by hand from the existing source, not transpiled.
- **Deleted outright (~3,000 lines):** the native webview host, objective-C menus/notifications, and the whole terminal grid implementation. zgx owns those.

The reason to do it: GPUI costs us a maintained fork (`gpui-fast`), a pinned editor fork (`gpui-editor`), three `[patch]` blocks and a `Cargo.lock`-held revision — and the fork provides no accessibility tree, no find-in-page, no i18n, no typed drag-and-drop, no damage tracking, and no introspection protocol. zgx provides all of those as first-party primitives, in one workspace, with its own forks vendored and documented in-tree.

---

## 1. Ground rules

These constrain every decision below. If a proposal violates one, it is wrong.

1. **Behaviour-exact, not pixel-exact.** Every interaction, keybinding, state transition, animation curve, hover/active/focus rule and layout decision is reproduced. Glyph positions, wrap points at boundaries and hairline widths will differ by fractions because the text stack (cosmic-text/harfrust/swash vs. gpui's) and the quad rasteriser differ. We accept "indistinguishable by eye" and do **not** build a pixel-diff gate.
2. **No Zeron code reuse.** `crates/zgx-desktop/examples/zeron*.rs` and `support/*` are **reference reading only** — not a dependency, not vendored, not copied, not linked. Useful when we are stuck on how to express a frosted popover or an expanding pill in zgx idiom; otherwise ignored.
3. **No framework widget that changes our look.** Take zgx's *machinery* (split dividers, popover placement, modal focus scoping, virtual list ranges, keymaps, scroll views, drag payloads, damage tracking). Keep our own chrome: sidebar rows, tab bar, menus, tooltips, scrollbars, pills. Where a zgx widget is already visually identical (caret, focus ring, checkbox), take it.
4. **The editor is zgx's.** We adopt `widgets::EditorHandle` and drop vim mode for v1 (see §3). We do not port `gpui-editor`.
5. **State is plain Rust.** `Entity<T>` + `Context<T>` + `cx.notify()` is not emulated. State structs hold `Signal`s; views read them; writes propagate. See §6.
6. **Waves ship working windows.** No wave leaves the app unable to build and launch. The current app keeps building on `main` until the port replaces it.

---

## 2. What zgx is

One workspace, one resolver:

| Crate | What we get |
| --- | --- |
| `zgx` | Signals/reactive runtime, retained damage-tracked scene, layout (Taffy fork), text (cosmic-text/harfrust/swash forks), editor, find-in-page, virtual lists, canvas, rich text, web view controller, terminal widget, theme tokens, actions/keymaps, i18n, accessibility semantics, `inspect` devtools |
| `zgx-desktop` | Native host: winit windows, IME, clipboard, AccessKit, native menus/dialogs/prompts, notifications, URL/reopen events, window controls, file drop, macOS CoreVideo surfaces, app bundle |
| `zgx-components` | Data grid, tree view, tabs, toast, command palette, select/combobox, calendar — machinery only |
| `zgx-terminal` | Alacritty-derived screen model, pty, sixel, search, Ghostty on macOS |
| `zgx-gpu` / `zgx-text` | wgpu renderer (Metal/D3D12/Vulkan, GL fallback) and font stack |

Entry point:

```rust
use zgx::compose::prelude::*;
use zgx_desktop::{Application, WindowOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    Application::new()
        .font(FontData::from_static(include_bytes!("../assets/Inter.ttf")))
        .window(WindowOptions {
            title: "Console".into(),
            width: 1320.,
            height: 880.,
            ..Default::default()
        })
        .run(|cx| {
            cx.render(shell());
        })
}
```

The mental model change is one sentence: **the tree mounts once, and a signal write updates only the nodes that read it.** There is no re-render.

### Pinned versions

```toml
zgx = "0.2.1"
zgx-desktop = "0.2.1"
zgx-components = "0.2.1"
zgx-terminal = "0.2.1"
```

zgx ships alone as crates.io releases; a handful of its dependencies (winit, wgpu-hal, AccessKit adapters) are patched only inside its own repository. We take the released crates first and add patches from zgx's git only if we hit one of the documented gaps (§10, R6).

---

## 3. The editor: yes, zgx has one

This was the blocking question. It is resolved: zgx's text editor is a real code editor, not a textarea.

### What `widgets::EditorHandle` gives us

| Capability | API |
| --- | --- |
| Bind a document | `compose::editor_view(label, EditorValue, multiline)`, `text_area`, `text_area_value` |
| Per-line syntax highlighting, incremental | `set_highlighter(Option<Highlighter>)` where `Highlighter = Rc<dyn Fn(&str, u32) -> (LineColors, u32)>` — asked only for visible lines, carries block-comment/string state between lines, re-asks only for a changed line |
| Per-span styling (weights, backgrounds, chips) | `set_span_highlighter(Option<SpanHighlighter>)` |
| Gutter marks | `set_line_marks(Option<LineMarks>)` |
| Row washes and ranges | `set_decorations(Vec<(Range<usize>, Color)>)` |
| Collapsing ranges (folds) | `set_gaps(Option<Rc<dyn Fn(usize, GapDir) -> bool>>)`, `on_gap`, `on_gap_input` |
| Line numbers, wrap, read-only, typography | `set_line_numbers`, `set_wrap`, `set_read_only`, `set_typography(color, size, FontStyle)`, `set_indent`, `set_line_insets` |
| Navigation | `scroll_to_line(line, RowAlign)`, `set_current_line`, `on_top_line` |
| Caret / selection | `on_caret(Caret)`, `selection()`, `set_selection`, `select_all`, `caret_side`, `set_caret_style` |
| Atoms (inline chips: mentions, citations, equations, SVG) | `insert_atom`, `set_atom_name`, `set_atom_style`, `set_atom_wash`, `atom_at`, `on_atoms`, `set_atom_codec`, `paste_with_atoms` |
| Editing primitives | `undo`, `redo`, `copy`, `cut`, `paste`, `insert_text`, `replace_text`, `set_composition`, `commit_composition`, `cancel_composition` |
| Horizontal sync across panes | `set_group_scroll(group, x)`, `group_scroll`, `on_group_scroll` |
| Long documents | line-index layout: a 100k-line file shapes only the lines in view; ~4 bytes of index per line |
| IME, spellcheck, caret edges | `set_composition`, spelling hooks, `set_caret_edges` |

That covers essentially all of `editor_ui::EditorView`'s surface as we use it, plus the fold/collapse primitive we currently lack.

### What zgx does **not** have

- **No diff view.** No split/unified diff, no hunk model, no per-line add/remove gutter glyphs, no comment anchors.
- **No vim mode.**
- **No wire protocol for save handlers / dirty state.** We keep that in our own code — it is application logic, not editor logic.

### The decision

1. **Adopt `EditorHandle` for file viewing and editing.** `file_viewer.rs`, `editor_views.rs` and `code_viewer.rs` become thin wrappers that build a `Highlighter` from our existing `markdown/highlight.rs` token mapping.
2. **Drop vim mode for v1.** `with_vim_mode(true)` disappears. This is a deliberate product decision taken to unblock the port; §10 R4 covers adding it back if we miss it.
3. **Build diff on zgx primitives ourselves** (~1,200–1,800 lines of new code, not a translation):
   - **Unified + split rows**: two `EditorHandle`s in a `row()` for split, one for unified, each read-only, with `set_group_scroll` keeping their horizontal offset in sync.
   - **Added/removed washes**: `set_decorations` with the line byte ranges and our `theme.diff_added` / `theme.diff_removed` colours.
   - **Gutter glyphs**: `set_line_marks`.
   - **Hunk collapse**: `set_gaps` — exactly the fold mechanism, and better than what we have.
   - **Comment anchors**: our own overlay layer painted with `canvas` against `scene.bounds(editor.node)` plus `on_caret` geometry, pointing back into `state/file_comments.rs` (unchanged logic).
4. **Keep `syntax`/`lumis`.** The `syntax` crate is 0.1.0 with one dependency (`lumis`, tree-sitter based) and **no gpui dependency**. `markdown/highlight.rs` (46 lines mapping `Capture` → `TokenClass`) and the `LanguageRegistry` usage port verbatim; only the adapter to `Highlighter` is new. We keep our language list and our GitHub Dark/Light presets as our own palettes.

Net: we remove `gpui-editor` from our dependency tree and gain fold/collapse, span highlights and incremental per-line rehighlighting we did not have.

---

## 4. Target layout

```
apps/desktop/
  Cargo.toml                  # workspace: console-core, console-proto, console-shared,
                              # console-iroh, console-ui, console-app
  src/                        # console-app binary (rewritten)
  crates/
    console-core/             # UNCHANGED
    console-proto/            # UNCHANGED
    console-shared/           # UNCHANGED
    console-iroh/             # UNCHANGED
    console-ui/               # REWRITTEN
  assets/                     # unchanged; loaded eagerly into FontData/SvgData/ImageData
  scripts/                    # build.sh, package.sh, dev.sh, installer.nsi — updated
```

The workspace loses the three `[patch]` blocks, the `gpui`/`gpui_macros`/`gpui_platform` git dependencies, the `syntax`/`editor-ui` git pins, and `termy_core`. It gains `zgx`, `zgx-desktop`, `zgx-components`, `zgx-terminal` and `lumis` directly.

---

## 5. Translation cheat sheet

Most of our style code is mechanically portable. These are the rewrites an engineer will hit constantly.

### Layout and style

| GPUI | zgx | Notes |
| --- | --- | --- |
| `.gap(px(12.))` | `.gap(12.)` | 2,447 `px(` calls; zgx takes logical pixels directly |
| `.flex_1()` | `.grow()` | 144 sites |
| `.flex_none()` | `.shrink_0()` | 140 sites |
| `.w(px(280.))` / `.w_full()` | `.w(280.)` / `.w_full()` | identical |
| `.p/.px/.py/.pt/.pr/.pb/.pl(px(n))` | same without `px()` | |
| `.bg/.text_color/.border_color` | same | colours are `zgx::style::rgb` / `Color(r,g,b,a)` |
| `.rounded(px(8.))` | `.rounded(8.)` | |
| `.hover(\|s\| s.bg(t))` | **verbatim** | 384 interaction sites |
| `.active(...)`, `.focus(...)` | `.active(...)`, `.focus(...)` | verbatim |
| `.disabled(\|s\| ...)` | `.disabled(bool)` + `.disabled_style(\|s\| ...)` | signature differs |
| `.when(cond, \|el\| ...)` | branch while building, or style-side `.when` | 189 + 116 `when_some` sites |
| `.cursor_pointer()` | `.cursor(Cursor::PointingHand)` | |
| `.shadow_sm()` etc. | `.shadow(...)` with our own values | 25 call sites; audit each |
| `.overflow_hidden()` | `.overflow_hidden()` | also `.overflow_x_hidden()` etc. |
| `.id(...)` | `.id(...)` | 360 sites; keeps identity across reorders |
| `.on_mouse_down(btn, \|ev, window, cx\| ...)` | `.on_event(...)` / typed listeners | 118 sites — largest mechanical risk, see R2 |
| `.on_key_down(...)` | `on_action` + `Keymap` | 17 sites |
| `deferred(...)`, `anchored(...)` | `popover(...)`, `menu(...)`, `modal(...)` | 25 sites |
| `uniform_list(...)`, `list(...)` | `virtual_list(offset, row_h, overscan, ..)` or measured virtual list | 72 sites |
| `canvas(\|bounds, window, cx\| ...)` | `canvas(\|c\| ...)` with paths/quads/gradients | 25 files |
| `AnyElement` | `View` | 183 sites |
| `SharedString` | `String` / `Arc<str>` | 146 sites |

### State

| GPUI | zgx |
| --- | --- |
| `struct Foo` + `impl Render for Foo` | plain struct + `fn foo() -> View` |
| `Entity<Foo>` / `WeakEntity<Foo>` | `Rc<RefCell<..>>`, `Signal<T>`, or a `provide`d service |
| `cx.notify()` (575 sites) | write the signal; only readers update |
| `cx.spawn(async move { .. })` (202) | `tokio::spawn` for IO, `cx.tasks.spawn_scoped` for view-owned work |
| `cx.background_executor().timer(d)` (47) | `zgx::timer::sleep(d)` |
| `cx.listener(\|this, ev, window, cx\| ...)` (93) | closure capturing the signal it writes |
| `cx.subscribe` / `observe` | `effect` / signal read subscription |
| `impl Global` + `cx.global::<T>()` | `provide(value, subtree)` + `cx.service::<T>()` |
| `impl EventEmitter<E>` + `cx.emit` | signal writes, or a channel |
| `Action` + `KeyBinding::new` + `cx.bind_keys` (124 sites) | `zgx::actions::{Action, KeyBinding, Keymap, KeyContext, Keystroke}` + `.keymap(..)` + `.on_action(..)` |

### Native

| GPUI | zgx |
| --- | --- |
| `gpui_platform::application().with_assets(A)` | `Application::new().font(..)` and eager asset load |
| `App::prompt_for_paths` / `_new_path` | `zgx_desktop` file dialogs (portals on Linux) |
| `set_menus` | `zgx_desktop` owned native menus |
| `UNUserNotificationCenter` (our `macos_notifications.rs`) | `zgx_desktop::notify` |
| `wry::WebView` + our `BrowserHost` | `zgx::web_view::{WebView, WebViewOptions, SchemeHandler}` |
| `termy_core` grid + canvas paint | `zgx_terminal` |

---

## 6. The state layer

`src/state` is 26,336 lines across 62 files; 58 of them touch `Entity`/`Context`. It is the largest mechanical unit and the least interesting, so the rule is: **port state alongside the view that needs it**, never in a single sweep.

Shape of a typical conversion:

```rust
// Before (GPUI)
pub struct SessionsState {
    pub sessions: Vec<Session>,
    pub error: Option<String>,
}
impl ConsoleDesktopApp {
    pub fn load_sessions(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let list = client.sessions().await?;
            this.update(cx, |this, cx| {
                this.sessions.sessions = list;
                cx.notify();
            })
        })
        .detach();
    }
}

// After (zgx)
pub struct SessionsState {
    pub sessions: Signal<Vec<Session>>,
    pub error: Signal<Option<String>>,
}
impl SessionsState {
    pub fn load(self: &Rc<Self>, cx: &mut Context) {
        let state = self.clone();
        cx.tasks.spawn_scoped(async move {
            match client.sessions().await {
                Ok(list) => state.sessions.set(list),
                Err(e) => state.error.set(Some(e.to_string())),
            }
        });
    }
}
```

Rules:

- **One sweep per wave.** Each wave converts only the state files its views need; unconverted state stays on GPUI until then.
- **`tokio` stays.** `main` builds a multi-thread runtime and enters it, as today. zgx's executor is UI-thread only; blocking work still goes to tokio, so the `spawn_blocking` sites in `auth.rs`, `file_tree.rs`, `mcp.rs` and `http_transport.rs` are unchanged.
- **No signal per field.** Group by what changes together; one `Signal<Vec<Session>>` beats twelve atomic signals with twelve subscriptions.
- **The event bus stays.** `state/event_bus.rs` (545 lines) is plain tokio broadcast; unchanged.

---

## 7. Per-file mapping

Effort: **S** mechanical (under a day), **M** rethink needed (1–3 days), **L** substantial rewrite (1–2 weeks), **XL** new subsystem (over 2 weeks).

### 7.1 Untouched

| Path | Lines | Why |
| --- | --- | --- |
| `crates/console-proto` | 2,277 | zero gpui; protobuf + fixtures |
| `crates/console-shared` | 3,477 | zero gpui; formatting, paths, icons, diffs, markdown helpers |
| `crates/console-iroh` | 177 | zero gpui; tunnel |
| `crates/console-core` | 12,023 | two gpui mentions, both comments |

17,954 lines that do not move. `console-core`'s protobuf fixture tests keep gating the three-language agreement described in `AGENTS.md`.

### 7.2 Deleted (replaced by zgx)

| File | Lines | Replaced by |
| --- | --- | --- |
| `console-ui/src/browser/host.rs` | 858 | `zgx::web_view::{WebView, WebViewOptions, SchemeHandler, UserScript, WebProfile}` |
| `console-ui/src/browser/native_utils.rs` | 91 | `zgx_desktop` native view geometry |
| `console-ui/src/browser/browser_state.rs` | 328 | `WebView::state()` reactive accessors |
| `console-ui/src/terminal/terminal_view/paint.rs` | 496 | `zgx_terminal` paint |
| `console-ui/src/terminal/terminal_view/input.rs` | 192 | `zgx_terminal` key encoding |
| `console-ui/src/terminal/terminal_view/selection.rs` | 196 | `zgx_terminal` selection |
| `console-ui/src/terminal/theme.rs` | 103 | `zgx_terminal::palette` |
| `src/app_menu.rs` | 261 | `zgx_desktop` native menus |
| `src/menubar.rs` | 204 | `zgx_desktop` native menus |
| `src/state/macos_notifications.rs` | 201 | `zgx_desktop::notify` |
| **Total** | **2,930** | |

Plus portions: `primitives/scrollbar.rs` (368 → native scrollbars where we do not need ours), `primitives/tooltip.rs` (64 → `compose_tooltip`), `layout/window_chrome.rs` (353 → `zgx_desktop` window chrome and `Titlebar`).

### 7.3 `console-ui/src` — shell and layout

| File | Lines | Target | Effort | Notes |
| --- | --- | --- | --- | --- |
| `layout/sidebar/mod.rs` | 1,222 | `column()` + `virtual_list` + `compose_split` | M | section groups, collapse state, drag reorder |
| `layout/sidebar/session_item.rs` | 602 | `div()` + our hover/active | M | 2 canvases → `canvas` |
| `layout/sidebar/session_card.rs` | 406 | `div()` | M | |
| `layout/sidebar/group_header.rs` | 249 | `div()` | S | |
| `layout/sidebar/item_row.rs` | 110 | `div()` | S | |
| `layout/sidebar_loading.rs` | 152 | `div()` | S | |
| `layout/window_chrome.rs` | 353 | zgx window chrome, `Titlebar::Inset` | S | traffic lights native |
| `layout/title_bar.rs` | 177 | `div()` + window-drag region | S | |
| `layout/ports_popover.rs` | 213 | `popover` + `Placement` | S | |
| `workspace/tab_bar.rs` | 585 | `div()` + `compose_split` + drag payloads | M | canvas → `canvas` |
| `workspace/pane.rs` | 597 | `compose_split`, `keyed` | M | pane trees |
| `workspace/ops.rs` | 636 | plain Rust | S | logic only, no gpui |
| `workspace/drag.rs` | 111 | typed drag/drop payloads | S | |
| `workspace/empty_state.rs` | 101 | `column()` | S | |

### 7.4 `console-ui/src` — chat and transcript

| File | Lines | Target | Effort | Notes |
| --- | --- | --- | --- | --- |
| `chat/message_bubble.rs` | 988 | `div()` + `rich_text` + markdown | L | |
| `chat/toolcalls.rs` | 1,233 | `column()` + `virtual_list` | L | activity rail, connectors |
| `chat/transcript_view/mod.rs` | 478 | measured `virtual_list` | L | |
| `chat/transcript_view/streaming.rs` | 285 | `text_signal` + animation | M | veil |
| `chat/transcript_view/scroll.rs` | 263 | scroll primitives, scroll-into-view | M | |
| `chat/transcript_view/messages.rs` | 206 | `column()` | S | |
| `chat/transcript_view/disclosure.rs` | 165 | `div()` + `hidden()` | S | |
| `chat/transcript_view/callbacks.rs` | 138 | plain closures | S | |
| `chat/transcript_view/changes.rs` | 138 | `column()` | S | |
| `chat/transcript_view/prompts.rs` | 62 | `column()` | S | |
| `chat/transcript_view/rows.rs` | 95 | `row()` | S | |
| `chat/transcript_view/selection.rs` | 56 | `.selectable(true)` | S | |
| `chat/transcript_view/tool_activity.rs` | 52 | `row()` | S | |
| `chat/transcript_view/wake.rs` | 22 | plain Rust | S | |
| `chat/row.rs` | 437 | `row()` | M | |
| `chat/image.rs` | 575 | `image`, `object_fit` | M | |
| `chat/interaction_card.rs` | 367 | `div()` | M | |
| `chat/diff_popover.rs` | 307 | `popover` + our new diff | M | canvas → `canvas` |
| `chat/change_chips.rs` | 263 | `row()` | S | |
| `chat/scroll_controls.rs` | 249 | scroll primitives | M | drops `uniform_list` |
| `chat/thinking_block.rs` | 204 | `div()` + `text_signal` | M | |
| `chat/cite_overlay.rs` | 132 | `popover` | S | |
| `chat/turn_changes.rs` | 106 | plain Rust | S | |
| `chat/working_indicator.rs` | 78 | `pulse` / animation | S | |
| `chat/markdown_helpers.rs` | 64 | plain Rust | S | |
| `chat/visual/mod.rs` | 95 | `div()` | S | |
| `chat/html/mod.rs` | 636 | `web_view` (sandboxed) | M | HTML preview |

### 7.5 `console-ui/src` — markdown

| File | Lines | Target | Effort | Notes |
| --- | --- | --- | --- | --- |
| `markdown/render.rs` | 2,483 | `rich_text` + `canvas` + `scene_select` | **XL** | The single hardest file. We paint selection and highlight washes from post-shaping text geometry so colouring never reflows. zgx gives `text_layout::TextLayout`, `scene_select::TextHighlight` and `.selectable(true)` — equivalent capability, different shape. New paint strategy, same visual output. Budget 2–3 weeks. |
| `markdown/parser.rs` | 1,013 | unchanged | S | pure logic |
| `markdown/selection.rs` | 438 | `scene_select`, `TextHighlight::pieces` | L | rewritten against the new geometry API |
| `markdown/veil.rs` | 228 | animation + `text_signal` | M | streaming fade |
| `markdown/math.rs` | 139 | `svg` (ratex) | S | |
| `markdown/highlight.rs` | 46 | unchanged + `Highlighter` adapter | S | keeps `lumis` |

### 7.6 `console-ui/src` — common (composer, palettes)

| File | Lines | Target | Effort | Notes |
| --- | --- | --- | --- | --- |
| `common/input/mod.rs` | 2,139 | `EditorHandle` + `compose::input` | **XL** | Custom `Element` + `ElementInputHandler`. Inline chips → atoms; mentions → atoms; queued attachments → our overlay. |
| `common/input/element.rs` | 662 | `EditorHandle` paint path | L | deleted or heavily reduced |
| `common/input/native_menu.rs` | 386 | zgx context menus | S | |
| `common/input/history.rs` | 320 | unchanged + `undo`/`redo` | S | |
| `common/input/ime.rs` | 175 | `set_composition` / `commit_composition` | S | |
| `common/input/text_runs.rs` | 143 | `SpanHighlighter` | S | |
| `common/input/boundaries.rs` | 143 | `set_caret_edges` | S | |
| `common/input/actions.rs` | 143 | `Keymap` + `Action` | S | |
| `common/composer_view.rs` | 956 | `column()` + `EditorHandle` | L | |
| `common/floating_composer/view.rs` | 875 | `popover` + `Placement` | L | |
| `common/floating_composer/mod.rs` | 651 | plain Rust + signals | M | |
| `common/model_picker.rs` | 1,004 | `popover` + `menu` | L | |
| `common/palette.rs` | 1,260 | `virtual_list` + our chain UI | L | two `impl Render` |
| `common/composer_pills.rs` | 590 | `row()` + `canvas` | M | |
| `common/file_mention_chip.rs` | 539 | atoms | M | custom `Element` → `insert_atom` |
| `common/autocomplete.rs` | 540 | `popover` + `virtual_list` | M | canvas → `canvas` |
| `common/image_viewer.rs` | 452 | `image` + zoom/pan | M | |
| `common/file_browser.rs` | 421 | `virtual_list` | M | |
| `common/pill_popovers.rs` | 392 | `popover` | M | |
| `common/workspace_footer.rs` | 321 | `row()` | S | |
| `common/queued_prompt_card.rs` | 302 | `div()` | S | |
| `common/usage_panel.rs` | 286 | `column()` | S | |
| `common/project_browse_palette.rs` | 285 | `virtual_list` | M | |
| `common/quick_open_palette.rs` | 237 | `virtual_list` | M | |
| `common/global_search_panel.rs` | 826 | `virtual_list` | L | drops `uniform_list` |
| `common/image_hover.rs` | 160 | `popover` | S | |
| `common/picker_menus.rs` | 150 | `menu` | S | |
| `common/usage_meter.rs` | 139 | `canvas` | S | |
| `common/mic_button.rs` | 133 | `div()` + animation | S | |
| `common/error_banner.rs` | 124 | `div()` | S | |
| `common/copy_button.rs` | 121 | `div()` | S | |
| `common/github_menu.rs` | 125 | `menu` | S | |
| `common/server_selector.rs` | 71 | `menu` | S | |
| `common/chat_loading_skeleton.rs` | 83 | `div()` + animation | S | |
| `common/notice_banner.rs` | 23 | `div()` | S | |
| `common/stripe.rs` | 19 | `div()` | S | |
| `common/attachment.rs` | 39 | plain Rust | S | |
| `common/mod.rs` | 78 | re-exports | S | |

### 7.7 `console-ui/src` — primitives and theme

| File | Lines | Target | Effort | Notes |
| --- | --- | --- | --- | --- |
| `primitives/menu.rs` | 1,275 | zgx menus + our `Styles` patches | **L** | custom `Element` (`FloatingSurface`); keeps our look |
| `primitives/icons.rs` | 829 | `svg`, `SvgData` | M | 800+ icon constants; mechanical |
| `primitives/scrollbar.rs` | 368 | native scrollbars, else `canvas` | M | three canvases |
| `primitives/mod.rs` | 312 | re-exports + shared | S | |
| `primitives/motion.rs` | 229 | `animation`, `component` | M | |
| `primitives/ring.rs` | 137 | `canvas` | S | |
| `primitives/file_icons.rs` | 141 | `svg` | S | |
| `primitives/text_field.rs` | 109 | `compose::text_input` | S | |
| `primitives/transparency.rs` | 83 | `backdrop_blur`, `Glass` | S | |
| `primitives/tooltip.rs` | 64 | `compose_tooltip` | S | |
| `primitives/animations.rs` | 61 | `animation` | S | |
| `primitives/context_menu/*` | 236 | `context_menu` | S | |
| `theme/mod.rs` | 257 | `zgx::theme::{Theme, ThemeKind, tok}`, `Themed<T>` | M | our token names, registered as a theme extending `DARK`/`LIGHT` |
| `theme/constants.rs` | 4 | unchanged | S | |

### 7.8 `console-ui/src` — viewers and terminal

| File | Lines | Target | Effort | Notes |
| --- | --- | --- | --- | --- |
| `viewer/code_viewer.rs` | 870 | `EditorHandle` + `Highlighter` | M | stops being a hand-rolled canvas grid |
| `viewer/review_tab.rs` | 974 | new diff + `virtual_list` | L | hunk/fold/comment model |
| `viewer/diff_viewer.rs` | 290 | our new diff | L | was `editor_ui::DiffView` |
| `viewer/file_viewer.rs` | 213 | `EditorHandle` | M | was `editor_ui::EditorView` |
| `viewer/file_comment.rs` | 343 | `canvas` overlay + `popover` | M | |
| `viewer/media_view.rs` | 424 | `image` + `canvas` | M | |
| `viewer/image_preview.rs` | 288 | `image` | S | |
| `viewer/logs_viewer.rs` | 130 | `virtual_list` | S | canvas → `canvas` |
| `viewer/markdown_viewer.rs` | 151 | our markdown | S | |
| `viewer/blocked_panel.rs` | 108 | `div()` | S | |
| `viewer/svg.rs` | 46 | `svg` | S | |
| `viewer/mod.rs` | 38 | re-exports | S | drops `pub use editor_ui::…` |
| `terminal/terminal_view/mod.rs` | 1,264 | `zgx_terminal` terminal view | M | wire our theme and `ConsoleClient` transport |
| `terminal/extra_keys.rs` | 39 | `row()` | S | |
| `terminal/actions.rs` | 20 | `Keymap` | S | |

### 7.9 `console-ui/src` — settings, browser, devices, run

| File | Lines | Target | Effort |
| --- | --- | --- | --- |
| `settings/keybindings_page.rs` | 1,062 | `virtual_list` + our recorder | M |
| `settings/providers_page.rs` | 707 | `column()` | M |
| `settings/stt_section.rs` | 525 | `column()` | S |
| `settings/mcp_modal.rs` | 513 | `modal` | M |
| `settings/mcp_page.rs` | 475 | `column()` | M |
| `settings/server_modal.rs` | 442 | `modal` | S |
| `settings/usage_page.rs` | 395 | `column()` | S |
| `settings/integrations_page.rs` | 297 | `column()` | S |
| `settings/github_section.rs` | 296 | `column()` | S |
| `settings/browser_page.rs` | 290 | `column()` | S |
| `settings/servers_page.rs` | 281 | `column()` | S |
| `settings/api_key_section.rs` | 277 | `column()` | S |
| `settings/settings_shell.rs` | 260 | `row()` + `compose_split` | M |
| `settings/deleted_chats_page.rs` | 173 | `column()` | S |
| `settings/projects_page.rs` | 165 | `column()` | S |
| `settings/mod.rs` | 134 | re-exports | S |
| `settings/updates_page.rs` | 130 | `column()` | S |
| `settings/models_page.rs` | 100 | `column()` | S |
| `settings/modal.rs` | 91 | `modal` | S |
| `browser/view.rs` | 1,790 | `web_view` + our toolbar | L |
| `browser/address.rs` | 342 | `text_input` + `popover` | S |
| `browser/actions.rs` | 72 | `Keymap` | S |
| `browser/inspector.rs` | 59 | `column()` | S |
| `browser/mod.rs` | 28 | re-exports | S |
| `browser/agent_script.rs` | 15 | `UserScript` | S |
| `devices/view.rs` | 1,166 | `canvas` + `image` | L |
| `devices/player.rs` | 93 | `image` frames | S |
| `computer/view.rs` | 381 | `image` + `canvas` | M |
| `inspector/file_tree.rs` | 414 | `virtual_list` | M |
| `run/run_panel.rs` | 478 | `column()` + `virtual_list` | M |
| `run/script_log_tab.rs` | 55 | `virtual_list` | S |
| `onboarding/panel.rs` | 325 | `column()` | S |
| `utils/*` | 306 | unchanged | S |
| module roots (`lib.rs`, `*/mod.rs`) | ~100 | re-exports | S |

`console-ui` total: 56,763 lines → roughly 52,000 rewritten, 700 deleted outright.

### 7.10 `apps/desktop/src`

| File | Lines | Target | Effort | Notes |
| --- | --- | --- | --- | --- |
| `state/sessions.rs` | 1,975 | signals + tokio | L | central; with Wave 2 |
| `state/run.rs` | 1,617 | signals + tokio | L | with Wave 3 |
| `state/floating_composer.rs` | 1,412 | signals | L | with Wave 3 |
| `state/workspace_panes.rs` | 1,289 | signals + persistence | L | with Wave 1 |
| `state/file_comments.rs` | 1,189 | plain Rust + signal | M | logic unchanged |
| `state/app.rs` | 947 | plain struct + `provide` | L | replaces the root `Entity` |
| `state/types.rs` | 815 | unchanged types | S | |
| `state/projects.rs` | 763 | signals | M | |
| `state/global_actions.rs` | 712 | `Action` + `Keymap` | L | 124 bindings |
| `state/layout.rs` | 691 | signals + `SplitOptions` | M | |
| `state/project_scripts.rs` | 693 | signals | M | |
| `state/environments.rs` | 693 | signals | M | |
| `state/auth.rs` | 574 | signals + tokio | M | |
| `state/event_bus.rs` | 545 | unchanged broadcast | S | |
| `state/bootstrap.rs` | 470 | async init | M | |
| `state/settings.rs` | 446 | signals | M | |
| `state/execution.rs` | 445 | signals | M | |
| `state/autocomplete.rs` | 442 | signals | M | |
| `state/attachments.rs` | 404 | signals | S | |
| `state/editor_views.rs` | 390 | `EditorHandle` + `Highlighter` | M | forfeits vim |
| `state/stt.rs` | 374 | `cpal` unchanged | S | |
| `state/draft_sync.rs` | 372 | `zgx::timer` | S | |
| `state/server_lists.rs` | 356 | signals | S | |
| `state/workspace_tabs/changes_review/files.rs` | 410 | signals | S | |
| `state/workspace_tabs/changes_review/history.rs` | 319 | signals | S | |
| `state/workspace_tabs/chat.rs` | 966 | signals | L | |
| `state/workspace_tabs/file_and_diff.rs` | 847 | signals + our diff | L | |
| `state/workspace_tabs/file_tree.rs` | 312 | signals | S | |
| `state/workspace_tabs/browser.rs` | 306 | `WebView` | M | |
| `state/workspace_tabs/terminal.rs` | 222 | `zgx_terminal` | M | |
| `state/workspace_tabs/new_tab_menu.rs` | 140 | `menu` | S | |
| `state/transcript_scroll.rs` | 239 | scroll primitives | M | |
| `state/transcript_wiring.rs` | 290 | signals | M | |
| `state/file_saves.rs` | 270 | signals | S | |
| `state/drafts.rs` | 268 | signals | S | |
| `state/notifications.rs` | 260 | `zgx_desktop::notify` | S | |
| `state/repo_tasks.rs` | 247 | signals | S | |
| `state/browser_annotations.rs` | 245 | signals | S | |
| `state/pagination.rs` | 243 | signals | S | |
| `state/onboarding.rs` | 215 | signals | S | |
| `state/background_shells.rs` | 213 | tokio | S | |
| `state/automations.rs` | 219 | signals | S | |
| `state/errors.rs` | 206 | signals | S | |
| `state/chrome_import.rs` | 204 | plain Rust | S | |
| `state/provider_credentials.rs` | 169 | signals | S | |
| `state/workspace_context.rs` | 156 | signals | S | |
| `state/workspace_snapshot.rs` | 150 | signals | S | |
| `state/providers.rs` | 150 | signals | S | |
| `state/workspace_tabs/changes_review/mod.rs` | 146 | signals | S | |
| `state/port_forward.rs` | 125 | signals | S | |
| `state/usage.rs` | 122 | signals | S | |
| `state/workspace_tabs/{computer,device}.rs` | 139 | signals | S | |
| `state/github.rs` | 139 | signals | S | |
| `state/integrations.rs` | 94 | signals | S | |
| `state/updates.rs` | 86 | signals | S | |
| `state/deleted_sessions.rs` | 68 | signals | S | |
| `state/mod.rs` | 64 | re-exports | S | |
| remaining `state/workspace_tabs/*` | ~640 | signals | S | |
| `state/server_auth.rs`, `session_titles.rs` | 278 | signals | S | |
| `view/mod.rs` | 908 | `impl Render` → `fn shell() -> View` | L | root view |
| `view/workspace_content.rs` | 2,248 | `column()` + `keyed` + panes | **XL** | second-largest file |
| `view/settings_takeover.rs` | 84 | `div()` | S | |
| `settings_window.rs` | 1,628 | second application window | L | |
| `settings/mcp.rs` | 784 | `column()` + signals | M | |
| `new_project_dialog.rs` | 706 | `modal` | M | |
| `keybindings.rs` | 589 | `Keymap` + `KeyContext` | L | 124 bindings, context predicates |
| `persistence/*` | 512 | unchanged (serde + fs) | S | |
| `window.rs` | 245 | window open + `WindowOptions` | M | |
| `recording.rs` | 188 | `cpal` unchanged | S | |
| `single_instance.rs` | 259 | zgx single-instance or unchanged | S | |
| `assets.rs` | 87 | `FontData` + eager `SvgData` | S | drops `rust-embed` asset source |
| `picker.rs` | 96 | zgx file dialogs | S | |
| `log_filter.rs` | 73 | unchanged | S | |
| `build.rs` | 65 | unchanged | S | |
| `main.rs` | 166 | `Application::new().run(..)` | M | keybinding init order matters |
| `lib.rs` | 7 | unchanged | S | |

`apps/desktop/src` total: 35,627 lines → roughly 34,000 rewritten, 660 deleted.

---

## 8. Waves

Each wave ends with the app building, launching and passing its own manual check.

### Wave 0 — Skeleton (1 week)

New workspace; `console-core`/`proto`/`shared`/`iroh` untouched. `Application::new()` opens a window with our titlebar, our theme tokens registered, panic logging, single instance, and persisted window bounds restored. One empty `column()` renders.

**Exit:** window opens, theme colours match, bounds persist across restart, `make desktop-check` passes.

### Wave 1 — Shell (3 weeks)

`layout/`, `workspace/`, tab bar, title bar, window chrome, `compose_split` for the sidebar divider, and the state they need (`app.rs`, `layout.rs`, `workspace_panes.rs`, `projects.rs`, `workspace_tabs/file_tree.rs`).

**Exit:** sidebar, resizable divider, tab bar, pane trees, project switching and tab drag all behave as today.

### Wave 2 — Transcript (5 weeks)

`chat/`, `markdown/`, transcript state. Contains the two hardest files (`markdown/render.rs`, `chat/message_bubble.rs`).

**Exit:** a real session streams, scrolls, folds tool groups, selects and copies, with the same visual result.

### Wave 3 — Composer (4 weeks)

`common/input/`, `composer_view`, `floating_composer`, `model_picker`, `autocomplete`, `palette`, `composer_pills`, plus `run.rs`, `floating_composer.rs`, `autocomplete.rs`, `attachments.rs`.

**Exit:** full input parity minus vim; mentions, queued prompts, attachments, model picker and palette.

### Wave 4 — Settings (3 weeks)

`settings_window.rs`, `settings/`, `keybindings_page`, `global_actions.rs`, `keybindings.rs`, palettes, MCP, providers.

**Exit:** second window, all bindings firing in the right contexts.

### Wave 5 — Viewers, terminal, browser (4 weeks)

New diff subsystem, `file_viewer`/`code_viewer` on `EditorHandle`, `review_tab`, `zgx_terminal`, `web_view`, `devices`, `computer`, `run_panel`.

**Exit:** file editing (no vim), diff review with comments, terminal, embedded browser, devices.

### Wave 6 — Cutover (2 weeks)

Packaging (`build.sh`, `package.sh`, `build-linux.sh`, `installer.nsi`, bundle id, URL scheme), CI workflow for the new app, delete the GPUI tree on a branch, run the full verification suite.

**Total: 22 weeks** for one engineer at the wave boundaries, or about 14 weeks with two engineers working alternate waves (1+3 in parallel, then 2+4, then 5+6). Add 25% for zgx pre-1.0 churn.

---

## 9. Verification

Per `AGENTS.md` there are no behaviour tests; everything is verified by building, except the cross-language protobuf fixture tests. So:

| Gate | Command | When |
| --- | --- | --- |
| Go vet | `make check` | Wave 6 (server untouched, confirm) |
| Server build | `make build-server` | Wave 6 |
| Proto agreement (Go) | `cd apps/server-go && go test ./tests/api/ -run Proto -v` | Unchanged; must still pass |
| Proto agreement (Rust) | `cd apps/desktop && cargo test -p console-proto` | Every wave — the crate does not move |
| Proto agreement (Kotlin) | `cd apps/android && ./gradlew :app:testDebugUnitTest --tests "*FixtureTest"` | Wave 6 |
| Desktop typecheck | `make desktop-check` (`cargo check --locked`) | Every wave |
| Android build | `cd apps/android && ./gradlew :app:assembleDebug` | Wave 6 |

**We add no tests** for the ported UI (repo rule). Correctness is established by building and by side-by-side manual check per wave against the current app.

New CI workflow: mirror `.github/workflows/console-desktop.yml` but building the zgx workspace, keeping the same `toolchain` pin (`1.100.0` satisfies zgx's `1.95` minimum).

---

## 10. Risks

**R1 — `markdown/render.rs` (2,483 lines).** Our selection and highlight painting reads `TextLayout` geometry back after shaping so colouring never reflows. zgx exposes the equivalent (`text_layout::TextLayout`, `scene_select::TextHighlight` with `pieces()` and `glyph_color()`) but through a different API. *Mitigation:* spike this file first, inside Wave 2, before committing the rest of the wave. If geometry readback is insufficient, fall back to `rich_text_signal` with per-block spans plus manual wash rects from `text_layout` hit-testing. Budget 2–3 weeks; it is the largest single line-item uncertainty.

**R2 — `on_mouse_down` (118 sites) and pointer-capture semantics.** GPUI's `(event, window, cx)` listener signature has no direct zgx twin; zgx uses typed listeners, `on_event` with `EventPhase` and explicit pointer capture. *Mitigation:* build one shared adapter module (`console-ui/src/primitives/interact.rs`) exposing our own `on_press`/`on_drag`/`on_hover` helpers over zgx primitives, and route all 118 sites through it. One place to get capture and drag-off-cancel right.

**R3 — Flex defaults.** zgx follows CSS (`min-width: auto`, shrink 1); GPUI differs. 284 `flex_1`/`flex_none` sites plus 161 explicit shrink overrides. *Mitigation:* `.flex_1()` → `.grow()`, `.flex_none()` → `.shrink_0()`, and audit every container with a `min_w`. Expect a handful of 1–2px shifts; fix by inspection, not by pixel gate.

**R4 — vim mode is gone.** *Mitigation:* deliberate v1 scope cut. If it returns, implement as a mode layer over `EditorHandle`: normal-mode key handler calling `set_selection`/`insert_text`/`scroll_to_line`, with a visible mode chip. 600–900 lines. Not in this plan.

**R5 — zgx is pre-1.0 and single-maintainer.** API churn is stated policy. *Mitigation:* pin an exact version in `Cargo.lock` and never float. Fork on the first breaking need — the repository is built to be forked (in-tree vendored patches with `ZGX_PATCH.md`). Budget one upgrade day per six weeks.

**R6 — released crates miss in-repo patches** (winit popups, wgpu-hal Metal command buffers, AccessKit headings and grids, macOS Services text, Wayland text drop, glass on KWin, covered-window drawing). *Mitigation:* start vanilla; when one bites, add the documented `[patch.crates-io]` entries pointing at zgx's git. Track which we add — they become our fork's first commits.

**R7 — the custom input element (2,139 + 662 lines).** Our composer is a hand-written `Element` with its own IME, selection and inline chips. zgx's atoms cover chips and mentions, but the composer is the app's most-used surface. *Mitigation:* port early within Wave 3 and dogfood it internally for a week before moving on. Treat as XL, not L.

**R8 — packaging and macOS specifics.** `.app` bundle, bundle identifier, dev bundle (`com.console.desktop.dev`), URL scheme registration, NSIS installer. zgx supports bundles and URL registration, but it is application packaging work. *Mitigation:* Wave 6 is dedicated to it, with Linux and Windows validation given real time — zgx's own docs call Linux portals and IME the more fragile path.

---

## 11. What we gain

Since this is a five-month expenditure, for the record:

- **No fork maintenance.** `gpui-fast` (with our macOS activation fix), the `gpui-editor` pin at `27cba26` and three `[patch]` blocks all disappear. zgx's own patches live in-tree with documentation.
- **Accessibility** (we have zero AccessKit references today), **find-in-page** (zero today), **i18n** (zero today), and reduced-motion/appearance/accent as reactive system signals (zero today).
- **Damage-tracked rendering** as the architecture: separate layout/paint/composition dirty flags, merged damage rects, old-and-new geometry invalidation. Not a "fast path".
- **A real editor** with incremental per-line highlighting, folds/gaps, gutter marks, span highlights and atoms — replacing a hand-rolled virtualised canvas grid.
- **`zgx-terminal`** replacing our `termy_core` grid, with search and sixel.
- **Typed drag-and-drop** with payloads, previews and cancellation (we have file-drop only).
- **`zgx inspect`** — a live devtools protocol over the whole tree: tree, node, find, route, state, errors, lint, frames, snapshot, search. For an agent harness, an introspectable UI is a product feature, not just a debugging aid.
- **A clean state layer**: plain structs and signals instead of 767 `Context<>` and 575 `cx.notify()`. That is the right shape for any future client.
- **Luau scripting and native modules** become available if we ever want user-extensible panels, without adopting them now.

---

## 12. Non-goals

- No Zeron example code reused, copied or vendored.
- No pixel-diff gate.
- No vim mode in v1.
- No framework widgets that change our look (ground rule 3).
- No Luau scripting layer, no `zgx-dom`/WASM, no `zgx-video`, no `zgx-3d`, no `zgx-audio` in this port.
- No changes to `console-core`, `console-proto`, `console-shared`, `console-iroh`, the Go server, or the Android app.
- No new tests for UI code (repo rule); proto fixtures unchanged and must keep passing.

---

## 13. First actions

1. Read `editor_lines.rs` and the editor section of `widgets.rs` end to end, then write the smallest possible `EditorHandle` file-viewer proof (open a file, highlight it, scroll a 100k-line file). Two days. De-risks R1 and the editor decision at once.
2. Spike `markdown/render.rs` against `rich_text` + `scene_select` on a fake 200-block transcript with a selection drag. Three days. De-risks the largest unknown.
3. Only then create the Wave 0 workspace.
