//! The workspace, ported from GPUI `console-ui/src/workspace/`: the pane-tree
//! layout (tabs, splits) that hosts the app's views, its tab strip, the
//! drag-between-panes model, and the pure tree operations. Model types live in
//! `console_core::types::workspace`; this module owns the tree operations and
//! the rendering.
//!
//! Grammar notes versus the GPUI original: zgx components are retained views
//! built as `View` trees, so renderers are free functions returning `View`,
//! callbacks drop the `&mut Window, &mut App` tail, and panes/splits carry no
//! element ids. Known gaps are listed at the bottom of the module.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use console_core::{LeafPaneNode, SplitDirection, WorkspaceNode, WorkspaceTabConfig, split_node};
use zgx::{
    compose::{Context, View, prelude::*},
    cursor::Cursor,
    input::{DragPhase, EventPhase, InputEvent, PointerButton},
    reactive::Signal,
    scene::{BoxShadow, Color, Insets, Transform},
    theme::token,
};

use crate::icons::{FileTypeIcon, IconName, app_icon, provider_app_icon};

// ---------------------------------------------------------------------------
// Drag model (GPUI `workspace/drag.rs`)
// ---------------------------------------------------------------------------

static DRAG_CANCEL_EPOCH: AtomicU64 = AtomicU64::new(0);

/// Invalidate every workspace drag currently in flight. The drop handler also
/// checks the epoch; this prevents a drop queued just after Escape from
/// mutating the workspace.
#[allow(dead_code)]
pub fn cancel_workspace_drags() {
    DRAG_CANCEL_EPOCH.fetch_add(1, Ordering::Relaxed);
}

/// Where a dragged tab is dropped relative to an existing pane.
///
/// `SplitTop`/`SplitBottom` are terminal-only (stacked rows cramp chat and
/// file content); the drop handler no-ops for any other tab type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceDropAction {
    SplitLeft,
    SplitTop,
    AddTab,
    SplitRight,
    SplitBottom,
}

impl WorkspaceDropAction {
    /// The overlay's label, as the GPUI drop zones render it.
    fn label(self) -> &'static str {
        match self {
            Self::SplitLeft => "Split left",
            Self::SplitTop => "Split top (terminals)",
            Self::AddTab => "Add tab",
            Self::SplitRight => "Split right",
            Self::SplitBottom => "Split bottom (terminals)",
        }
    }
}

/// What the tab right-click menu can do with a tab. These mirror the drop
/// zones, so each is an alternative to a precise drag.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceTabMenuAction {
    /// Make the pane fill the workspace, or bring the other panes back.
    ToggleZoom,
    SplitRight,
    SplitLeft,
    /// Move the tab into the pane that holds the chat, as another tab there.
    MoveToCenter,
    /// Stack the terminal above its pane. Terminals only.
    SplitUp,
    /// Stack the terminal below its pane. Terminals only.
    SplitDown,
}

impl WorkspaceTabMenuAction {
    /// The drop action a menu choice performs, or `None` for choices that are
    /// not a move. `MoveToCenter` adds the tab to the chat's pane, so the
    /// caller resolves which pane that is.
    pub fn drop_action(self) -> Option<WorkspaceDropAction> {
        Some(match self {
            Self::ToggleZoom => return None,
            Self::SplitRight => WorkspaceDropAction::SplitRight,
            Self::SplitLeft => WorkspaceDropAction::SplitLeft,
            Self::MoveToCenter => WorkspaceDropAction::AddTab,
            Self::SplitUp => WorkspaceDropAction::SplitTop,
            Self::SplitDown => WorkspaceDropAction::SplitBottom,
        })
    }

    /// The menu entry's label, as the GPUI tab menu renders it.
    fn label(self, zoomed: bool) -> &'static str {
        match self {
            Self::ToggleZoom if zoomed => "Exit Zoom",
            Self::ToggleZoom => "Zoom",
            Self::SplitRight => "Split Right",
            Self::SplitLeft => "Split Left",
            Self::MoveToCenter => "Move to Center",
            Self::SplitUp => "Split Up",
            Self::SplitDown => "Split Down",
        }
    }
}

/// A tab being dragged toward another workspace pane.
#[derive(Clone, Debug)]
pub struct WorkspaceDrag {
    pub tab: WorkspaceTabConfig,
    /// `None` means the tab originated in the sidebar rather than another pane.
    pub source_pane_id: Option<String>,
    cancel_epoch: u64,
}

impl WorkspaceDrag {
    pub fn new(tab: WorkspaceTabConfig, source_pane_id: Option<String>) -> Self {
        Self {
            tab,
            source_pane_id,
            cancel_epoch: DRAG_CANCEL_EPOCH.load(Ordering::Relaxed),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_epoch != DRAG_CANCEL_EPOCH.load(Ordering::Relaxed)
    }
}

/// Whether a drag may land in a zone of `action`: terminal-only zones reject
/// every other tab, mirroring the GPUI drop zones' `can_drop`.
fn drop_zone_accepts(action: WorkspaceDropAction, drag: &WorkspaceDrag) -> bool {
    match action {
        WorkspaceDropAction::SplitTop | WorkspaceDropAction::SplitBottom => {
            matches!(drag.tab, WorkspaceTabConfig::Terminal { .. })
        }
        _ => true,
    }
}

/// The lightweight chip shown under the pointer during a workspace drag
/// (GPUI's `WorkspaceDragPreview`).
fn drag_preview(title: &str) -> View {
    div()
        .px(10.)
        .py(6.)
        .rounded(6.)
        .border(1.)
        .border_color(token("console.border"))
        .bg(token("console.raised"))
        .shadow(BoxShadow {
            color: Color(0, 0, 0, 70),
            offset: Transform { x: 0., y: 4. },
            blur_radius: 16.,
            spread: 0.,
        })
        .text_size(12.)
        .text_color(token("console.text"))
        .child(title.to_owned())
}

// ---------------------------------------------------------------------------
// Pure tree operations (GPUI `workspace/ops.rs`)
// ---------------------------------------------------------------------------

/// The desks the app knows about, keyed by workspace key.
pub type DeskMap = HashMap<Option<String>, WorkspaceNode>;

/// Move from one desk to another.
///
/// The desk being left is parked under its key, whole — its split, its tabs,
/// everything — and the desk being entered comes back exactly as it was left.
/// A desk that has never been visited starts empty, with a pane of its own so
/// its state never shares with another desk's.
#[allow(dead_code)]
pub fn switch_desk(
    desks: &mut DeskMap,
    current_tree: &WorkspaceNode,
    current_key: &Option<String>,
    next_key: &Option<String>,
) -> WorkspaceNode {
    desks.insert(current_key.clone(), current_tree.clone());
    if let Some(saved) = desks.get(next_key) {
        return saved.clone();
    }
    WorkspaceNode::leaf(console_core::desk_leaf_id(next_key))
}

/// The pane a tab lands in: the active pane, or the first leaf when there are
/// no panes yet.
#[allow(dead_code)]
pub fn active_leaf<'a>(
    root: &'a mut WorkspaceNode,
    active_pane_id: Option<&str>,
) -> &'a mut LeafPaneNode {
    // Resolve the target pane id with only immutable peeks, then take the
    // single mutable borrow at the end.
    let target_id = match active_pane_id {
        Some(id) if root.leaves().iter().any(|leaf| leaf.id == id) => Some(id.to_string()),
        _ => root.first_leaf().map(|leaf| leaf.id.clone()),
    };
    match target_id {
        Some(id) => root.leaf_mut(&id).expect("target pane exists"),
        None => {
            // No leaves at all: swap the root for a fresh default leaf.
            *root = WorkspaceNode::leaf("pane-main");
            root.leaf_mut("pane-main").expect("fresh leaf exists")
        }
    }
}

/// Whether a changes review for [session_id] is the active tab of some pane,
/// so it is on screen right now. A review tab left open behind another tab in
/// its pane does not count.
#[allow(dead_code)]
pub fn changes_review_visible(root: &WorkspaceNode, session_id: &str) -> bool {
    root.leaves().into_iter().any(|leaf| {
        leaf.tabs.iter().any(|tab| {
            matches!(
                tab,
                WorkspaceTabConfig::ChangesReview { session_id: sid, .. } if sid == session_id
            ) && leaf.active_tab_id.as_deref() == Some(tab.id().as_str())
        })
    })
}

/// Open a tab in the given pane (creating the pane when needed). If the tab
/// is already open there, it is only activated.
#[allow(dead_code)]
pub fn open_tab(root: &mut WorkspaceNode, pane_id: &str, tab: WorkspaceTabConfig) {
    let leaf = active_leaf(root, Some(pane_id));
    let tab_id = tab.id();
    if let Some(existing) = leaf.tabs.iter_mut().find(|t| t.id() == tab_id) {
        if let Some(ts) = tab.last_active_at_ms() {
            existing.set_last_active_at_ms(Some(ts));
        }
    } else {
        leaf.tabs.push(tab);
    }
    leaf.active_tab_id = Some(tab_id);
}

/// Add a tab to a pane without changing which tab is active. If the pane has
/// no active tab yet, the new tab becomes active.
#[allow(dead_code)]
pub fn open_tab_in_background(
    root: &mut WorkspaceNode,
    pane_id: &str,
    tab: WorkspaceTabConfig,
) {
    let leaf = active_leaf(root, Some(pane_id));
    let tab_id = tab.id();
    if !leaf.tabs.iter().any(|t| t.id() == tab_id) {
        leaf.tabs.push(tab);
    }
    if leaf.active_tab_id.is_none() {
        leaf.active_tab_id = Some(tab_id);
    }
}

/// Open a tab, or replace an existing preview tab if found.
/// Replacement stays within its kind: a file preview replaces only a file
/// tab, a diff preview only a diff tab. The shared preview slot can otherwise
/// point at the other kind and eat it (e.g. opening a file kills an open
/// diff). A rejected replace falls through to opening a new tab.
#[allow(dead_code)]
pub fn replace_or_open_tab(
    root: &mut WorkspaceNode,
    pane_id: &str,
    replace_tab_id: Option<&str>,
    new_tab: WorkspaceTabConfig,
) -> String {
    let leaf = active_leaf(root, Some(pane_id));
    let new_tab_id = new_tab.id();

    if let Some(target_id) = replace_tab_id
        && let Some(pos) = leaf.tabs.iter().position(|t| t.id() == target_id)
    {
        let same_kind = std::mem::discriminant(&leaf.tabs[pos]) == std::mem::discriminant(&new_tab);
        if same_kind {
            leaf.tabs[pos] = new_tab;
            leaf.active_tab_id = Some(new_tab_id.clone());
            return new_tab_id;
        }
    }

    if let Some(existing) = leaf.tabs.iter_mut().find(|t| t.id() == new_tab_id) {
        if let Some(ts) = new_tab.last_active_at_ms() {
            existing.set_last_active_at_ms(Some(ts));
        }
    } else {
        leaf.tabs.push(new_tab);
    }
    leaf.active_tab_id = Some(new_tab_id.clone());
    new_tab_id
}

/// Move a tab into an existing pane, removing it from its source first.
/// Existing tabs are deduplicated and activated instead of duplicated.
#[allow(dead_code)]
pub fn move_tab_to_pane(
    root: &mut WorkspaceNode,
    source_pane_id: Option<&str>,
    target_pane_id: &str,
    tab: WorkspaceTabConfig,
) -> Option<String> {
    root.leaf_mut(target_pane_id)?;

    let tab_id = tab.id();
    if source_pane_id != Some(target_pane_id)
        && let Some(source_pane_id) = source_pane_id
    {
        let _ = close_tab(root, source_pane_id, &tab_id);
    }
    open_tab(root, target_pane_id, tab);
    Some(target_pane_id.to_string())
}

/// Close a tab in a pane, activating the most recently active remaining tab,
/// or falling back to the left neighbor. Returns the id of the tab that became active, if any.
#[allow(dead_code)]
pub fn close_tab(root: &mut WorkspaceNode, pane_id: &str, tab_id: &str) -> Option<String> {
    let leaf = root.leaf_mut(pane_id)?;
    let closed_index = leaf.tabs.iter().position(|t| t.id() == tab_id)?;
    leaf.tabs.remove(closed_index);

    if leaf.active_tab_id.as_deref() == Some(tab_id) {
        let fallback_by_position = leaf
            .tabs
            .get(closed_index.saturating_sub(1))
            .or_else(|| leaf.tabs.first())
            .map(|tab| tab.id());

        let mru = leaf
            .tabs
            .iter()
            .filter_map(|tab| tab.last_active_at_ms().map(|ts| (ts, tab.id())))
            .max_by_key(|(ts, _)| *ts)
            .map(|(_, id)| id);

        leaf.active_tab_id = mru.or(fallback_by_position);
    }
    leaf.active_tab_id.clone()
}

/// True when no pane in the workspace holds a tab: the empty state, however
/// many (empty) panes the layout is split into.
#[allow(dead_code)]
pub fn is_workspace_empty(root: &WorkspaceNode) -> bool {
    root.leaves().iter().all(|leaf| leaf.tabs.is_empty())
}

/// The pane currently zoomed, if any. Zoom only means something when there
/// are other panes to hide, so a lone pane is never reported as zoomed.
#[allow(dead_code)]
pub fn zoomed_leaf<'a>(
    root: &'a WorkspaceNode,
    zoomed: &HashSet<String>,
) -> Option<&'a LeafPaneNode> {
    let leaves = root.leaves();
    if leaves.len() < 2 {
        return None;
    }
    leaves.into_iter().find(|leaf| zoomed.contains(&leaf.id))
}

/// The pane holding the workspace's chat: the "center" a tab can be moved to.
/// When several panes hold a chat tab, the most recently used one wins.
#[allow(dead_code)]
pub fn chat_pane_id(root: &WorkspaceNode) -> Option<String> {
    let mut best: Option<(i64, String)> = None;
    for leaf in root.leaves() {
        for tab in &leaf.tabs {
            if let WorkspaceTabConfig::Chat {
                last_active_at_ms, ..
            } = tab
            {
                let ts = last_active_at_ms.unwrap_or(0);
                if best.as_ref().is_none_or(|(b, _)| ts > *b) {
                    best = Some((ts, leaf.id.clone()));
                }
            }
        }
    }
    best.map(|(_, pane)| pane)
}

/// Remove a pane and collapse its parent split into the remaining sibling.
/// The final pane is never removed, so the workspace always has a host for a
/// new chat.
#[allow(dead_code)]
pub fn close_pane(root: &mut WorkspaceNode, pane_id: &str) -> bool {
    if root.leaves().len() <= 1 {
        return false;
    }

    fn remove_from(node: &mut WorkspaceNode, pane_id: &str) -> bool {
        let WorkspaceNode::Split(split) = node else {
            return false;
        };

        for child_index in 0..2 {
            let contains_target = split.children[child_index]
                .leaves()
                .iter()
                .any(|leaf| leaf.id == pane_id);
            if !contains_target {
                continue;
            }

            let direct_target = matches!(
                split.children[child_index].as_ref(),
                WorkspaceNode::Leaf(leaf) if leaf.id == pane_id
            );
            if direct_target {
                let sibling = split.children[1 - child_index].as_ref().clone();
                *node = sibling;
                return true;
            }

            if remove_from(&mut split.children[child_index], pane_id) {
                return true;
            }
        }
        false
    }

    remove_from(root, pane_id)
}

/// Activate a tab in a pane.
#[allow(dead_code)]
pub fn select_tab(root: &mut WorkspaceNode, pane_id: &str, tab_id: &str) {
    if let Some(leaf) = root.leaf_mut(pane_id)
        && leaf.tabs.iter().any(|t| t.id() == tab_id)
    {
        leaf.active_tab_id = Some(tab_id.to_string());
    }
}

/// Update the stored project of every tab with `tab_id` across the tree.
/// Keeps open tabs in step when a tab's folder is changed.
#[allow(dead_code)]
pub fn set_tab_project(root: &mut WorkspaceNode, tab_id: &str, project_id: Option<String>) -> bool {
    let mut updated = false;
    for leaf in root.leaves_mut() {
        for tab in &mut leaf.tabs {
            if tab.id() == tab_id {
                tab.set_project_id(project_id.clone());
                updated = true;
            }
        }
    }
    updated
}

/// Remove the tab with `tab_id` from wherever it lives in the tree,
/// fixing up active ids. Returns the removed tab, if any.
#[allow(dead_code)]
pub fn take_tab(root: &mut WorkspaceNode, tab_id: &str) -> Option<WorkspaceTabConfig> {
    let mut removed: Option<WorkspaceTabConfig> = None;
    let mut to_close: Vec<(String, String)> = Vec::new();
    for leaf in root.leaves() {
        for tab in &leaf.tabs {
            if tab.id() == tab_id && removed.is_none() {
                removed = Some(tab.clone());
                to_close.push((leaf.id.clone(), tab.id()));
            } else if tab.id() == tab_id {
                to_close.push((leaf.id.clone(), tab.id()));
            }
        }
    }
    for (pane_id, tid) in to_close {
        let _ = close_tab(root, &pane_id, &tid);
    }
    removed
}

/// Drop every tab whose stored project differs from `project_id`.
/// Enforces the invariant that a workspace only holds its own folder's tabs.
/// Fixes up active ids to the last remaining tab per leaf.
#[allow(dead_code)]
pub fn retain_project_tabs(root: &mut WorkspaceNode, project_id: &Option<String>) {
    let mut to_close: Vec<(String, String)> = Vec::new();
    for leaf in root.leaves() {
        for tab in &leaf.tabs {
            let tab_proj = tab.project_id().map(str::to_owned);
            if tab_proj != *project_id {
                to_close.push((leaf.id.clone(), tab.id()));
            }
        }
    }
    for (pane_id, tab_id) in to_close {
        let _ = close_tab(root, &pane_id, &tab_id);
    }
}

/// Drop every Settings tab from the tree.
///
/// The settings are no longer a tab: they take over the window. The variant
/// stays in the workspace model so a workspace saved by an older build still
/// parses, but a restored one must not bring the old tab back.
#[allow(dead_code)]
pub fn retain_non_settings_tabs(root: &mut WorkspaceNode) {
    let mut to_close: Vec<(String, String)> = Vec::new();
    for leaf in root.leaves() {
        for tab in &leaf.tabs {
            if matches!(tab, WorkspaceTabConfig::Settings { .. }) {
                to_close.push((leaf.id.clone(), tab.id()));
            }
        }
    }
    for (pane_id, tab_id) in to_close {
        let _ = close_tab(root, &pane_id, &tab_id);
    }
}

/// Find a tab by id anywhere in the tree.
#[allow(dead_code)]
pub fn find_tab(root: &WorkspaceNode, tab_id: &str) -> Option<WorkspaceTabConfig> {
    for leaf in root.leaves() {
        for tab in &leaf.tabs {
            if tab.id() == tab_id {
                return Some(tab.clone());
            }
        }
    }
    None
}

/// Ids of every browser tab in the tree. Used to find browser views that no
/// open or stashed workspace references any more.
#[allow(dead_code)]
pub fn browser_ids(root: &WorkspaceNode) -> Vec<String> {
    root.leaves()
        .iter()
        .flat_map(|leaf| leaf.tabs.iter())
        .filter_map(|tab| match tab {
            WorkspaceTabConfig::Browser { browser_id, .. } => Some(browser_id.clone()),
            _ => None,
        })
        .collect()
}

/// File paths backing every file/diff tab in the tree. Used to evict cached
/// file contents and viewer state for tabs that are no longer open anywhere.
#[allow(dead_code)]
pub fn open_file_paths(root: &WorkspaceNode) -> Vec<String> {
    let mut out = Vec::new();
    for leaf in root.leaves() {
        for tab in &leaf.tabs {
            match tab {
                WorkspaceTabConfig::File { path, .. } | WorkspaceTabConfig::Diff { path, .. } => {
                    out.push(path.clone())
                }
                _ => {}
            }
        }
    }
    out
}

/// Rename every tab whose id matches `predicate` across the whole tree.
/// Used to keep open chat tabs in step with the session's title.
#[allow(dead_code)]
pub fn rename_tabs(
    root: &mut WorkspaceNode,
    predicate: impl Fn(&WorkspaceTabConfig) -> bool,
    title: impl Into<String>,
) {
    let title = title.into();
    for leaf in root.leaves_mut() {
        for tab in &mut leaf.tabs {
            if predicate(tab) {
                tab.set_title(title.clone());
            }
        }
    }
}

/// Update the provider on every chat tab matching `predicate`.
#[allow(dead_code)]
pub fn sync_chat_provider(
    root: &mut WorkspaceNode,
    predicate: impl Fn(&WorkspaceTabConfig) -> bool,
    provider: String,
) {
    for leaf in root.leaves_mut() {
        for tab in &mut leaf.tabs {
            if predicate(tab)
                && let WorkspaceTabConfig::Chat { provider: p, .. } = tab
            {
                *p = Some(provider.clone());
            }
        }
    }
}

/// Close every tab whose id matches `predicate` across the whole tree,
/// fixing up active ids as it goes.
#[allow(dead_code)]
pub fn close_matching_tabs(
    root: &mut WorkspaceNode,
    predicate: impl Fn(&WorkspaceTabConfig) -> bool,
) {
    let mut to_close: Vec<(String, String)> = Vec::new();
    for leaf in root.leaves() {
        for tab in &leaf.tabs {
            if predicate(tab) {
                to_close.push((leaf.id.clone(), tab.id()));
            }
        }
    }
    for (pane_id, tab_id) in to_close {
        let _ = close_tab(root, &pane_id, &tab_id);
    }
}

/// Split a leaf pane into two, keeping the original leaf and adding a fresh
/// empty one beside it. Returns the id of the new pane.
#[allow(dead_code)]
pub fn split_pane(
    root: &mut WorkspaceNode,
    pane_id: &str,
    direction: SplitDirection,
) -> Option<String> {
    let new_id = format!("pane-{}", unique_suffix());
    let split_id = format!("split-{}", unique_suffix());
    let new_leaf = WorkspaceNode::leaf(new_id.clone());

    fn inject(
        node: &mut WorkspaceNode,
        pane_id: &str,
        split_id: &str,
        direction: SplitDirection,
        new_leaf: WorkspaceNode,
    ) -> bool {
        match node {
            WorkspaceNode::Leaf(leaf) if leaf.id == pane_id => {
                *node = split_node(split_id, direction, node.clone(), new_leaf);
                true
            }
            WorkspaceNode::Leaf(_) => false,
            WorkspaceNode::Split(split) => inject(
                &mut split.children[0],
                pane_id,
                split_id,
                direction,
                new_leaf.clone(),
            ) || inject(&mut split.children[1], pane_id, split_id, direction, new_leaf),
        }
    }

    if inject(root, pane_id, &split_id, direction, new_leaf) {
        Some(new_id)
    } else {
        None
    }
}

/// Move a tab into a new split adjacent to `target_pane_id`.
///
/// `insert_first` puts the dragged tab's pane before the target pane (left
/// for `Horizontal`, above for `Vertical`).
///
/// The source pane is optional so sidebar sessions can be dropped into a new
/// pane without first existing in the workspace tree. Existing workspace tabs
/// are detached without disposing their underlying resource.
#[allow(dead_code)]
pub fn move_tab_to_split(
    root: &mut WorkspaceNode,
    source_pane_id: Option<&str>,
    target_pane_id: &str,
    tab: WorkspaceTabConfig,
    direction: SplitDirection,
    insert_first: bool,
) -> Option<String> {
    root.leaf_mut(target_pane_id)?;

    let tab_id = tab.id();
    if let Some(source_pane_id) = source_pane_id {
        let _ = close_tab(root, source_pane_id, &tab_id);
    }

    let new_pane_id = format!("pane-{}", unique_suffix());
    let split_id = format!("split-{}", unique_suffix());
    let new_leaf = WorkspaceNode::Leaf(LeafPaneNode {
        id: new_pane_id.clone(),
        tabs: vec![tab],
        active_tab_id: Some(tab_id),
    });

    fn inject(
        node: &mut WorkspaceNode,
        target_pane_id: &str,
        split_id: &str,
        direction: SplitDirection,
        insert_first: bool,
        new_leaf: WorkspaceNode,
    ) -> bool {
        match node {
            WorkspaceNode::Leaf(leaf) if leaf.id == target_pane_id => {
                let original = node.clone();
                *node = if insert_first {
                    split_node(split_id, direction, new_leaf, original)
                } else {
                    split_node(split_id, direction, original, new_leaf)
                };
                true
            }
            WorkspaceNode::Leaf(_) => false,
            WorkspaceNode::Split(split) => inject(
                &mut split.children[0],
                target_pane_id,
                split_id,
                direction,
                insert_first,
                new_leaf.clone(),
            ) || inject(
                &mut split.children[1],
                target_pane_id,
                split_id,
                direction,
                insert_first,
                new_leaf,
            ),
        }
    }

    inject(
        root,
        target_pane_id,
        &split_id,
        direction,
        insert_first,
        new_leaf,
    )
    .then_some(new_pane_id)
}

/// Move a tab into a new left/right split adjacent to `target_pane_id`.
/// Convenience wrapper over [`move_tab_to_split`] for the horizontal case.
#[allow(dead_code)]
pub fn move_tab_to_horizontal_split(
    root: &mut WorkspaceNode,
    source_pane_id: Option<&str>,
    target_pane_id: &str,
    tab: WorkspaceTabConfig,
    insert_left: bool,
) -> Option<String> {
    move_tab_to_split(
        root,
        source_pane_id,
        target_pane_id,
        tab,
        SplitDirection::Horizontal,
        insert_left,
    )
}

/// Update the proportion of a split node given a new size for the first child (in percent, e.g. 10.0..=90.0).
#[allow(dead_code)]
pub fn resize_split(root: &mut WorkspaceNode, split_id: &str, size_0: f32) -> bool {
    let size_0 = size_0.clamp(10.0, 90.0);
    let size_1 = 100.0 - size_0;

    fn update_split(node: &mut WorkspaceNode, split_id: &str, sizes: [f32; 2]) -> bool {
        match node {
            WorkspaceNode::Split(split) if split.id == split_id => {
                split.sizes = sizes;
                true
            }
            WorkspaceNode::Split(split) => {
                update_split(&mut split.children[0], split_id, sizes)
                    || update_split(&mut split.children[1], split_id, sizes)
            }
            WorkspaceNode::Leaf(_) => false,
        }
    }

    update_split(root, split_id, [size_0, size_1])
}

/// Find current sizes for a split node.
#[allow(dead_code)]
pub fn find_split_sizes(root: &WorkspaceNode, split_id: &str) -> Option<[f32; 2]> {
    match root {
        WorkspaceNode::Split(split) if split.id == split_id => Some(split.sizes),
        WorkspaceNode::Split(split) => find_split_sizes(&split.children[0], split_id)
            .or_else(|| find_split_sizes(&split.children[1], split_id)),
        WorkspaceNode::Leaf(_) => None,
    }
}

/// A short unique suffix for generated pane/split ids.
fn unique_suffix() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("{nanos:x}")
}

// ---------------------------------------------------------------------------
// Empty state (GPUI `workspace/empty_state.rs`)
// ---------------------------------------------------------------------------

/// Centered empty state for a pane with no open chat tab: a quiet welcome
/// with a single "New Chat" action to get started.
#[allow(dead_code)]
pub fn empty_chat_state(on_new_chat: impl Fn() + 'static) -> View {
    let on_new_chat = Rc::new(on_new_chat);
    column()
        .id("workspace-empty-state")
        .grow()
        .min_h(0.)
        .w_full()
        .bg(token("console.chat"))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_y(6.)
        .child(
            div()
                .w(44.)
                .h(44.)
                .rounded(12.)
                .bg(token("console.chat"))
                .border(1.)
                .border_color(token("console.border"))
                .flex()
                .items_center()
                .justify_center()
                .child(app_icon(IconName::ChatRoundLine, 24.)),
        )
        .child(
            text("No chat open")
                .mt(14.)
                .text_size(20.)
                .font_weight(500)
                .text_color(token("console.text")),
        )
        .child(
            text("Pick a task from the sidebar or start a new chat to begin.")
                .max_w(360.)
                .text_align(zgx::text_layout::TextAlign::Center)
                .text_size(12.5)
                .line_height(19.)
                .text_wrap(true)
                .text_color(token("console.text_tertiary")),
        )
        .child(
            row()
                .id("empty-state-new-chat")
                .mt(20.)
                .h(34.)
                .px(16.)
                .rounded(8.)
                .bg(token("console.chat"))
                .border(1.)
                .border_color(token("console.border"))
                .gap(8.)
                .items_center()
                .cursor(Cursor::Pointer)
                .hover(|s| s.border_color(token("console.accent")).opacity(0.9))
                .active(|s| s.opacity(0.8))
                .on_click({
                    let on_new_chat = on_new_chat.clone();
                    move || on_new_chat()
                })
                .child(app_icon(IconName::Compose, 14.))
                .child(
                    text("New Chat")
                        .text_size(13.)
                        .font_weight(500)
                        .text_color(token("console.text")),
                ),
        )
}

// ---------------------------------------------------------------------------
// Tab strip (GPUI `workspace/tab_bar.rs`)
// ---------------------------------------------------------------------------

/// Runs a tab-menu choice: (pane id, tab id, action).
pub type TabMenuHandler = Rc<dyn Fn(&str, &str, WorkspaceTabMenuAction)>;

/// A menu entry's action, run when it is picked.
pub type MenuAction = Rc<dyn Fn()>;

/// Supplies a pane's `+` dropdown: the rows to show, keyed by pane id so
/// panes never share a menu.
pub type NewTabMenuProvider = Rc<dyn Fn(&str) -> Option<Vec<(String, MenuAction)>>>;

/// The entries a tab's menu offers, in order.
///
/// - Zoom is offered when there are other panes to hide, or to bring back.
/// - Splits need a sibling tab: splitting a pane's only tab would empty the
///   pane, which then closes, leaving the layout as it was.
/// - Move to center needs a chat pane that is not this one.
/// - Split up / down are terminal-only, like their drop zones.
#[allow(dead_code)]
pub fn tab_menu_actions(
    tab: &WorkspaceTabConfig,
    pane_id: &str,
    pane_tab_count: usize,
    chat_pane_id: Option<&str>,
    can_zoom: bool,
) -> Vec<WorkspaceTabMenuAction> {
    let mut actions = Vec::new();
    if can_zoom {
        actions.push(WorkspaceTabMenuAction::ToggleZoom);
    }
    let can_split = pane_tab_count > 1;
    if can_split {
        actions.push(WorkspaceTabMenuAction::SplitRight);
        actions.push(WorkspaceTabMenuAction::SplitLeft);
    }
    if chat_pane_id.is_some_and(|chat| chat != pane_id) {
        actions.push(WorkspaceTabMenuAction::MoveToCenter);
    }
    if can_split && matches!(tab, WorkspaceTabConfig::Terminal { .. }) {
        actions.push(WorkspaceTabMenuAction::SplitUp);
        actions.push(WorkspaceTabMenuAction::SplitDown);
    }
    actions
}

/// The tab strip's height, as the GPUI theme's `TABBAR_HEIGHT`.
const TABBAR_HEIGHT: f32 = 38.;

/// The workspace's tab strip for one leaf pane, ported from GPUI
/// `WorkspaceTabBar`. Dragging tabs between panes and the per-type icons come
/// from the desktop app's `WorkspaceTabItem`. Rendered with
/// [`WorkspaceTabBar::render`]; it is a retained view, so the caller
/// re-renders when the pane's model changes.
pub struct WorkspaceTabBar {
    pane: LeafPaneNode,
    is_focused: bool,
    on_select: Rc<dyn Fn(&str, &str)>,
    on_close: Rc<dyn Fn(&str, &str)>,
    can_close_pane: bool,
    on_close_pane: Rc<dyn Fn(&str)>,
    new_tab_menu: Option<NewTabMenuProvider>,
    on_tab_menu: Option<TabMenuHandler>,
    /// The pane holding the chat. A tab already there has nothing to "move to
    /// center".
    chat_pane_id: Option<String>,
    /// There are other panes to hide, so the tab menu offers zoom.
    can_zoom: bool,
    /// This pane is the one filling the workspace.
    zoomed: bool,
    /// Files whose buffer has unsaved edits, so their tab shows a dot in place
    /// of the close button. The desktop app owns the editors, so it computes
    /// this per render rather than the strip reaching into editor state.
    dirty_paths: HashSet<String>,
    /// Set while one of this workspace's tabs is being dragged; the pane's
    /// drop-zone overlay shows only while it is.
    dragging: Signal<bool>,
}

impl WorkspaceTabBar {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        pane: LeafPaneNode,
        is_focused: bool,
        on_select: impl Fn(&str, &str) + 'static,
        on_close: impl Fn(&str, &str) + 'static,
        can_close_pane: bool,
        on_close_pane: impl Fn(&str) + 'static,
        dragging: Signal<bool>,
    ) -> Self {
        Self {
            pane,
            is_focused,
            on_select: Rc::new(on_select),
            on_close: Rc::new(on_close),
            can_close_pane,
            on_close_pane: Rc::new(on_close_pane),
            new_tab_menu: None,
            on_tab_menu: None,
            chat_pane_id: None,
            can_zoom: false,
            zoomed: false,
            dirty_paths: HashSet::new(),
            dragging,
        }
    }

    /// The right-click menu on each tab, and double-click to zoom: zoom,
    /// split right or left, or move the tab to the center pane (the one
    /// holding the chat).
    pub fn with_tab_menu(
        mut self,
        handler: Option<TabMenuHandler>,
        chat_pane_id: Option<String>,
        can_zoom: bool,
        zoomed: bool,
    ) -> Self {
        self.on_tab_menu = handler;
        self.chat_pane_id = chat_pane_id;
        self.can_zoom = can_zoom;
        self.zoomed = zoomed;
        self
    }

    /// The `+` button's dropdown. Called with this pane's id; `None` hides the button.
    pub fn with_new_tab_menu(mut self, provider: Option<NewTabMenuProvider>) -> Self {
        self.new_tab_menu = provider;
        self
    }

    /// Supply the file paths whose buffer is dirty. Those tabs swap their
    /// close button for a dot, and the dot still closes the tab.
    pub fn with_dirty_paths(mut self, dirty_paths: HashSet<String>) -> Self {
        self.dirty_paths = dirty_paths;
        self
    }

    /// A tab's icon, per tab type, as the GPUI strip draws it.
    fn tab_icon(tab: &WorkspaceTabConfig, _is_active: bool) -> View {
        // The GPUI strip tints icons by active state; zgx icons follow the
        // parent's text colour, which the tab already styles.
        match tab {
            WorkspaceTabConfig::Chat { provider, .. } => match provider.as_deref() {
                Some(p) if !p.is_empty() => provider_app_icon(p, 11.),
                _ => app_icon(IconName::ChatRoundLine, 11.),
            },
            WorkspaceTabConfig::Terminal { .. } => app_icon(IconName::Terminal, 11.),
            WorkspaceTabConfig::File { path, .. } | WorkspaceTabConfig::Diff { path, .. } => {
                let name = std::path::Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(path);
                // console-shared's icon table is not a dependency here; the
                // extension doubles as the icon key, falling back to a plain
                // file mark.
                let key = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                let icon = FileTypeIcon::from_key(&key)
                    .filter(|_| key != name.to_ascii_lowercase())
                    .unwrap_or(FileTypeIcon::File);
                app_icon(IconName::FileType(icon), 13.)
            }
            WorkspaceTabConfig::Browser { .. } => app_icon(IconName::Globe, 11.),
            WorkspaceTabConfig::Device { .. } => app_icon(IconName::Smartphone, 11.),
            WorkspaceTabConfig::Computer { .. } => app_icon(IconName::Computer, 11.),
            WorkspaceTabConfig::FileTree { .. } => app_icon(IconName::Folder, 11.),
            WorkspaceTabConfig::ChangesReview { .. } => app_icon(IconName::FileDiff, 11.),
            WorkspaceTabConfig::Settings { .. } => app_icon(IconName::Settings, 11.),
        }
    }

    /// Build the strip. A `component`, so it owns its scroll-offset signal.
    pub fn render(self) -> View {
        component(move |cx| {
            let scroll_offset = cx.state(0.);
            let pane_id = self.pane.id.clone();
            let active_id = self.pane.active_tab_id.clone();
            let pane_focused = self.is_focused;
            let on_sel = self.on_select;
            let on_cls = self.on_close;
            let can_close_pane = self.can_close_pane;
            let on_close_pane = self.on_close_pane;
            let new_tab_menu = self
                .new_tab_menu
                .as_ref()
                .and_then(|provider| provider(&pane_id));
            let on_tab_menu = self.on_tab_menu;
            let chat_pane_id = self.chat_pane_id;
            let can_zoom = self.can_zoom;
            let pane_zoomed = self.zoomed;
            let pane_tab_count = self.pane.tabs.len();
            let dirty_paths = self.dirty_paths;
            let dragging = self.dragging;

            let mut bar = row()
                .id(format!("workspace-tab-bar-{pane_id}"))
                .h(TABBAR_HEIGHT)
                .w_full()
                .bg(token("console.canvas"))
                .border_edges(Insets { top: 0., right: 0., bottom: 1., left: 0. })
                .border_color(token("console.border"))
                .items_center()
                .justify_between()
                .px(4.);

            // Tabs scroll list.
            let mut strip = scroll_x(scroll_offset.clone())
                .id(format!("workspace-tabs-scroll-{pane_id}"))
                .grow()
                .h_full()
                .flex()
                .items_center()
                .gap_x(2.)
                .overflow_x_hidden();

            let tabs: Vec<View> = self
                .pane
                .tabs
                .into_iter()
                .map(|tab| {
                    let menu_actions = on_tab_menu
                        .as_ref()
                        .map(|_| {
                            tab_menu_actions(
                                &tab,
                                &pane_id,
                                pane_tab_count,
                                chat_pane_id.as_deref(),
                                can_zoom,
                            )
                        })
                        .unwrap_or_default();
                    let tab_id = tab.id();
                    let is_active = active_id.as_deref() == Some(tab_id.as_str());
                    let title = tab
                        .title()
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or(tab.title())
                        .trim()
                        .to_string();
                    let is_dirty = match &tab {
                        WorkspaceTabConfig::File { path, .. } => dirty_paths.contains(path),
                        _ => false,
                    };

                    let mut tab_view = row()
                        .id(format!("workspace-tab-{pane_id}-{tab_id}"))
                        .relative()
                        .shrink_0()
                        .h(30.)
                        .px(10.)
                        .flex()
                        .items_center()
                        .gap_x(6.)
                        .cursor(Cursor::Pointer)
                        // Only the focused pane shows the accent underline;
                        // other panes show none.
                        .when(is_active, |s| {
                            s.bg(token("console.surface"))
                                .text_color(token("console.text"))
                                .when(pane_focused, |s| {
                                    s.border_edges(Insets { top: 0., right: 0., bottom: 2., left: 0. })
                                        .border_color(token("console.accent"))
                                })
                        })
                        .when(!is_active, |s| {
                            s.text_color(token("console.text_tertiary")).hover(|h| {
                                h.bg(token("console.raised"))
                                    .text_color(token("console.text"))
                            })
                        })
                        .on_event({
                            // Double-click zooms, as the GPUI strip did via
                            // the mouse-down click count.
                            let pane_id = pane_id.clone();
                            let tab_id = tab_id.clone();
                            let on_zoom = on_tab_menu.clone();
                            move |cx| {
                                if cx.phase == EventPhase::Capture {
                                    return;
                                }
                                if let InputEvent::PointerUp {
                                    button: PointerButton::Primary,
                                    ..
                                } = cx.event
                                    && cx.click_count() == 2
                                    && let Some(on_zoom) = on_zoom.as_ref()
                                {
                                    cx.stop_propagation();
                                    on_zoom(&pane_id, &tab_id, WorkspaceTabMenuAction::ToggleZoom);
                                }
                            }
                        })
                        .on_click({
                            let pane_id = pane_id.clone();
                            let tab_id = tab_id.clone();
                            let on_sel = on_sel.clone();
                            move || on_sel(&pane_id, &tab_id)
                        })
                        .on_drag({
                            let drag = WorkspaceDrag::new(tab.clone(), Some(pane_id.clone()));
                            let dragging = dragging.clone();
                            move || {
                                dragging.set(true);
                                drag.clone()
                            }
                        })
                        .on_drag_end({
                            let dragging = dragging.clone();
                            move |_: &WorkspaceDrag, _: bool| {
                                dragging.set(false);
                            }
                        })
                        .drag_preview(|drag: &WorkspaceDrag| drag_preview(drag.tab.title()))
                        .child(Self::tab_icon(&tab, is_active))
                        .child(
                            text(title)
                                .max_w(140.)
                                .truncate()
                                .text_size(12.)
                                .font_weight(if is_active { 500 } else { 400 }),
                        );

                    // Close: a hover-only X on a clean tab; a dirty buffer
                    // shows a plain, always-visible dot instead. zgx has no
                    // group-hover, so the X stays visible, tinted faintly.
                    let close_button = if is_dirty {
                        div()
                            .p(3.)
                            .child(
                                div()
                                    .w(8.)
                                    .h(8.)
                                    .rounded(4.)
                                    .bg(token("console.text_secondary"))
                                    .when(!is_active, |dot| dot.opacity(0.7)),
                            )
                    } else {
                        div()
                            .p(3.)
                            .rounded(4.)
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(token("console.overlay")))
                            .tooltip("Close tab")
                            .child(app_icon(IconName::Close, 12.))
                            .on_event({
                                // Stopping the press keeps the tab's own
                                // select and drag from taking it.
                                let pane_id = pane_id.clone();
                                let tab_id = tab_id.clone();
                                let on_cls = on_cls.clone();
                                move |cx| {
                                    if cx.phase == EventPhase::Capture {
                                        return;
                                    }
                                    match &cx.event {
                                        InputEvent::PointerDown {
                                            button: PointerButton::Primary,
                                            ..
                                        }
                                        | InputEvent::PointerUp {
                                            button: PointerButton::Primary,
                                            ..
                                        } => {
                                            cx.stop_propagation();
                                            if matches!(
                                                cx.event,
                                                InputEvent::PointerUp {
                                                    button: PointerButton::Primary,
                                                    ..
                                                }
                                            ) {
                                                on_cls(&pane_id, &tab_id);
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            })
                    };
                    tab_view = tab_view.child(close_button);

                    if !menu_actions.is_empty() {
                        let pane_id = pane_id.clone();
                        let tab_id = tab_id.clone();
                        let on_tab_menu = on_tab_menu.clone().expect("menu present");
                        let zoomed = pane_zoomed;
                        tab_view = tab_view.context_menu(move |_| {
                            menu_actions
                                .iter()
                                .map(|&action| {
                                    let on_pick = on_tab_menu.clone();
                                    let pane_id = pane_id.clone();
                                    let tab_id = tab_id.clone();
                                    menu_item(action.label(zoomed)).on_click(move || {
                                        on_pick(&pane_id, &tab_id, action)
                                    })
                                })
                                .collect::<Vec<View>>()
                        });
                    }

                    tab_view
                })
                .collect();

            strip = strip.children_vec(tabs);

            // The `+` button's dropdown, when this pane has one.
            if let Some(items) = new_tab_menu {
                let open = cx.state(false);
                let open_click = open.clone();
                let open_menu = open.clone();
                strip = strip.child(
                    div()
                        .id(format!("workspace-new-tab-{pane_id}"))
                        .shrink_0()
                        .w(22.)
                        .h(22.)
                        .rounded(4.)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(Cursor::Pointer)
                        .hover(|s| s.bg(token("console.overlay")))
                        .tooltip("New tab")
                        .child(app_icon(IconName::Plus, 12.))
                        .on_click(move || {
                            open_click.set(!open_click.get());
                        })
                        .context_menu(move |_| {
                            items
                                .iter()
                                .map(|(label, action)| {
                                    let action = action.clone();
                                    menu_item(label.clone()).on_click(move || action())
                                })
                                .collect::<Vec<View>>()
                        })
                        .context_menu_below(true)
                        .context_menu_open(open_menu),
                );
            }

            bar = bar.child(strip);

            if can_close_pane {
                let pane_id = pane_id.clone();
                bar = bar.child(
                    div()
                        .id(format!("workspace-close-pane-{pane_id}"))
                        .p(4.)
                        .rounded(4.)
                        .cursor(Cursor::Pointer)
                        .hover(|s| s.bg(token("console.overlay")))
                        .tooltip("Close pane")
                        .child(app_icon(IconName::Close, 13.))
                        .on_event({
                            let pane_id = pane_id.clone();
                            let on_close_pane = on_close_pane.clone();
                            move |cx| {
                                if cx.phase == EventPhase::Capture {
                                    return;
                                }
                                if matches!(
                                    cx.event,
                                    InputEvent::PointerUp {
                                        button: PointerButton::Primary,
                                        ..
                                    }
                                ) {
                                    cx.stop_propagation();
                                    on_close_pane(&pane_id);
                                }
                            }
                        }),
                );
            }

            bar
        })
    }
}

// ---------------------------------------------------------------------------
// Pane tree renderer (GPUI `workspace/pane.rs`)
// ---------------------------------------------------------------------------

/// Renders the content area for a leaf's active tab. The app shell supplies
/// this (chat transcript + composer today); file/terminal/diff views can be
/// added here later, matching the desktop app's `WorkspaceContent`.
pub type ContentRenderer = Rc<dyn Fn(&str, Option<&WorkspaceTabConfig>) -> View>;

/// What one pane's renderer needs beyond the tree: every callback the GPUI
/// version threaded through `render_node`, with the window/app tail dropped
/// (zgx callbacks mutate app state directly).
#[derive(Clone)]
pub(crate) struct PaneHandlers {
    render_content: ContentRenderer,
    on_select_tab: Rc<dyn Fn(&str, &str)>,
    on_close_tab: Rc<dyn Fn(&str, &str)>,
    on_drop_tab: Rc<dyn Fn(&str, WorkspaceDrag, WorkspaceDropAction)>,
    on_close_pane: Rc<dyn Fn(&str)>,
    on_focus_pane: Rc<dyn Fn(&str)>,
    on_resize_split: Option<Rc<dyn Fn(&str, SplitDirection, f32, f32)>>,
}

/// The whole workspace: tree + which pane currently holds focus.
pub struct WorkspacePane {
    pub root: WorkspaceNode,
    pub active_pane_id: Option<String>,
    render_content: ContentRenderer,
    on_select_tab: Rc<dyn Fn(&str, &str)>,
    on_close_tab: Rc<dyn Fn(&str, &str)>,
    on_drop_tab: Rc<dyn Fn(&str, WorkspaceDrag, WorkspaceDropAction)>,
    on_close_pane: Rc<dyn Fn(&str)>,
    on_focus_pane: Rc<dyn Fn(&str)>,
    new_tab_menu: Option<NewTabMenuProvider>,
    on_tab_menu: Option<TabMenuHandler>,
    /// The pane filling the workspace; every other pane is not drawn.
    zoomed_pane: Option<String>,
    dirty_paths: HashSet<String>,
    /// The pane just created by opening a tab in a new split. The GPUI
    /// renderer plays a grow-in animation on it; the zgx port does not yet.
    #[allow(dead_code)]
    new_pane: Option<String>,
    on_resize_split: Option<Rc<dyn Fn(&str, SplitDirection, f32, f32)>>,
}

impl WorkspacePane {
    pub fn new(
        root: WorkspaceNode,
        active_pane_id: Option<String>,
        render_content: ContentRenderer,
        on_select_tab: impl Fn(&str, &str) + 'static,
        on_close_tab: impl Fn(&str, &str) + 'static,
        on_drop_tab: impl Fn(&str, WorkspaceDrag, WorkspaceDropAction) + 'static,
        on_close_pane: impl Fn(&str) + 'static,
        on_focus_pane: impl Fn(&str) + 'static,
    ) -> Self {
        Self {
            root,
            active_pane_id,
            render_content,
            on_select_tab: Rc::new(on_select_tab),
            on_close_tab: Rc::new(on_close_tab),
            on_drop_tab: Rc::new(on_drop_tab),
            on_close_pane: Rc::new(on_close_pane),
            on_focus_pane: Rc::new(on_focus_pane),
            new_tab_menu: None,
            on_tab_menu: None,
            zoomed_pane: None,
            dirty_paths: HashSet::new(),
            new_pane: None,
            on_resize_split: None,
        }
    }

    /// Animate the split that holds `pane_id`, which was created this frame.
    /// Kept for API parity; the zgx port does not play the animation yet.
    pub fn with_new_pane(mut self, pane_id: Option<String>) -> Self {
        self.new_pane = pane_id;
        self
    }

    /// The entries for each leaf pane's `+` dropdown, keyed by pane id.
    pub fn with_new_tab_menu(
        mut self,
        provider: impl Fn(&str) -> Option<Vec<(String, MenuAction)>> + 'static,
    ) -> Self {
        self.new_tab_menu = Some(Rc::new(provider));
        self
    }

    /// Draw only `pane_id`, filling the workspace. The other panes stay in the
    /// tree, so leaving zoom restores them as they were.
    pub fn with_zoomed_pane(mut self, pane_id: Option<String>) -> Self {
        self.zoomed_pane = pane_id;
        self
    }

    /// The right-click menu on every tab (zoom, split right / left, move to
    /// center), and double-click to zoom.
    pub fn with_tab_menu(
        mut self,
        handler: impl Fn(&str, &str, WorkspaceTabMenuAction) + 'static,
    ) -> Self {
        self.on_tab_menu = Some(Rc::new(handler));
        self
    }

    /// Supply the dirty file paths for the tab strip's modified dot.
    pub fn with_dirty_paths(mut self, dirty_paths: HashSet<String>) -> Self {
        self.dirty_paths = dirty_paths;
        self
    }

    /// Report split-divider drags: (split id, direction, pointer x, pointer y)
    /// in window points, as the GPUI renderer reported the mouse-down
    /// position. The caller tracks the drag and rewrites `resize_split`.
    pub fn with_resize_split(
        mut self,
        on_resize_split: impl Fn(&str, SplitDirection, f32, f32) + 'static,
    ) -> Self {
        self.on_resize_split = Some(Rc::new(on_resize_split));
        self
    }

    fn handlers(&self) -> PaneHandlers {
        PaneHandlers {
            render_content: self.render_content.clone(),
            on_select_tab: self.on_select_tab.clone(),
            on_close_tab: self.on_close_tab.clone(),
            on_drop_tab: self.on_drop_tab.clone(),
            on_close_pane: self.on_close_pane.clone(),
            on_focus_pane: self.on_focus_pane.clone(),
            on_resize_split: self.on_resize_split.clone(),
        }
    }

    /// Build the workspace view. A `component`, so it owns the drag state the
    /// tab strips and drop-zone overlays share.
    pub fn render(self) -> View {
        component(move |cx| {
            let dragging = cx.state(false);
            let can_close_pane = self.root.leaves().len() > 1;
            let tab_menu = self.on_tab_menu.clone().map(|handler| {
                (
                    handler,
                    chat_pane_id(&self.root),
                    self.root.leaves().len() > 1,
                    self.zoomed_pane.clone(),
                )
            });
            let drawn = self
                .zoomed_pane
                .as_deref()
                .and_then(|id| {
                    self.root
                        .leaves()
                        .into_iter()
                        .find(|leaf| leaf.id == id)
                        .cloned()
                })
                .filter(|_| self.root.leaves().len() > 1)
                .map(WorkspaceNode::Leaf);
            let handlers = self.handlers();
            render_node(
                drawn.as_ref().unwrap_or(&self.root),
                self.active_pane_id.as_deref(),
                &handlers,
                tab_menu.as_ref().map(|(handler, chat_pane_id, _, _)| {
                    (handler.clone(), chat_pane_id.clone())
                }).as_ref(),
                (can_close_pane, can_close_pane),
                self.zoomed_pane.as_deref(),
                &self.dirty_paths,
                &self.new_tab_menu,
                &self.on_resize_split,
                dragging,
            )
        })
    }
}

/// One drop zone of a leaf's overlay: a fifth of the pane's area that lights
/// up while a tab drag rests on it and takes the drop. `hover` drives the
/// highlight; `on_drop_when` rechecks acceptance at the drop itself.
fn drop_zone(
    target_pane_id: &str,
    action: WorkspaceDropAction,
    on_drop_tab: &Rc<dyn Fn(&str, WorkspaceDrag, WorkspaceDropAction)>,
    hover: Signal<bool>,
    dragging: Signal<bool>,
) -> View {
    let on_drop = on_drop_tab.clone();
    let target = target_pane_id.to_string();
    div()
        .grow()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .opacity(0.)
        .on_drop_when(
            {
                let action = action;
                move |drag: &WorkspaceDrag| drop_zone_accepts(action, drag)
            },
            {
                let hover = hover.clone();
                move |drag, cx| {
                    hover.set(false);
                if drag.is_cancelled() {
                    return;
                }
                cx.prevent_default();
                cx.stop_propagation();
                on_drop(&target, drag.clone(), action);
                }
            },
        )
        .on_event({
            // Light up while an accepted drag rests here; the acceptance
            // mirrors `on_drop_when`'s, rechecked at the drop.
            let hover = hover.clone();
            move |cx| {
            let InputEvent::Drag(event) = cx.event.clone() else {
                return;
            };
            if cx.phase == EventPhase::Capture {
                return;
            }
            if !event
                .payload
                .downcast_ref::<WorkspaceDrag>()
                .is_some_and(|drag| drop_zone_accepts(action, drag))
            {
                return;
            }
            match event.phase {
                DragPhase::Over => {
                    hover.set(true);
                }
                DragPhase::Leave | DragPhase::Drop => {
                    hover.set(false);
                }
                _ => {}
            }
            }
        })
        .reactive_style(move || {
            if hover.get() && dragging.get() {
                Styles::new()
                    .opacity(1.)
                    .bg(token("console.overlay"))
                    .border(2.)
                    .border_color(token("console.accent"))
            } else {
                Styles::new().opacity(0.)
            }
        })
        .child(
            div()
                .px(12.)
                .py(8.)
                .rounded(6.)
                .bg(token("console.surface"))
                .border(1.)
                .border_color(token("console.accent"))
                .text_size(12.)
                .text_color(token("console.text"))
                .child(action.label()),
        )
}

/// The five-zone drop overlay for one leaf, shown only while a tab drag is in
/// flight: top/bottom stack rows (terminals only) and the middle row splits
/// left, adds a tab, or splits right.
fn drop_overlay(
    pane_id: &str,
    on_drop_tab: &Rc<dyn Fn(&str, WorkspaceDrag, WorkspaceDropAction)>,
    dragging: Signal<bool>,
    cx: &mut Context,
) -> View {
    let zone = |action| {
        let hover = cx.state(false);
        drop_zone(pane_id, action, on_drop_tab, hover, dragging.clone())
    };
    column()
        .id(format!("workspace-drop-overlay-{pane_id}"))
        .absolute()
        .top(0.)
        .right(0.)
        .bottom(0.)
        .left(0.)
        .flex()
        .flex_col()
        .child(zone(WorkspaceDropAction::SplitTop))
        .child(
            div()
                .grow()
                .w_full()
                .min_h(0.)
                .flex()
                .child(zone(WorkspaceDropAction::SplitLeft))
                .child(zone(WorkspaceDropAction::AddTab))
                .child(zone(WorkspaceDropAction::SplitRight)),
        )
        .child(zone(WorkspaceDropAction::SplitBottom))
}

/// Render one leaf pane: the tab strip, the active tab's content, and (while
/// a tab drag is in flight) the five drop zones.
#[allow(clippy::too_many_arguments)]
fn render_leaf(
    leaf: &LeafPaneNode,
    is_focused: bool,
    handlers: &PaneHandlers,
    tab_menu: Option<&(TabMenuHandler, Option<String>)>,
    can_zoom: bool,
    can_close_pane: bool,
    zoomed_pane: Option<&str>,
    dirty_paths: &HashSet<String>,
    new_tab_menu: &Option<NewTabMenuProvider>,
    dragging: Signal<bool>,
) -> View {
    let active_tab = leaf
        .active_tab_id
        .as_deref()
        .and_then(|id| leaf.tabs.iter().find(|tab| tab.id() == id));
    let pane_id = leaf.id.clone();

    let mut bar = WorkspaceTabBar::new(
        leaf.clone(),
        is_focused,
        {
            let on_select = handlers.on_select_tab.clone();
            move |pane_id, tab_id| on_select(pane_id, tab_id)
        },
        {
            let on_close = handlers.on_close_tab.clone();
            move |pane_id, tab_id| on_close(pane_id, tab_id)
        },
        can_close_pane,
        {
            let on_close_pane = handlers.on_close_pane.clone();
            move |pane_id| on_close_pane(pane_id)
        },
        dragging.clone(),
    );
    bar = bar.with_dirty_paths(dirty_paths.clone());
    bar = bar.with_new_tab_menu(new_tab_menu.clone());
    if let Some((handler, chat_pane_id)) = tab_menu {
        bar = bar.with_tab_menu(
            Some(handler.clone()),
            chat_pane_id.clone(),
            can_zoom,
            zoomed_pane == Some(leaf.id.as_str()),
        );
    }

    let content = (handlers.render_content)(leaf.id.as_str(), active_tab);

    let bar = bar.render();

    let pane_content = div()
        .id(format!("workspace-pane-content-{pane_id}"))
        .grow()
        .min_h(0.)
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(content);

    let mut pane = div()
        .id(format!("workspace-pane-{pane_id}"))
        .grow()
        .min_w(0.)
        .min_h(0.)
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_event({
            // Focus the pane on any press inside it.
            let pane_id = pane_id.clone();
            let on_focus = handlers.on_focus_pane.clone();
            move |cx| {
                if cx.phase == EventPhase::Capture {
                    return;
                }
                if matches!(
                    cx.event,
                    InputEvent::PointerDown {
                        button: PointerButton::Primary,
                        ..
                    }
                ) {
                    on_focus(&pane_id);
                }
            }
        })
        // Dim inactive panes so the focused pane reads clearly.
        .when(!is_focused, |el| el.opacity(0.92))
        .child(bar)
        .child(pane_content);

    // Five drop zones, mounted only while a tab drag is in flight so their
    // hitboxes never stand between the pointer and the pane's content.
    let on_drop = handlers.on_drop_tab.clone();
    let dragging_watch = dragging.clone();
    pane = pane.child_when(
        move || dragging_watch.get().then_some(()),
        move |(), cx| {
            let on_drop = on_drop.clone();
            drop_overlay(&pane_id, &on_drop, dragging.clone(), cx)
        },
    );

    pane
}

/// Render the workspace tree: a leaf pane, or a split of two children with a
/// draggable divider between them.
#[allow(clippy::too_many_arguments)]
fn render_node(
    node: &WorkspaceNode,
    active_pane_id: Option<&str>,
    handlers: &PaneHandlers,
    tab_menu: Option<&(TabMenuHandler, Option<String>)>,
    (can_close_pane, can_zoom): (bool, bool),
    zoomed_pane: Option<&str>,
    dirty_paths: &HashSet<String>,
    new_tab_menu: &Option<NewTabMenuProvider>,
    on_resize_split: &Option<Rc<dyn Fn(&str, SplitDirection, f32, f32)>>,
    dragging: Signal<bool>,
) -> View {
    match node {
        WorkspaceNode::Leaf(leaf) => render_leaf(
            leaf,
            active_pane_id == Some(leaf.id.as_str()),
            handlers,
            tab_menu,
            can_zoom,
            can_close_pane,
            zoomed_pane,
            dirty_paths,
            new_tab_menu,
            dragging,
        ),
        WorkspaceNode::Split(split) => {
            let is_horizontal = matches!(split.direction, SplitDirection::Horizontal);
            let size_0 = split.sizes[0].clamp(5.0, 95.0);
            let size_1 = split.sizes[1].clamp(5.0, 95.0);

            div()
                .id(format!("workspace-split-{}", split.id))
                .grow()
                .min_w(0.)
                .min_h(0.)
                .flex()
                .when(is_horizontal, |el| el.flex_row())
                .when(!is_horizontal, |el| el.flex_col())
                .child(
                    div()
                        .min_w(0.)
                        .min_h(0.)
                        .flex_grow(size_0)
                        .flex_shrink(1.)
                        .flex_basis(zgx::layout::Length::Percent(size_0 / 100.))
                        .flex()
                        .flex_col()
                        .child(render_node(
                            &split.children[0],
                            active_pane_id,
                            handlers,
                            tab_menu,
                            (can_close_pane, can_zoom),
                            zoomed_pane,
                            dirty_paths,
                            new_tab_menu,
                            on_resize_split,
                            dragging.clone(),
                        )),
                )
                // Divider between panes: a 6pt strip with a 1pt rule, dragged
                // to resize by reporting pointer positions to the app.
                .child(
                    div()
                        .id(format!("workspace-divider-{}", split.id))
                        .shrink_0()
                        .when(is_horizontal, |el| {
                            el.w(6.)
                                .mx(-2.)
                                .h_full()
                                .cursor(Cursor::ColResize)
                        })
                        .when(!is_horizontal, |el| {
                            el.h(6.)
                                .my(-2.)
                                .w_full()
                                .cursor(Cursor::RowResize)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .when(is_horizontal, |el| el.w(1.).h_full())
                                .when(!is_horizontal, |el| el.h(1.).w_full())
                                .bg(token("console.border")),
                        )
                        .hover(|s| s.bg(token("console.overlay_strong")))
                        .when_some(
                            on_resize_split.clone(),
                            |el, on_resize| {
                                let split_id = split.id.clone();
                                let direction = split.direction;
                                let pressed: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
                                let down = pressed.clone();
                                let move_drag = pressed.clone();
                                let up = pressed.clone();
                                el.on_event(move |cx| {
                                    if cx.phase == EventPhase::Capture {
                                        return;
                                    }
                                    match &cx.event {
                                        InputEvent::PointerDown {
                                            button: PointerButton::Primary,
                                            ..
                                        } => {
                                            *down.borrow_mut() = true;
                                            cx.capture_pointer();
                                            cx.stop_propagation();
                                        }
                                        InputEvent::PointerMove { x, y } => {
                                            if *move_drag.borrow() {
                                                on_resize(&split_id, direction, *x, *y);
                                            }
                                        }
                                        InputEvent::PointerUp { .. }
                                        | InputEvent::PointerCancel => {
                                            *up.borrow_mut() = false;
                                        }
                                        _ => {}
                                    }
                                })
                            },
                        ),
                )
                .child(
                    div()
                        .min_w(0.)
                        .min_h(0.)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .flex_grow(size_1)
                        .flex_shrink(1.)
                        .flex_basis(zgx::layout::Length::Percent(size_1 / 100.))
                        .child(render_node(
                            &split.children[1],
                            active_pane_id,
                            handlers,
                            tab_menu,
                            (can_close_pane, can_zoom),
                            zoomed_pane,
                            dirty_paths,
                            new_tab_menu,
                            on_resize_split,
                            dragging,
                        )),
                )
        }
    }
}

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
