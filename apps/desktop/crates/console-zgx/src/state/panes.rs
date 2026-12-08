//! Plain workspace pane-tree state, ported from the GPUI desktop's
//! `state/workspace_panes`, `workspace_context` and `layout` modules.
//! All tree edits operate on `console_core::WorkspaceNode`; no view or
//! focus state lives here.

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use console_core::{
    LeafPaneNode, ProjectInfo, ServerStatus, SessionListItem, SplitDirection, WorkspaceNode,
    WorkspaceTabConfig, desk_leaf_id, split_node,
};

use super::layout::{SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH};

pub const MAIN_PANE: &str = "pane-main";

pub type DeskMap = HashMap<Option<String>, WorkspaceNode>;

/// One workspace as read from persistence.
#[derive(Clone, Debug)]
pub struct RestoredDesk {
    pub key: Option<String>,
    pub root: WorkspaceNode,
    pub active_pane_id: Option<String>,
}

/// An invalid saved width falls back to the default, otherwise it is clamped
/// to the drag limits.
pub fn clamp_sidebar_width(width: f32) -> f32 {
    if width.is_finite() && width > 0.0 {
        width.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
    } else {
        super::layout::SIDEBAR_DEFAULT_WIDTH
    }
}

/// Milliseconds used to stamp tab recency.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// Pane-tree and desk selection state. UI-only per-pane entities are owned by
/// the shell; this struct owns the layout, focus ids and zoom set.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneState {
    pub root: WorkspaceNode,
    pub desks: DeskMap,
    pub selected_key: Option<String>,
    pub active_panes: HashMap<Option<String>, String>,
    pub active_pane_id: Option<String>,
    pub zoomed: HashSet<String>,
    pub known_panes: HashSet<String>,
    pub sidebar_visible: bool,
    pub sidebar_width: f32,
    pub sidebar_resize_start: Option<(f32, f32)>,
}

impl PaneState {
    /// A fresh workspace for `key`, with the desk's own pane id so state never
    /// bleeds between desks.
    pub fn new(key: Option<String>, sidebar_width: f32) -> Self {
        let root = WorkspaceNode::leaf(desk_leaf_id(&key));
        let pane_id = root.first_leaf().map(|leaf| leaf.id.clone());
        let known_panes = root.leaves().iter().map(|leaf| leaf.id.clone()).collect();
        Self {
            root,
            desks: HashMap::new(),
            selected_key: key.clone(),
            active_panes: pane_id.iter().map(|id| (key.clone(), id.clone())).collect(),
            active_pane_id: pane_id,
            zoomed: HashSet::new(),
            known_panes,
            sidebar_visible: true,
            sidebar_width: clamp_sidebar_width(sidebar_width),
            sidebar_resize_start: None,
        }
    }

    /// Restore saved desks, dropping foreign and legacy Settings tabs and
    /// namespacing old pane ids under their desk key.
    pub fn restored(
        desks: Vec<RestoredDesk>,
        selected_key: Option<String>,
        sidebar_width: f32,
    ) -> Self {
        let mut state = Self::new(selected_key.clone(), sidebar_width);
        for desk in desks {
            let mut root = desk.root;
            retain_project_tabs(&mut root, &desk.key);
            retain_non_settings_tabs(&mut root);
            let renames = console_core::namespace_pane_ids(&mut root, &desk.key);
            let active = desk.active_pane_id.map(|old| {
                renames
                    .iter()
                    .find(|(previous, _)| previous == &old)
                    .map(|(_, next)| next.clone())
                    .unwrap_or(old)
            });
            if let Some(pane_id) = active
                && root.leaves().iter().any(|leaf| leaf.id == pane_id)
            {
                state.active_panes.insert(desk.key.clone(), pane_id);
            }
            state.desks.insert(desk.key, root);
        }
        state.root = state
            .desks
            .get(&selected_key)
            .cloned()
            .unwrap_or_else(|| WorkspaceNode::leaf(desk_leaf_id(&selected_key)));
        state.reindex_panes();
        state.restore_active_pane();
        state
    }

    fn reindex_panes(&mut self) {
        self.known_panes = self
            .root
            .leaves()
            .iter()
            .map(|leaf| leaf.id.clone())
            .collect();
        self.zoomed.retain(|id| self.known_panes.contains(id));
    }

    /// Restore the remembered split focus of the current desk, else its first
    /// pane. Called after a desk switch or layout restore.
    pub fn restore_active_pane(&mut self) -> Option<String> {
        let id = self
            .active_panes
            .get(&self.selected_key)
            .cloned()
            .filter(|id| self.root.leaves().iter().any(|leaf| leaf.id == *id))
            .or_else(|| self.root.first_leaf().map(|leaf| leaf.id.clone()));
        self.active_pane_id = id.clone();
        id
    }

    pub fn remember_active_pane(&mut self) {
        if let Some(id) = &self.active_pane_id {
            self.active_panes
                .insert(self.selected_key.clone(), id.clone());
        }
    }

    /// Park the current desk whole and bring another one back exactly as left.
    pub fn switch_desk(&mut self, next: Option<String>) {
        if next == self.selected_key {
            return;
        }
        self.remember_active_pane();
        self.desks
            .insert(self.selected_key.clone(), self.root.clone());
        self.root = self
            .desks
            .get(&next)
            .cloned()
            .unwrap_or_else(|| WorkspaceNode::leaf(desk_leaf_id(&next)));
        self.selected_key = next;
        self.reindex_panes();
        self.restore_active_pane();
    }

    pub fn leaf(&self, pane_id: &str) -> Option<&LeafPaneNode> {
        self.root.find_leaf(pane_id)
    }

    pub fn active_leaf(&mut self) -> &mut LeafPaneNode {
        active_leaf(&mut self.root, self.active_pane_id.as_deref())
    }

    pub fn focus_pane(&mut self, pane_id: &str) -> bool {
        if self.root.find_leaf(pane_id).is_none() {
            return false;
        }
        self.active_pane_id = Some(pane_id.to_string());
        self.remember_active_pane();
        true
    }

    pub fn active_session_for_pane(&self, pane_id: &str) -> Option<String> {
        active_session_for_leaf(self.root.find_leaf(pane_id)?)
    }

    pub fn active_tab_id(&self) -> Option<String> {
        let pane_id = self.active_pane_id.as_deref()?;
        self.leaf(pane_id)?.active_tab_id.clone()
    }

    /// The pane and session of the desk's chat, most recently used first.
    pub fn workspace_chat(&self) -> Option<(String, String)> {
        chat_pane(&self.root)
    }

    pub fn visible_chat_pane(&self, selected_session_id: Option<&str>) -> Option<String> {
        let session_id = selected_session_id?;
        let tab_id = format!("chat:{session_id}");
        self.root
            .leaves()
            .into_iter()
            .find(|leaf| {
                leaf.active_tab_id.as_deref() == Some(tab_id.as_str())
                    || leaf.tabs.iter().any(|tab| {
                        matches!(tab, WorkspaceTabConfig::Chat { session_id: id, .. } if id.as_str() == session_id)
                    })
            })
            .map(|leaf| leaf.id.clone())
    }

    /// Pane that holds the selected chat, whether or not its tab is in front.
    pub fn chat_pane_for_session(&self, session_id: &str) -> Option<String> {
        let tab_id = format!("chat:{session_id}");
        self.root.leaves().iter().find_map(|leaf| {
            leaf.tabs
                .iter()
                .any(|tab| tab.id() == tab_id)
                .then(|| leaf.id.clone())
        })
    }

    /// Pane for secondary tabs: the other side of the chat, creating a split
    /// only when a tab is about to be opened there.
    pub fn target_subtab_pane_id(&mut self) -> String {
        self.unzoom();
        let chat_pane = self.workspace_chat().map(|(pane, _)| pane);
        if let Some(chat_pane) = chat_pane {
            let existing = self
                .root
                .leaves()
                .iter()
                .find(|leaf| leaf.id != chat_pane)
                .map(|leaf| leaf.id.clone());
            if let Some(pane) = existing {
                return pane;
            }
            if let Some(pane) = split_pane(&mut self.root, &chat_pane, SplitDirection::Horizontal) {
                self.known_panes.insert(pane.clone());
                return pane;
            }
            return chat_pane;
        }
        self.active_pane_id
            .clone()
            .unwrap_or_else(|| MAIN_PANE.to_string())
    }

    pub fn open_tab(
        &mut self,
        pane_id: &str,
        tab: WorkspaceTabConfig,
        now_ms: i64,
    ) -> Option<String> {
        self.unzoom();
        let pane = active_leaf(&mut self.root, Some(pane_id));
        let id = open_tab_at(pane, tab, now_ms);
        self.known_panes.insert(pane.id.clone());
        self.active_pane_id = Some(pane.id.clone());
        self.remember_active_pane();
        Some(id)
    }

    /// Open a chat tab in its pane without duplicating an already open one.
    pub fn open_chat_tab(
        &mut self,
        session_id: &str,
        tab: WorkspaceTabConfig,
        now_ms: i64,
    ) -> Option<String> {
        if let Some(pane) = self.chat_pane_for_session(session_id) {
            self.select_tab(&pane, &format!("chat:{session_id}"), now_ms);
            return Some(pane);
        }
        let pane_id = self
            .active_pane_id
            .clone()
            .unwrap_or_else(|| MAIN_PANE.to_string());
        self.open_tab(&pane_id, tab, now_ms)
    }

    /// Activate a tab, refreshing its recency timestamp so a tab palette can
    /// sort by last use.
    pub fn select_tab(&mut self, pane_id: &str, tab_id: &str, now_ms: i64) -> bool {
        self.focus_pane(pane_id);
        select_tab(&mut self.root, pane_id, tab_id, now_ms)
    }

    pub fn select_tab_by_index(&mut self, index: usize, now_ms: i64) -> Option<String> {
        let pane_id = self.active_pane_id.clone()?;
        let tab_id = self.leaf(&pane_id)?.tabs.get(index)?.id();
        self.select_tab(&pane_id, &tab_id, now_ms).then_some(tab_id)
    }

    pub fn close_tab(
        &mut self,
        pane_id: &str,
        tab_id: &str,
    ) -> Option<(WorkspaceTabConfig, Option<String>)> {
        let closed = find_tab(&self.root, tab_id);
        let active = close_tab(&mut self.root, pane_id, tab_id);
        for desk in self.desks.values_mut() {
            close_matching_tabs(desk, |tab| tab.id() == tab_id);
        }
        closed.map(|tab| (tab, active))
    }

    pub fn close_session_tabs(&mut self, session_id: &str) -> Vec<WorkspaceTabConfig> {
        let tab_id = format!("chat:{session_id}");
        let mut closed = Vec::new();
        for pane_id in self
            .root
            .leaves()
            .iter()
            .map(|leaf| leaf.id.clone())
            .collect::<Vec<_>>()
        {
            if let Some((tab, _)) = self.close_tab(&pane_id, &tab_id) {
                closed.push(tab);
            }
        }
        for desk in self.desks.values_mut() {
            close_matching_tabs(desk, |tab| tab.id() == tab_id);
        }
        self.restore_active_pane();
        closed
    }

    pub fn close_matching_tabs(
        &mut self,
        predicate: impl Fn(&WorkspaceTabConfig) -> bool,
    ) -> Vec<WorkspaceTabConfig> {
        let closed: Vec<_> = self
            .root
            .leaves()
            .iter()
            .flat_map(|leaf| leaf.tabs.iter())
            .filter(|tab| predicate(tab))
            .cloned()
            .collect();
        close_matching_tabs(&mut self.root, predicate);
        for desk in self.desks.values_mut() {
            close_matching_tabs(desk, |tab| closed.iter().any(|old| old.id() == tab.id()));
        }
        closed
    }

    /// Remove a pane and drop its per-pane state. The last pane is kept.
    pub fn close_pane(&mut self, pane_id: &str) -> Option<Vec<WorkspaceTabConfig>> {
        let removed = self.leaf(pane_id)?.tabs.clone();
        if !close_pane(&mut self.root, pane_id) {
            return None;
        }
        self.known_panes.remove(pane_id);
        self.zoomed.remove(pane_id);
        if self.active_pane_id.as_deref() == Some(pane_id) {
            self.restore_active_pane();
        }
        Some(removed)
    }

    pub fn collapse_emptied_source_pane(&mut self, pane_id: &str) -> bool {
        let emptied = self.leaf(pane_id).is_some_and(|leaf| leaf.tabs.is_empty());
        emptied && self.close_pane(pane_id).is_some()
    }

    pub fn move_tab_to_pane(
        &mut self,
        target_pane_id: &str,
        source_pane_id: Option<&str>,
        tab: WorkspaceTabConfig,
    ) -> Option<String> {
        self.unzoom();
        let target = move_tab_to_pane(&mut self.root, source_pane_id, target_pane_id, tab)?;
        if let Some(source) = source_pane_id
            && source != target
        {
            self.collapse_emptied_source_pane(source);
        }
        self.known_panes = self
            .root
            .leaves()
            .iter()
            .map(|leaf| leaf.id.clone())
            .collect();
        self.active_pane_id = Some(target.clone());
        self.remember_active_pane();
        Some(target)
    }

    pub fn move_tab_to_split(
        &mut self,
        target_pane_id: &str,
        source_pane_id: Option<&str>,
        tab: WorkspaceTabConfig,
        direction: SplitDirection,
        insert_first: bool,
    ) -> Option<String> {
        self.unzoom();
        let new_pane = move_tab_to_split(
            &mut self.root,
            source_pane_id,
            target_pane_id,
            tab,
            direction,
            insert_first,
        )?;
        if let Some(source) = source_pane_id {
            self.collapse_emptied_source_pane(source);
        }
        self.reindex_panes();
        self.active_pane_id = Some(new_pane.clone());
        self.remember_active_pane();
        Some(new_pane)
    }

    pub fn zoomed_pane_id(&self) -> Option<String> {
        zoomed_pane(&self.root, &self.zoomed).map(|leaf| leaf.id.clone())
    }

    pub fn visible_leaves(&self) -> Vec<&LeafPaneNode> {
        match self.zoomed_pane_id() {
            Some(id) => self
                .root
                .leaves()
                .into_iter()
                .filter(|leaf| leaf.id == id)
                .collect(),
            None => self.root.leaves(),
        }
    }

    pub fn unzoom(&mut self) {
        self.zoomed.retain(|id| self.known_panes.contains(id));
    }

    pub fn toggle_zoom(&mut self, pane_id: &str) -> bool {
        let was_zoomed = self.zoomed_pane_id().as_deref() == Some(pane_id);
        self.zoomed.clear();
        if !was_zoomed && self.root.leaves().len() > 1 {
            self.zoomed.insert(pane_id.to_string());
        }
        self.focus_pane(pane_id)
    }

    /// Drop desks no live chat maps to; returns the keys that were dropped.
    pub fn sweep_dead_desks(
        &mut self,
        sessions: &[SessionListItem],
        projects: &[ProjectInfo],
        owner_of: impl Fn(&SessionListItem) -> Option<String>,
    ) -> Vec<Option<String>> {
        let live: HashSet<String> = sessions
            .iter()
            .filter(|session| session.settled_at.is_none())
            .filter_map(|session| {
                workspace_key_for_session(session, projects, owner_of(session).as_deref())
            })
            .collect();
        let candidates: Vec<Option<String>> = self.desks.keys().cloned().collect();
        let keys: Vec<&str> = candidates.iter().filter_map(|key| key.as_deref()).collect();
        let mut dead: HashSet<Option<String>> =
            console_core::dead_worktree_workspace_keys(keys, &live)
                .into_iter()
                .map(Some)
                .collect();
        for key in &candidates {
            if key
                .as_deref()
                .is_some_and(|key| console_core::is_session_workspace_key(key))
                && !key.as_deref().is_some_and(|key| live.contains(key))
            {
                dead.insert(key.clone());
            }
        }
        let removed: Vec<_> = dead.into_iter().collect();
        for key in &removed {
            self.desks.remove(key);
            self.active_panes.remove(key);
        }
        if removed.contains(&self.selected_key) {
            let project = self
                .selected_key
                .as_deref()
                .map(|key| console_core::project_id_of_workspace_key(key).to_owned());
            self.switch_desk(project);
        }
        removed
    }

    pub fn toggle_sidebar(&mut self) {
        self.sidebar_visible = !self.sidebar_visible;
    }

    pub fn begin_sidebar_resize(&mut self, start_x: f32) {
        self.sidebar_resize_start = Some((start_x, self.sidebar_width));
    }

    /// Returns whether the width actually changed, so callers can avoid a
    /// repaint when a drag is still within the rounding threshold.
    pub fn resize_sidebar(&mut self, current_x: f32) -> bool {
        let Some((start_x, start_width)) = self.sidebar_resize_start else {
            return false;
        };
        let width = (start_width + current_x - start_x).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
        if (self.sidebar_width - width).abs() < 0.5 {
            return false;
        }
        self.sidebar_width = width;
        true
    }

    pub fn finish_sidebar_resize(&mut self) -> bool {
        self.sidebar_resize_start.take().is_some()
    }

    /// Every workspace tab id in the live tree and in parked desks.
    pub fn all_tab_ids(&self) -> HashSet<String> {
        let mut ids = HashSet::new();
        let mut collect = |root: &WorkspaceNode| {
            for leaf in root.leaves() {
                ids.extend(leaf.tabs.iter().map(|tab| tab.id()));
            }
        };
        collect(&self.root);
        for desk in self.desks.values() {
            collect(desk);
        }
        ids
    }
}

/// Resolve the folder a desk key stands for: a worktree path or a project's
/// registered folder.
pub fn workspace_path_for_key(key: &str, projects: &[ProjectInfo]) -> Option<String> {
    match console_core::split_workspace_key(key) {
        (_, Some(path)) => Some(path.to_owned()),
        (project_id, None) => projects
            .iter()
            .find(|p| p.id == project_id)
            .map(|p| p.path.clone()),
    }
}

/// The desk a session's chat belongs in, optionally qualified with its server.
pub fn workspace_key_for_session(
    session: &SessionListItem,
    projects: &[ProjectInfo],
    server_id: Option<&str>,
) -> Option<String> {
    let project = session
        .project_id
        .as_deref()
        .and_then(|id| projects.iter().find(|p| p.id == id))
        .or_else(|| {
            (!session.cwd.is_empty())
                .then(|| projects.iter().find(|p| p.path == session.cwd))
                .flatten()
        });
    let key = match project {
        Some(project) => match console_core::session_checkout_path(session, Some(&project.path)) {
            Some(path) => console_core::worktree_workspace_key(&project.id, path),
            None => console_core::session_workspace_key(&project.id, &session.id),
        },
        None => console_core::workspace_key_for_session(session, None)?,
    };
    Some(match server_id {
        Some(id) => console_core::server_workspace_key(id, &key),
        None => key,
    })
}

/// Resolve the checkout a session works in. Its own `cwd` wins: for a worktree
/// that is the checkout path, not the project's root.
pub fn session_cwd(
    sessions: &[SessionListItem],
    projects: &[ProjectInfo],
    session_id: &str,
    project_id: Option<&str>,
    pane_path: Option<&str>,
) -> Option<String> {
    sessions
        .iter()
        .find(|session| session.id == session_id)
        .and_then(|session| {
            if !session.cwd.is_empty() {
                Some(session.cwd.clone())
            } else {
                session
                    .project_id
                    .as_deref()
                    .and_then(|id| projects.iter().find(|p| p.id == id))
                    .map(|project| project.path.clone())
            }
        })
        .or_else(|| project_id.and_then(|key| workspace_path_for_key(key, projects)))
        .or_else(|| pane_path.map(str::to_owned))
}

/// `(session, cwd)` behind the focused tab of `active_pane_id`.
pub fn active_pane_target(
    root: &WorkspaceNode,
    active_pane_id: Option<&str>,
    sessions: &[SessionListItem],
    projects: &[ProjectInfo],
    pane_path: Option<&str>,
) -> (Option<String>, Option<String>) {
    let pane_id = active_pane_id.unwrap_or(MAIN_PANE);
    let leaf = root.find_leaf(pane_id);
    let active = leaf.and_then(|leaf| {
        let id = leaf.active_tab_id.as_deref()?;
        leaf.tabs.iter().find(|tab| tab.id() == id)
    });
    match active {
        Some(WorkspaceTabConfig::Chat {
            session_id,
            project_id,
            ..
        })
        | Some(WorkspaceTabConfig::ChangesReview {
            session_id,
            project_id,
            ..
        }) => (
            Some(session_id.clone()),
            session_cwd(
                sessions,
                projects,
                session_id,
                project_id.as_deref(),
                pane_path,
            ),
        ),
        Some(WorkspaceTabConfig::Settings { .. }) => (None, None),
        Some(tab) => {
            let session_id = leaf.and_then(|leaf| active_session_for_leaf(leaf));
            let cwd = session_id
                .as_deref()
                .and_then(|id| session_cwd(sessions, projects, id, tab.project_id(), pane_path))
                .or_else(|| {
                    tab.project_id()
                        .and_then(|key| workspace_path_for_key(key, projects))
                })
                .or_else(|| pane_path.map(str::to_owned));
            (session_id, cwd)
        }
        None => (None, None),
    }
}

/// Convert a connection status to the coarse state shown for a server.
pub fn is_reachable(status: ServerStatus) -> bool {
    matches!(status, ServerStatus::Online | ServerStatus::Unauthorized)
}

/// The leaf a tab lands in: `pane_id` when present, the first leaf otherwise.
pub fn active_leaf<'a>(root: &'a mut WorkspaceNode, pane_id: Option<&str>) -> &'a mut LeafPaneNode {
    let target = match pane_id {
        Some(id) if root.leaves().iter().any(|leaf| leaf.id == id) => Some(id.to_owned()),
        _ => root.first_leaf().map(|leaf| leaf.id.clone()),
    };
    match target {
        Some(id) => root.leaf_mut(&id).expect("target pane exists"),
        None => {
            *root = WorkspaceNode::leaf(MAIN_PANE);
            root.leaf_mut(MAIN_PANE).expect("fresh pane exists")
        }
    }
}

/// Open a tab in a leaf, activating it and refreshing its recency stamp.
pub fn open_tab_at(leaf: &mut LeafPaneNode, tab: WorkspaceTabConfig, now_ms: i64) -> String {
    let id = tab.id();
    if let Some(existing) = leaf.tabs.iter_mut().find(|open| open.id() == id) {
        existing.set_last_active_at_ms(Some(now_ms));
    } else {
        leaf.tabs.push(tab);
    }
    leaf.active_tab_id = Some(id.clone());
    id
}

/// Add a tab without taking focus. If no tab is active, the new one becomes
/// active.
pub fn open_tab_in_background(
    root: &mut WorkspaceNode,
    pane_id: &str,
    tab: WorkspaceTabConfig,
) -> String {
    let leaf = active_leaf(root, Some(pane_id));
    let id = tab.id();
    if !leaf.tabs.iter().any(|open| open.id() == id) {
        leaf.tabs.push(tab);
    }
    if leaf.active_tab_id.is_none() {
        leaf.active_tab_id = Some(id.clone());
    }
    id
}

/// Replace a preview tab, but only with the same tab kind, then activate it.
pub fn replace_or_open_tab(
    root: &mut WorkspaceNode,
    pane_id: &str,
    replace_tab_id: Option<&str>,
    tab: WorkspaceTabConfig,
    now_ms: i64,
) -> String {
    let leaf = active_leaf(root, Some(pane_id));
    let id = tab.id();
    if let Some(at) =
        replace_tab_id.and_then(|target| leaf.tabs.iter().position(|t| t.id() == target))
        && std::mem::discriminant(&leaf.tabs[at]) == std::mem::discriminant(&tab)
    {
        leaf.tabs[at] = tab;
        leaf.active_tab_id = Some(id.clone());
        return id;
    }
    open_tab_at(leaf, tab, now_ms)
}

/// Close a tab, activating the most recently used remaining tab or its left
/// neighbour. Returns the newly active tab id.
pub fn close_tab(root: &mut WorkspaceNode, pane_id: &str, tab_id: &str) -> Option<String> {
    let leaf = root.leaf_mut(pane_id)?;
    let at = leaf.tabs.iter().position(|tab| tab.id() == tab_id)?;
    leaf.tabs.remove(at);
    if leaf.active_tab_id.as_deref() == Some(tab_id) {
        let by_position = leaf
            .tabs
            .get(at.saturating_sub(1))
            .or_else(|| leaf.tabs.first())
            .map(|tab| tab.id());
        let mru = leaf
            .tabs
            .iter()
            .filter_map(|tab| tab.last_active_at_ms().map(|ts| (ts, tab.id())))
            .max_by_key(|(ts, _)| *ts)
            .map(|(_, id)| id);
        leaf.active_tab_id = mru.or(by_position);
    }
    leaf.active_tab_id.clone()
}

/// Fix up active ids after removing every matching tab.
pub fn close_matching_tabs(
    root: &mut WorkspaceNode,
    predicate: impl Fn(&WorkspaceTabConfig) -> bool,
) {
    let to_close: Vec<(String, String)> = root
        .leaves()
        .iter()
        .flat_map(|leaf| {
            leaf.tabs
                .iter()
                .filter(|tab| predicate(tab))
                .map(move |tab| (leaf.id.clone(), tab.id()))
        })
        .collect();
    for (pane_id, tab_id) in to_close {
        let _ = close_tab(root, &pane_id, &tab_id);
    }
}

pub fn find_tab(root: &WorkspaceNode, tab_id: &str) -> Option<WorkspaceTabConfig> {
    root.leaves()
        .iter()
        .flat_map(|leaf| leaf.tabs.iter())
        .find(|tab| tab.id() == tab_id)
        .cloned()
}

pub fn select_tab(root: &mut WorkspaceNode, pane_id: &str, tab_id: &str, now_ms: i64) -> bool {
    let Some(leaf) = root.leaf_mut(pane_id) else {
        return false;
    };
    let Some(tab) = leaf.tabs.iter_mut().find(|tab| tab.id() == tab_id) else {
        return false;
    };
    tab.set_last_active_at_ms(Some(now_ms));
    leaf.active_tab_id = Some(tab_id.to_string());
    true
}

pub fn set_tab_project(root: &mut WorkspaceNode, tab_id: &str, project_id: Option<String>) -> bool {
    let mut updated = false;
    for tab in root
        .leaves_mut()
        .iter_mut()
        .flat_map(|leaf| leaf.tabs.iter_mut())
    {
        if tab.id() == tab_id {
            tab.set_project_id(project_id.clone());
            updated = true;
        }
    }
    updated
}

/// A workspace is empty when no pane holds a tab, however many splits there
/// are.
pub fn is_workspace_empty(root: &WorkspaceNode) -> bool {
    root.leaves().iter().all(|leaf| leaf.tabs.is_empty())
}

/// The pane holding the desk's chat, chosen by tab recency.
pub fn chat_pane(root: &WorkspaceNode) -> Option<(String, String)> {
    let mut best: Option<(i64, String, String)> = None;
    for leaf in root.leaves() {
        for tab in &leaf.tabs {
            if let WorkspaceTabConfig::Chat {
                session_id,
                last_active_at_ms,
                ..
            } = tab
            {
                let ts = last_active_at_ms.unwrap_or(0);
                if best.as_ref().is_none_or(|(current, _, _)| ts > *current) {
                    best = Some((ts, leaf.id.clone(), session_id.clone()));
                }
            }
        }
    }
    best.map(|(_, pane, session)| (pane, session))
}

/// The pane's active chat, or its most recently used chat when a file, diff
/// or terminal tab is in front.
pub fn active_session_for_leaf(leaf: &LeafPaneNode) -> Option<String> {
    if let Some(session) = leaf
        .active_tab_id
        .as_deref()
        .and_then(|id| id.strip_prefix("chat:"))
    {
        return Some(session.to_owned());
    }
    leaf.tabs
        .iter()
        .filter_map(|tab| match tab {
            WorkspaceTabConfig::Chat {
                session_id,
                last_active_at_ms,
                ..
            } => Some((last_active_at_ms.unwrap_or(0), session_id)),
            _ => None,
        })
        .max_by_key(|(ts, _)| *ts)
        .map(|(_, session)| session.clone())
}

/// The pane actually showing `session_id`'s chat.
pub fn visible_chat_pane(root: &WorkspaceNode, session_id: &str) -> Option<String> {
    let tab_id = format!("chat:{session_id}");
    root.leaves()
        .into_iter()
        .find(|leaf| {
            leaf.active_tab_id.as_deref() == Some(tab_id.as_str())
                || leaf.tabs.iter().any(|tab| {
                    matches!(tab, WorkspaceTabConfig::Chat { session_id: id, .. } if id.as_str() == session_id)
                })
        })
        .map(|leaf| leaf.id.clone())
}

pub fn zoomed_pane<'a>(
    root: &'a WorkspaceNode,
    zoomed: &HashSet<String>,
) -> Option<&'a LeafPaneNode> {
    let leaves = root.leaves();
    if leaves.len() < 2 {
        return None;
    }
    leaves.into_iter().find(|leaf| zoomed.contains(&leaf.id))
}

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

pub fn terminal_ids(root: &WorkspaceNode) -> Vec<String> {
    root.leaves()
        .iter()
        .flat_map(|leaf| leaf.tabs.iter())
        .filter_map(|tab| match tab {
            WorkspaceTabConfig::Terminal { terminal_id, .. } => Some(terminal_id.clone()),
            _ => None,
        })
        .collect()
}

pub fn open_file_paths(root: &WorkspaceNode) -> Vec<String> {
    root.leaves()
        .iter()
        .flat_map(|leaf| leaf.tabs.iter())
        .filter_map(|tab| match tab {
            WorkspaceTabConfig::File { path, .. } | WorkspaceTabConfig::Diff { path, .. } => {
                Some(path.clone())
            }
            _ => None,
        })
        .collect()
}

/// Drop tabs whose stored project differs from the desk's key.
pub fn retain_project_tabs(root: &mut WorkspaceNode, project_id: &Option<String>) {
    close_matching_tabs(root, |tab| {
        tab.project_id().map(str::to_owned) != *project_id
    });
}

/// Settings took over the window; old saved Settings tabs must not return.
pub fn retain_non_settings_tabs(root: &mut WorkspaceNode) {
    close_matching_tabs(root, |tab| {
        matches!(tab, WorkspaceTabConfig::Settings { .. })
    });
}

/// Remove a pane, collapsing its parent split into the sibling. The last
/// pane is never removed.
pub fn close_pane(root: &mut WorkspaceNode, pane_id: &str) -> bool {
    if root.leaves().len() <= 1 {
        return false;
    }

    fn remove_from(node: &mut WorkspaceNode, pane_id: &str) -> bool {
        let WorkspaceNode::Split(split) = node else {
            return false;
        };
        for index in 0..2 {
            if !split.children[index]
                .leaves()
                .iter()
                .any(|leaf| leaf.id == pane_id)
            {
                continue;
            }
            let direct = matches!(split.children[index].as_ref(), WorkspaceNode::Leaf(leaf) if leaf.id == pane_id);
            if direct {
                *node = split.children[1 - index].as_ref().clone();
                return true;
            }
            if remove_from(&mut split.children[index], pane_id) {
                return true;
            }
        }
        false
    }

    remove_from(root, pane_id)
}

fn unique_suffix() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    format!("{nanos:x}")
}

/// Create a new empty pane next to `pane_id`, returning its id.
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

    inject(root, pane_id, &split_id, direction, new_leaf).then_some(new_id)
}

/// Move a tab into an existing pane, removing it from its source first.
pub fn move_tab_to_pane(
    root: &mut WorkspaceNode,
    source_pane_id: Option<&str>,
    target_pane_id: &str,
    tab: WorkspaceTabConfig,
) -> Option<String> {
    if root.find_leaf(target_pane_id).is_none() {
        return None;
    }
    let tab_id = tab.id();
    if source_pane_id != Some(target_pane_id)
        && let Some(source) = source_pane_id
    {
        let _ = close_tab(root, source, &tab_id);
    }
    let leaf = active_leaf(root, Some(target_pane_id));
    open_tab_at(leaf, tab, now_ms());
    Some(target_pane_id.to_owned())
}

/// Move a tab into a new split beside `target_pane_id`. `insert_first` puts
/// the new pane before the target.
pub fn move_tab_to_split(
    root: &mut WorkspaceNode,
    source_pane_id: Option<&str>,
    target_pane_id: &str,
    tab: WorkspaceTabConfig,
    direction: SplitDirection,
    insert_first: bool,
) -> Option<String> {
    if root.find_leaf(target_pane_id).is_none() {
        return None;
    }
    let tab_id = tab.id();
    if let Some(source) = source_pane_id {
        let _ = close_tab(root, source, &tab_id);
    }
    let new_id = format!("pane-{}", unique_suffix());
    let split_id = format!("split-{}", unique_suffix());
    let new_leaf = WorkspaceNode::Leaf(LeafPaneNode {
        id: new_id.clone(),
        tabs: vec![tab],
        active_tab_id: Some(tab_id),
    });

    fn inject(
        node: &mut WorkspaceNode,
        target: &str,
        split_id: &str,
        direction: SplitDirection,
        insert_first: bool,
        new_leaf: WorkspaceNode,
    ) -> bool {
        match node {
            WorkspaceNode::Leaf(leaf) if leaf.id == target => {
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
                    target,
                    split_id,
                    direction,
                    insert_first,
                    new_leaf.clone(),
                ) || inject(
                    &mut split.children[1],
                    target,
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
    .then_some(new_id)
}

pub fn resize_split(root: &mut WorkspaceNode, split_id: &str, size_0: f32) -> bool {
    let sizes = [size_0.clamp(10.0, 90.0), 100.0 - size_0.clamp(10.0, 90.0)];
    fn update(node: &mut WorkspaceNode, split_id: &str, sizes: [f32; 2]) -> bool {
        match node {
            WorkspaceNode::Split(split) if split.id == split_id => {
                split.sizes = sizes;
                true
            }
            WorkspaceNode::Split(split) => {
                update(&mut split.children[0], split_id, sizes)
                    || update(&mut split.children[1], split_id, sizes)
            }
            WorkspaceNode::Leaf(_) => false,
        }
    }
    update(root, split_id, sizes)
}

pub fn find_split_sizes(root: &WorkspaceNode, split_id: &str) -> Option<[f32; 2]> {
    match root {
        WorkspaceNode::Split(split) if split.id == split_id => Some(split.sizes),
        WorkspaceNode::Split(split) => find_split_sizes(&split.children[0], split_id)
            .or_else(|| find_split_sizes(&split.children[1], split_id)),
        WorkspaceNode::Leaf(_) => None,
    }
}

/// Translate a split-handle drag `(x, y)` in viewport coordinates into new
/// child proportions.
pub fn resize_split_drag(
    root: &mut WorkspaceNode,
    split_id: &str,
    direction: SplitDirection,
    start: (f32, f32),
    current: (f32, f32),
    start_sizes: [f32; 2],
    viewport: (f32, f32),
    sidebar_width: f32,
) -> bool {
    let delta_percent = match direction {
        SplitDirection::Horizontal => {
            let available = (viewport.0 - sidebar_width).max(100.0);
            (current.0 - start.0) / available * 100.0
        }
        SplitDirection::Vertical => {
            let available = viewport.1.max(100.0);
            (current.1 - start.1) / available * 100.0
        }
    };
    resize_split(root, split_id, start_sizes[0] + delta_percent)
}
