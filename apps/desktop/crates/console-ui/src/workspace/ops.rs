//! Pure operations on the workspace pane tree — the Rust equivalent of the
//! desktop app's `useWorkspaceStore` actions. They take and return the tree so
//! the app state stays a plain owner; UI callbacks call these and notify.

use console_core::{LeafPaneNode, SplitDirection, WorkspaceNode, WorkspaceTabConfig, split_node};
use std::collections::HashMap;

/// The desks the app knows about, keyed by workspace key.
pub type DeskMap = HashMap<Option<String>, WorkspaceNode>;

/// Move from one desk to another.
///
/// The desk being left is parked under its key, whole — its split, its tabs,
/// everything — and the desk being entered comes back exactly as it was left.
/// A desk that has never been visited starts empty, with a pane of its own so
/// its state never shares with another desk's.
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

/// Whether a pull request detail is the active tab of some pane, so its
/// composer chip can step aside while that pull request is on screen.
pub fn pull_request_visible(root: &WorkspaceNode, owner: &str, repo: &str, number: u32) -> bool {
    root.leaves().into_iter().any(|leaf| {
        leaf.tabs.iter().any(|tab| {
            matches!(
                tab,
                WorkspaceTabConfig::PullRequest {
                    owner: tab_owner,
                    repo: tab_repo,
                    number: tab_number,
                    ..
                } if tab_owner.eq_ignore_ascii_case(owner)
                    && tab_repo.eq_ignore_ascii_case(repo)
                    && *tab_number == number
            ) && leaf.active_tab_id.as_deref() == Some(tab.id().as_str())
        })
    })
}

/// Focus a tab wherever it lives in the workspace. Returns its pane id when
/// found, so callers can activate that pane instead of opening a duplicate.
pub fn focus_tab(
    root: &mut WorkspaceNode,
    tab_id: &str,
    last_active_at_ms: Option<i64>,
) -> Option<String> {
    let pane_id = root
        .leaves()
        .into_iter()
        .find(|leaf| leaf.tabs.iter().any(|tab| tab.id() == tab_id))?
        .id
        .clone();
    let leaf = root.leaf_mut(&pane_id)?;
    if let Some(tab) = leaf.tabs.iter_mut().find(|tab| tab.id() == tab_id) {
        tab.set_last_active_at_ms(last_active_at_ms);
    }
    leaf.active_tab_id = Some(tab_id.to_string());
    Some(pane_id)
}

/// Open a tab in the given pane (creating the pane when needed). If the tab
/// is already open there, it is only activated.
pub fn open_tab(root: &mut WorkspaceNode, pane_id: &str, tab: console_core::WorkspaceTabConfig) {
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
pub fn open_tab_in_background(
    root: &mut WorkspaceNode,
    pane_id: &str,
    tab: console_core::WorkspaceTabConfig,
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
pub fn replace_or_open_tab(
    root: &mut WorkspaceNode,
    pane_id: &str,
    replace_tab_id: Option<&str>,
    new_tab: console_core::WorkspaceTabConfig,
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
pub fn is_workspace_empty(root: &WorkspaceNode) -> bool {
    root.leaves().iter().all(|leaf| leaf.tabs.is_empty())
}

/// Remove a pane and collapse its parent split into the remaining sibling.
/// The final pane is never removed, so the workspace always has a host for a
/// new chat.
/// The pane currently zoomed, if any. Zoom only means something when there are
/// other panes to hide, so a lone pane is never reported as zoomed.
pub fn zoomed_leaf<'a>(
    root: &'a WorkspaceNode,
    zoomed: &std::collections::HashSet<String>,
) -> Option<&'a LeafPaneNode> {
    let leaves = root.leaves();
    if leaves.len() < 2 {
        return None;
    }
    leaves.into_iter().find(|leaf| zoomed.contains(&leaf.id))
}

/// The pane holding the workspace's chat: the "center" a tab can be moved to.
/// When several panes hold a chat tab, the most recently used one wins.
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
pub fn select_tab(root: &mut WorkspaceNode, pane_id: &str, tab_id: &str) {
    if let Some(leaf) = root.leaf_mut(pane_id)
        && leaf.tabs.iter().any(|t| t.id() == tab_id)
    {
        leaf.active_tab_id = Some(tab_id.to_string());
    }
}

/// Update the stored project of every tab with `tab_id` across the tree.
/// Keeps open tabs in step when a tab's folder is changed.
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
pub fn retain_non_settings_tabs(root: &mut WorkspaceNode) {
    let mut to_close: Vec<(String, String)> = Vec::new();
    for leaf in root.leaves() {
        for tab in &leaf.tabs {
            if matches!(tab, console_core::WorkspaceTabConfig::Settings { .. }) {
                to_close.push((leaf.id.clone(), tab.id()));
            }
        }
    }
    for (pane_id, tab_id) in to_close {
        let _ = close_tab(root, &pane_id, &tab_id);
    }
}

/// Find a tab by id anywhere in the tree.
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
pub fn browser_ids(root: &WorkspaceNode) -> Vec<String> {
    root.leaves()
        .iter()
        .flat_map(|leaf| leaf.tabs.iter())
        .filter_map(|tab| match tab {
            console_core::WorkspaceTabConfig::Browser { browser_id, .. } => {
                Some(browser_id.clone())
            }
            // Artifact tabs own a browser view keyed by their stable id.
            console_core::WorkspaceTabConfig::Artifact { .. } => Some(tab.id()),
            _ => None,
        })
        .collect()
}

/// File paths backing every file/diff tab in the tree. Used to evict cached
/// file contents and viewer state for tabs that are no longer open anywhere.
pub fn open_file_paths(root: &WorkspaceNode) -> Vec<String> {
    let mut out = Vec::new();
    for leaf in root.leaves() {
        for tab in &leaf.tabs {
            match tab {
                WorkspaceTabConfig::File { path, .. } | WorkspaceTabConfig::Diff { path, .. } => {
                    out.push(path.clone())
                }
                WorkspaceTabConfig::Chat { .. }
                | WorkspaceTabConfig::Terminal { .. }
                | WorkspaceTabConfig::Browser { .. }
                | WorkspaceTabConfig::Artifact { .. }
                | WorkspaceTabConfig::ChangesReview { .. }
                | WorkspaceTabConfig::FileTree { .. }
                | WorkspaceTabConfig::Device { .. }
                | WorkspaceTabConfig::Computer { .. }
                | WorkspaceTabConfig::AgentBrowser { .. }
                | WorkspaceTabConfig::PullRequest { .. }
                | WorkspaceTabConfig::Settings { .. } => {}
            }
        }
    }
    out
}

/// Rename every tab whose id matches `predicate` across the whole tree.
/// Used to keep open chat tabs in step with the session's title.
pub fn rename_tabs(
    root: &mut WorkspaceNode,
    predicate: impl Fn(&console_core::WorkspaceTabConfig) -> bool,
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
pub fn sync_chat_provider(
    root: &mut WorkspaceNode,
    predicate: impl Fn(&console_core::WorkspaceTabConfig) -> bool,
    provider: String,
) {
    for leaf in root.leaves_mut() {
        for tab in &mut leaf.tabs {
            if predicate(tab)
                && let console_core::WorkspaceTabConfig::Chat { provider: p, .. } = tab
            {
                *p = Some(provider.clone());
            }
        }
    }
}

/// Close every tab whose id matches `predicate` across the whole tree,
/// fixing up active ids as it goes.
pub fn close_matching_tabs(
    root: &mut WorkspaceNode,
    predicate: impl Fn(&console_core::WorkspaceTabConfig) -> bool,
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
            WorkspaceNode::Split(split) => {
                inject(
                    &mut split.children[0],
                    pane_id,
                    split_id,
                    direction,
                    new_leaf.clone(),
                ) || inject(
                    &mut split.children[1],
                    pane_id,
                    split_id,
                    direction,
                    new_leaf,
                )
            }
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
            WorkspaceNode::Split(split) => {
                inject(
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
                )
            }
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
