//! The workspace pane-tree model.
//!
//! Mirrors the desktop app's workspace: a recursive tree of **split** nodes
//! (resizable side-by-side panes) and **leaf** nodes (a tab strip plus the
//! active tab's content). Pure data — no gpui dependencies — so the tree can
//! be persisted and rebuilt across launches.

use serde::{Deserialize, Serialize};

/// One tab inside a workspace leaf. Each tab names a view: a chat session, a
/// terminal, a file, or a diff.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WorkspaceTabConfig {
    #[serde(rename = "chat")]
    Chat {
        #[serde(rename = "sessionId")]
        session_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
    #[serde(rename = "terminal")]
    Terminal {
        #[serde(rename = "terminalId")]
        terminal_id: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
    #[serde(rename = "file")]
    File {
        path: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
    #[serde(rename = "diff")]
    Diff {
        path: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
    #[serde(rename = "browser")]
    Browser {
        #[serde(rename = "browserId")]
        browser_id: String,
        url: String,
        title: String,
        /// The chat session that owns this tab, when an agent opened it.
        /// Only that chat's browser actions (navigate, snapshot, click, …)
        /// may target it, so parallel chats never share or stomp tabs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "sessionId")]
        session_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
    /// A session artifact opened full page from its card. One tab per
    /// artifact: the whole pane is the page — no address bar, no navigation
    /// chrome — and the tab title is the artifact's own name.
    #[serde(rename = "artifact")]
    Artifact {
        /// The chat session the artifact belongs to; its server serves the
        /// page and the session's theme tints it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "sessionId")]
        session_id: Option<String>,
        path: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
    /// The "View all" changes review tab: every file the working tree or a
    /// chosen commit changed, stacked in one scrollable column.
    ///
    /// `commit` is the selected sha, absent for the working tree. It replaced
    /// the old turn scope: git is the only source now, so "this turn /
    /// previous turn" no longer describes anything the tab can show.
    #[serde(rename = "changesReview")]
    ChangesReview {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
        /// The server the chat runs on, so the tab reads git through the server
        /// that owns the checkout. Two servers can hold a chat with the same id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "serverId")]
        server_id: Option<String>,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
    #[serde(rename = "fileTree")]
    FileTree {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
    #[serde(rename = "device")]
    Device {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
    #[serde(rename = "computer")]
    Computer {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
    /// The agent browser's live stream for one chat, on the server that chat
    /// runs on. Keyed by session, unique per chat: one watch tab per chat.
    #[serde(rename = "agentBrowser")]
    AgentBrowser {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "serverId")]
        server_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "tabId")]
        tab_id: Option<String>,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },

    #[serde(rename = "pullRequest")]
    PullRequest {
        #[serde(rename = "serverId")]
        server_id: String,
        owner: String,
        repo: String,
        number: u32,
        title: String,
        state: String,
        #[serde(rename = "isDraft")]
        is_draft: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
    #[serde(rename = "settings")]
    Settings {
        #[serde(default = "default_settings_title")]
        title: String,
        #[serde(default, rename = "activeTab", skip_serializing_if = "Option::is_none")]
        active_tab: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[serde(rename = "lastActiveAtMs")]
        last_active_at_ms: Option<i64>,
    },
}

fn default_settings_title() -> String {
    "Settings".to_string()
}

impl WorkspaceTabConfig {
    /// Stable identity used to compare and select tabs (`chat:<id>`, …).
    pub fn id(&self) -> String {
        match self {
            Self::Chat { session_id, .. } => format!("chat:{session_id}"),
            Self::Terminal { terminal_id, .. } => format!("term:{terminal_id}"),
            Self::File { path, .. } => format!("file:{path}"),
            Self::Diff { path, .. } => format!("diff:{path}"),
            Self::Browser { browser_id, .. } => format!("browser:{browser_id}"),
            Self::Artifact {
                session_id, path, ..
            } => format!("artifact:{}:{path}", session_id.as_deref().unwrap_or("")),
            // One tab per chat, not per selection: the commit is a filter the
            // tab holds, so switching it updates the tab in place. Keying on the
            // commit would open a second tab per pick.
            Self::ChangesReview {
                session_id,
                server_id,
                ..
            } => format!(
                "changesReview:{}:{session_id}",
                server_id.as_deref().unwrap_or("")
            ),
            Self::FileTree { .. } => "files".to_string(),
            Self::Device { .. } => "device".to_string(),
            Self::Computer { .. } => "computer".to_string(),
            Self::AgentBrowser {
                session_id,
                server_id,
                ..
            } => format!(
                "agentBrowser:{}:{}",
                server_id.as_deref().unwrap_or(""),
                session_id
            ),
            Self::PullRequest {
                server_id,
                owner,
                repo,
                number,
                ..
            } => format!("pr:{}:{}:{}:{}", server_id, owner, repo, number),
            Self::Settings { .. } => "settings".to_string(),
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Chat { title, .. }
            | Self::Terminal { title, .. }
            | Self::File { title, .. }
            | Self::Diff { title, .. }
            | Self::Browser { title, .. }
            | Self::Artifact { title, .. }
            | Self::ChangesReview { title, .. }
            | Self::FileTree { title, .. }
            | Self::Device { title, .. }
            | Self::Computer { title, .. }
            | Self::AgentBrowser { title, .. }
            | Self::PullRequest { title, .. }
            | Self::Settings { title, .. } => title,
        }
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        let title = title.into();
        match self {
            Self::Chat { title: t, .. }
            | Self::Terminal { title: t, .. }
            | Self::File { title: t, .. }
            | Self::Diff { title: t, .. }
            | Self::Browser { title: t, .. }
            | Self::Artifact { title: t, .. }
            | Self::ChangesReview { title: t, .. }
            | Self::FileTree { title: t, .. }
            | Self::Device { title: t, .. }
            | Self::Computer { title: t, .. }
            | Self::AgentBrowser { title: t, .. }
            | Self::PullRequest { title: t, .. }
            | Self::Settings { title: t, .. } => *t = title,
        }
    }

    pub fn project_id(&self) -> Option<&str> {
        match self {
            Self::Chat { project_id, .. }
            | Self::Terminal { project_id, .. }
            | Self::File { project_id, .. }
            | Self::Diff { project_id, .. }
            | Self::Browser { project_id, .. }
            | Self::Artifact { project_id, .. }
            | Self::ChangesReview { project_id, .. }
            | Self::FileTree { project_id, .. }
            | Self::Device { project_id, .. }
            | Self::Computer { project_id, .. }
            | Self::AgentBrowser { project_id, .. } => project_id.as_deref(),
            Self::PullRequest { project_id, .. } => project_id.as_deref(),
            Self::Settings { .. } => None,
        }
    }

    pub fn set_project_id(&mut self, project_id: Option<String>) {
        match self {
            Self::Chat { project_id: p, .. }
            | Self::Terminal { project_id: p, .. }
            | Self::File { project_id: p, .. }
            | Self::Diff { project_id: p, .. }
            | Self::Browser { project_id: p, .. }
            | Self::Artifact { project_id: p, .. }
            | Self::ChangesReview { project_id: p, .. }
            | Self::FileTree { project_id: p, .. }
            | Self::Device { project_id: p, .. }
            | Self::Computer { project_id: p, .. }
            | Self::AgentBrowser { project_id: p, .. } => *p = project_id,
            Self::PullRequest { project_id: p, .. } => *p = project_id,
            Self::Settings { .. } => {}
        }
    }

    pub fn last_active_at_ms(&self) -> Option<i64> {
        match self {
            Self::Chat {
                last_active_at_ms, ..
            }
            | Self::Terminal {
                last_active_at_ms, ..
            }
            | Self::File {
                last_active_at_ms, ..
            }
            | Self::Diff {
                last_active_at_ms, ..
            }
            | Self::Browser {
                last_active_at_ms, ..
            }
            | Self::Artifact {
                last_active_at_ms, ..
            }
            | Self::ChangesReview {
                last_active_at_ms, ..
            }
            | Self::FileTree {
                last_active_at_ms, ..
            }
            | Self::Device {
                last_active_at_ms, ..
            }
            | Self::Computer {
                last_active_at_ms, ..
            }
            | Self::AgentBrowser {
                last_active_at_ms, ..
            }
            | Self::PullRequest {
                last_active_at_ms, ..
            }
            | Self::Settings {
                last_active_at_ms, ..
            } => *last_active_at_ms,
        }
    }

    pub fn set_last_active_at_ms(&mut self, ts_ms: Option<i64>) {
        match self {
            Self::Chat {
                last_active_at_ms, ..
            }
            | Self::Terminal {
                last_active_at_ms, ..
            }
            | Self::File {
                last_active_at_ms, ..
            }
            | Self::Diff {
                last_active_at_ms, ..
            }
            | Self::Browser {
                last_active_at_ms, ..
            }
            | Self::Artifact {
                last_active_at_ms, ..
            }
            | Self::ChangesReview {
                last_active_at_ms, ..
            }
            | Self::FileTree {
                last_active_at_ms, ..
            }
            | Self::Device {
                last_active_at_ms, ..
            }
            | Self::Computer {
                last_active_at_ms, ..
            }
            | Self::AgentBrowser {
                last_active_at_ms, ..
            }
            | Self::PullRequest {
                last_active_at_ms, ..
            }
            | Self::Settings {
                last_active_at_ms, ..
            } => *last_active_at_ms = ts_ms,
        }
    }
}

/// A leaf pane: a tab strip plus the currently active tab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeafPaneNode {
    pub id: String,
    #[serde(deserialize_with = "known_tabs")]
    pub tabs: Vec<WorkspaceTabConfig>,
    pub active_tab_id: Option<String>,
}

/// Reads a leaf's tabs, skipping any whose type this build does not know.
///
/// A layout is shared between devices, so a newer build can save a tab type an
/// older one has never heard of. Failing on it would throw away the whole
/// layout; dropping just that tab keeps every other tab the layout holds. A
/// known tab that is malformed still fails, since that is damage, not newness.
fn known_tabs<'de, D>(deserializer: D) -> Result<Vec<WorkspaceTabConfig>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Vec::<serde_json::Value>::deserialize(deserializer)?;
    let mut tabs = Vec::with_capacity(raw.len());
    for value in raw {
        let known = value
            .get("type")
            .and_then(serde_json::Value::as_str)
            .is_some_and(is_known_tab_type);
        if known {
            tabs.push(serde_json::from_value(value).map_err(serde::de::Error::custom)?);
        }
    }
    Ok(tabs)
}

/// The `type` values [`WorkspaceTabConfig`] defines. Kept next to the enum so a
/// new variant is added to both.
fn is_known_tab_type(kind: &str) -> bool {
    matches!(
        kind,
        "chat"
            | "terminal"
            | "file"
            | "diff"
            | "browser"
            | "changesReview"
            | "fileTree"
            | "device"
            | "computer"
            | "pullRequest"
            | "settings"
    )
}

/// A split between two panes, with proportional sizes in percent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitPaneNode {
    pub id: String,
    /// `horizontal` = side-by-side columns; `vertical` = stacked rows.
    pub direction: SplitDirection,
    /// Percentage sizes of the two children.
    pub sizes: [f32; 2],
    pub children: [Box<WorkspaceNode>; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SplitDirection {
    Horizontal,
    Vertical,
}

/// The workspace layout: a tree of leaves and splits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WorkspaceNode {
    #[serde(rename = "leaf")]
    Leaf(LeafPaneNode),
    #[serde(rename = "split")]
    Split(SplitPaneNode),
}

impl WorkspaceNode {
    pub fn leaf(id: impl Into<String>) -> Self {
        Self::Leaf(LeafPaneNode {
            id: id.into(),
            tabs: Vec::new(),
            active_tab_id: None,
        })
    }

    /// The id of this node, whether leaf or split.
    pub fn id(&self) -> &str {
        match self {
            Self::Leaf(node) => &node.id,
            Self::Split(node) => &node.id,
        }
    }

    /// All leaf panes under this node, in layout order.
    pub fn leaves(&self) -> Vec<&LeafPaneNode> {
        let mut out = Vec::new();
        self.collect_leaves(&mut out);
        out
    }

    fn collect_leaves<'a>(&'a self, out: &mut Vec<&'a LeafPaneNode>) {
        match self {
            Self::Leaf(node) => out.push(node),
            Self::Split(node) => {
                node.children[0].collect_leaves(out);
                node.children[1].collect_leaves(out);
            }
        }
    }

    /// All leaf panes under this node, mutably.
    pub fn leaves_mut(&mut self) -> Vec<&mut LeafPaneNode> {
        let mut out = Vec::new();
        self.collect_leaves_mut(&mut out);
        out
    }

    fn collect_leaves_mut<'a>(&'a mut self, out: &mut Vec<&'a mut LeafPaneNode>) {
        match self {
            Self::Leaf(node) => out.push(node),
            Self::Split(node) => {
                let (left, right) = node.children.as_mut().split_at_mut(1);
                left[0].collect_leaves_mut(out);
                right[0].collect_leaves_mut(out);
            }
        }
    }

    /// Find the leaf with the given id.
    pub fn find_leaf(&self, id: &str) -> Option<&LeafPaneNode> {
        match self {
            Self::Leaf(node) => (node.id == id).then_some(node),
            Self::Split(node) => node.children[0]
                .find_leaf(id)
                .or_else(|| node.children[1].find_leaf(id)),
        }
    }

    /// Find the leaf with the given id, mutably.
    pub fn leaf_mut(&mut self, id: &str) -> Option<&mut LeafPaneNode> {
        match self {
            Self::Leaf(node) => (node.id == id).then_some(node),
            Self::Split(node) => {
                let (left, right) = node.children.as_mut().split_at_mut(1);
                left[0].leaf_mut(id).or_else(|| right[0].leaf_mut(id))
            }
        }
    }

    /// The first leaf in layout order (the default target when none is active).
    pub fn first_leaf(&self) -> Option<&LeafPaneNode> {
        self.leaves().into_iter().next()
    }
}

/// Construct a two-pane split between `left` and `right`, sized 50/50.
pub fn split_node(
    id: impl Into<String>,
    direction: SplitDirection,
    left: WorkspaceNode,
    right: WorkspaceNode,
) -> WorkspaceNode {
    WorkspaceNode::Split(SplitPaneNode {
        id: id.into(),
        direction,
        sizes: [50.0, 50.0],
        children: [Box::new(left), Box::new(right)],
    })
}

/// Separator between a project id and a worktree path inside a workspace key.
/// Project ids are random ids that never contain it, so the first occurrence
/// always splits the two.
const WORKTREE_KEY_SEP: &str = "::wt::";

/// The workspace key for a git worktree of `project_id`. Only worktrees get
/// this composite key, which gives each checkout its own tabs, terminals,
/// files and diffs while the chat still belongs to the project.
pub fn worktree_workspace_key(project_id: &str, worktree_path: &str) -> String {
    format!("{project_id}{WORKTREE_KEY_SEP}{worktree_path}")
}

/// Separator between a project id and a chat session id inside a workspace
/// key. Session ids never contain it, so the first occurrence splits the two.
const SESSION_KEY_SEP: &str = "::session::";

/// The workspace key of a plain project chat: one chat, one desk. Every chat
/// owns its own tabs, terminals, files and diffs — even inside the same
/// project — while the chat still belongs to that project (the id stays the
/// prefix, so project grouping and lookups keep working).
pub fn session_workspace_key(project_id: &str, session_id: &str) -> String {
    format!("{project_id}{SESSION_KEY_SEP}{session_id}")
}

/// Separator between a server id and the rest of a workspace key. A desk
/// belongs to one chat or project, which belongs to one server; naming the
/// server in the key means two servers can never share a desk.
const SERVER_KEY_SEP: &str = "::srv::";

/// Qualify `key` with the server that owns it.
pub fn server_workspace_key(server_id: &str, key: &str) -> String {
    format!("{server_id}{SERVER_KEY_SEP}{key}")
}

/// The server a qualified workspace key belongs to.
pub fn server_id_of_workspace_key(key: &str) -> Option<&str> {
    key.split_once(SERVER_KEY_SEP).map(|(server, _)| server)
}

fn strip_server_prefix(key: &str) -> &str {
    key.split_once(SERVER_KEY_SEP).map_or(key, |(_, rest)| rest)
}

/// Marks the start of a desk's namespace inside a pane id.
const PANE_NAMESPACE_SEP: &str = "::";

/// The prefix a desk's pane ids carry. Pane state — the draft being typed,
/// the staged comments, the branch a pane loaded — is filed under the pane
/// id, so two desks must never share one.
///
/// `None` (the project-less desk) has no prefix: it keeps the window's
/// shared `pane-main`.
pub fn desk_pane_prefix(workspace_key: &Option<String>) -> Option<String> {
    let key = workspace_key.as_deref()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(key, &mut hasher);
    let digest = format!("{:08x}", std::hash::Hasher::finish(&hasher) as u32);
    let readable: String = project_id_of_workspace_key(key)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    Some(format!("pane-{readable}-{digest}{PANE_NAMESPACE_SEP}"))
}

/// The pane id a fresh desk starts with.
pub fn desk_leaf_id(workspace_key: &Option<String>) -> String {
    match desk_pane_prefix(workspace_key) {
        Some(prefix) => format!("{prefix}main"),
        None => "pane-main".to_string(),
    }
}

/// Rewrite a desk's pane ids so they carry the desk's namespace. Desks
/// saved by an older build all shared one pane id, so their state bled into
/// each other. Only the local part of an id is kept, so rewriting is
/// idempotent: a desk that is saved and restored again keeps its ids.
pub fn namespace_pane_ids(
    root: &mut WorkspaceNode,
    workspace_key: &Option<String>,
) -> Vec<(String, String)> {
    let Some(prefix) = desk_pane_prefix(workspace_key) else {
        return Vec::new();
    };
    let mut renamed = Vec::new();
    namespace_leaf_ids(root, &prefix, &mut renamed);
    renamed
}

fn namespace_leaf_ids(node: &mut WorkspaceNode, prefix: &str, renamed: &mut Vec<(String, String)>) {
    match node {
        WorkspaceNode::Leaf(leaf) => {
            let local = leaf
                .id
                .rsplit_once(PANE_NAMESPACE_SEP)
                .map(|(_, local)| local)
                .unwrap_or(leaf.id.as_str());
            let next = format!("{prefix}{local}");
            if next != leaf.id {
                renamed.push((leaf.id.clone(), next.clone()));
                leaf.id = next;
            }
        }
        WorkspaceNode::Split(split) => {
            namespace_leaf_ids(&mut split.children[0], prefix, renamed);
            namespace_leaf_ids(&mut split.children[1], prefix, renamed);
        }
    }
}

/// Whether `key` belongs to one chat's own workspace rather than a project or
/// worktree desk.
pub fn is_session_workspace_key(key: &str) -> bool {
    key.contains(SESSION_KEY_SEP)
}

/// The chat a session-scoped workspace key belongs to.
pub fn session_id_of_workspace_key(key: &str) -> Option<&str> {
    key.split_once(SESSION_KEY_SEP).map(|(_, session)| session)
}

/// Split a workspace key into its real project id and, for a worktree
/// workspace, the worktree path. Session-scoped keys sit in the project
/// folder, so they split to no path.
pub fn split_workspace_key(key: &str) -> (&str, Option<&str>) {
    let key = strip_server_prefix(key);
    if let Some((project_id, _)) = key.split_once(SESSION_KEY_SEP) {
        return (project_id, None);
    }
    match key.split_once(WORKTREE_KEY_SEP) {
        Some((project_id, path)) if !path.is_empty() => (project_id, Some(path)),
        Some((project_id, _)) => (project_id, None),
        None => (key, None),
    }
}

/// The real project id behind a workspace key (the key itself for a plain
/// project, the part before the worktree path otherwise).
pub fn project_id_of_workspace_key(key: &str) -> &str {
    split_workspace_key(key).0
}

/// Whether `key` names a worktree workspace rather than a plain project.
pub fn is_worktree_workspace_key(key: &str) -> bool {
    split_workspace_key(key).1.is_some()
}

/// A path without trailing separators, so `/a/b` and `/a/b/` compare equal.
fn trim_path(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() { path } else { trimmed }
}

/// The folder a session works in when it is not its project's own: the worktree
/// the server provisioned for it, else its `cwd` when that differs from the
/// project folder (a chat started inside an existing worktree has no worktree
/// record, only a `cwd`). `None` when the session just uses the project folder.
pub fn session_checkout_path<'a>(
    session: &'a crate::types::session::SessionListItem,
    project_path: Option<&str>,
) -> Option<&'a str> {
    if let Some(path) = session.worktree.as_ref().map(|w| w.path.as_str())
        && !path.is_empty()
    {
        return Some(trim_path(path));
    }
    let cwd = trim_path(session.cwd.as_str());
    let project_path = trim_path(project_path?);
    (!cwd.is_empty() && cwd != project_path).then_some(cwd)
}

/// The workspace a session's tabs belong in: its own checkout's workspace when
/// it runs outside the project folder, else its project's. `None` for a chat
/// with no project. `project_path` is the project's registered folder, needed
/// to tell a worktree chat from a plain one when the server sent no worktree
/// record; pass `None` while projects are not loaded yet.
pub fn workspace_key_for_session(
    session: &crate::types::session::SessionListItem,
    project_path: Option<&str>,
) -> Option<String> {
    let project_id = session.project_id.as_deref()?;
    match session_checkout_path(session, project_path) {
        Some(path) => Some(worktree_workspace_key(project_id, path)),
        // One chat, one desk: plain chats each get their own workspace too.
        None => Some(session_workspace_key(project_id, &session.id)),
    }
}

/// Worktree workspaces among `keys` that no live chat maps to any more — the
/// worktree (or every chat in it) was deleted, so its workspace should go too.
/// Plain project workspaces are never returned, however empty.
pub fn dead_worktree_workspace_keys<'a>(
    keys: impl IntoIterator<Item = &'a str>,
    live: &std::collections::HashSet<String>,
) -> Vec<String> {
    keys.into_iter()
        .filter(|key| is_worktree_workspace_key(key) && !live.contains(*key))
        .map(str::to_owned)
        .collect()
}

/// One row of the ⌘T workspace switcher: a desk and the chat it was made for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeskRow {
    pub key: Option<String>,
    pub session_id: String,
    pub title: String,
    /// The project the chat belongs to, shown where a tab list would show
    /// "current" or a time.
    pub project_name: String,
    /// The worktree branch, for a desk that lives in its own checkout.
    pub branch: Option<String>,
    pub provider: String,
    pub last_active_at_ms: i64,
}

/// The newest tab activity in a desk, or 0 for one that has none.
pub fn desk_last_active_ms(root: &WorkspaceNode) -> i64 {
    root.leaves()
        .iter()
        .flat_map(|leaf| leaf.tabs.iter())
        .filter_map(|tab| tab.last_active_at_ms())
        .max()
        .unwrap_or(0)
}

/// Rows for the workspace switcher, most recently used first.
///
/// `desks` is every open desk as `(key, last_active_ms)`. A desk is shown as
/// the chat it belongs to: the most recently updated session whose workspace
/// key is the desk's, found through `key_of`. A desk with no matching chat
/// (its chat was deleted) has nothing to name it by and is left out.
pub fn desk_rows(
    desks: &[(Option<String>, i64)],
    sessions: &[crate::types::session::SessionListItem],
    key_of: impl Fn(&crate::types::session::SessionListItem) -> Option<String>,
    project_name_of: impl Fn(&crate::types::session::SessionListItem) -> String,
) -> Vec<DeskRow> {
    let mut rows: Vec<DeskRow> = desks
        .iter()
        .filter_map(|(key, last_active)| {
            let session = sessions
                .iter()
                .filter(|session| key_of(session) == *key)
                .max_by_key(|session| session.updated_at)?;
            Some(DeskRow {
                key: key.clone(),
                session_id: session.id.clone(),
                title: crate::types::session::SessionHeaderExt::display_title(session).to_string(),
                project_name: project_name_of(session),
                branch: session
                    .worktree
                    .as_ref()
                    .map(|worktree| worktree.branch.clone())
                    .filter(|branch| !branch.is_empty()),
                provider: session.provider.clone(),
                last_active_at_ms: *last_active,
            })
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.last_active_at_ms));
    rows
}
