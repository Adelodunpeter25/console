//! The workspace, ported from GPUI `console-ui/src/workspace/`: the pane-tree
//! layout (tabs, splits) that hosts the app's views, its tab strip, the
//! drag-between-panes model, and the pure tree operations. Model types live in
//! `console_core::types::workspace`; this module owns the tree operations and
//! the rendering.
//!
//! Grammar notes versus the GPUI original: zgx components are retained views
//! built as `View` trees, so renderers are free functions returning `View`,
//! callbacks drop the `&mut Window, &mut App` tail, and panes/splits carry no
//! element ids. Known gaps are listed at the bottom of this module.
//!
//! This file is only the facade: the implementation is split across
//! `workspace/` (`drag`, `empty_state`, `ops`, `pane`, `tab_bar`), mirroring
//! GPUI `console-ui/src/workspace/`.

#[path = "workspace/drag.rs"]
pub mod drag;
#[path = "workspace/empty_state.rs"]
pub mod empty_state;
#[path = "workspace/ops.rs"]
pub mod ops;
#[path = "workspace/pane.rs"]
pub mod pane;
#[path = "workspace/tab_bar.rs"]
pub mod tab_bar;

#[allow(unused_imports)] // Re-exported for callers not yet wired up.
pub use drag::{
    WorkspaceDrag, WorkspaceDropAction, WorkspaceTabMenuAction, cancel_workspace_drags,
};
#[allow(unused_imports)] // Re-exported for callers not yet wired up.
pub use empty_state::empty_chat_state;
#[allow(unused_imports)] // Re-exported for callers not yet wired up.
pub use ops::{
    DeskMap, active_leaf, browser_ids, changes_review_visible, chat_pane_id, close_matching_tabs,
    close_pane, close_tab, find_split_sizes, find_tab, is_workspace_empty,
    move_tab_to_horizontal_split, move_tab_to_pane, move_tab_to_split, open_file_paths, open_tab,
    open_tab_in_background, rename_tabs, replace_or_open_tab, resize_split,
    retain_non_settings_tabs, retain_project_tabs, select_tab, set_tab_project, split_pane,
    switch_desk, sync_chat_provider, take_tab, zoomed_leaf,
};
#[allow(unused_imports)] // Re-exported for callers not yet wired up.
pub use pane::{ContentRenderer, WorkspacePane};
#[allow(unused_imports)] // Re-exported for callers not yet wired up.
pub use tab_bar::{
    MenuAction, NewTabMenuProvider, TabMenuHandler, WorkspaceTabBar, tab_menu_actions,
};

// ---------------------------------------------------------------------------
// API gaps in this port (GPUI features with no zgx equivalent yet)
//
// * `TabStripFollow`: the strip cannot auto-scroll the active tab into view;
//   zgx's `scroll_x` exposes only a writable offset, with no way to measure a
//   tab's bounds. The strip scrolls by wheel/trackpad only.
// * The new pane's grow-in spring animation (`with_new_pane`).
// * Tab menu icons and separator rows: `menu_item` carries a label only.
// * Browser favicons: tabs fall back to the globe icon; the GPUI side fetches
//   and caches favicons behind `crate::browser`.
// * Per-file type icons: `console-shared`'s icon table is not a dependency of
//   this crate, so the extension doubles as the icon key.
// * Hover-only close buttons: zgx has no group-hover, so tab close buttons
//   are always visible, tinted faintly instead of hidden until hover.
// * Accent-tinted translucency: drop-zone highlights use theme overlays
//   rather than `accent.opacity(0.12)`, which `token()` cannot express.
// ---------------------------------------------------------------------------
