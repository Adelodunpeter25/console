//! Plain workspace-tab state, ported from the GPUI desktop's
//! `state/workspace_tabs/{chat,file_and_diff,new_tab_menu}` and
//! `state/workspace_context` modules. Tab configs come from `console_core`;
//! all fetch helpers take an explicit `ConsoleClient`.

use std::collections::{HashMap, HashSet};

use console_core::{
    ConsoleClient, DiffResult, Model, ProviderCatalogEntry, QueuedPrompt, SelectedModel,
    SessionFileChange, SessionListItem, ThinkingLevel, WorkspaceNode, WorkspaceTabConfig,
    parse_unified_diff,
};

use super::panes::{DeskMap, now_ms};

/// Tab constructors stamp recency with the caller's clock so state stays pure.
pub fn chat_tab(
    session_id: impl Into<String>,
    title: impl Into<String>,
    provider: Option<String>,
    project_id: Option<String>,
) -> WorkspaceTabConfig {
    WorkspaceTabConfig::Chat {
        session_id: session_id.into(),
        title: title.into(),
        provider,
        project_id,
        last_active_at_ms: Some(now_ms()),
    }
}

pub fn file_tab(
    path: impl Into<String>,
    title: impl Into<String>,
    project_id: Option<String>,
) -> WorkspaceTabConfig {
    let path = path.into();
    WorkspaceTabConfig::File {
        title: title.into(),
        path: path.clone(),
        project_id,
        last_active_at_ms: Some(now_ms()),
    }
}

pub fn file_tab_for_path(path: &str, project_id: Option<String>) -> WorkspaceTabConfig {
    let title = std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
        .to_owned();
    file_tab(path.to_owned(), title, project_id)
}

pub fn diff_tab(
    path: impl Into<String>,
    title: impl Into<String>,
    project_id: Option<String>,
) -> WorkspaceTabConfig {
    WorkspaceTabConfig::Diff {
        path: path.into(),
        title: title.into(),
        project_id,
        last_active_at_ms: Some(now_ms()),
    }
}

pub fn terminal_tab(
    terminal_id: impl Into<String>,
    title: impl Into<String>,
    project_id: Option<String>,
) -> WorkspaceTabConfig {
    WorkspaceTabConfig::Terminal {
        terminal_id: terminal_id.into(),
        title: title.into(),
        project_id,
        last_active_at_ms: Some(now_ms()),
    }
}

pub fn browser_tab(
    browser_id: impl Into<String>,
    url: impl Into<String>,
    title: impl Into<String>,
    session_id: Option<String>,
    project_id: Option<String>,
) -> WorkspaceTabConfig {
    WorkspaceTabConfig::Browser {
        browser_id: browser_id.into(),
        url: url.into(),
        title: title.into(),
        session_id,
        project_id,
        last_active_at_ms: Some(now_ms()),
    }
}

pub fn changes_review_tab(
    session_id: impl Into<String>,
    title: impl Into<String>,
    server_id: Option<String>,
    project_id: Option<String>,
) -> WorkspaceTabConfig {
    WorkspaceTabConfig::ChangesReview {
        session_id: session_id.into(),
        commit: None,
        server_id,
        title: title.into(),
        project_id,
        last_active_at_ms: Some(now_ms()),
    }
}

pub fn single_tab(
    kind: TabKind,
    title: impl Into<String>,
    project_id: Option<String>,
) -> WorkspaceTabConfig {
    let title = title.into();
    match kind {
        TabKind::FileTree => WorkspaceTabConfig::FileTree {
            title,
            project_id,
            last_active_at_ms: Some(now_ms()),
        },
        TabKind::Device => WorkspaceTabConfig::Device {
            title,
            project_id,
            last_active_at_ms: Some(now_ms()),
        },
        TabKind::Computer => WorkspaceTabConfig::Computer {
            title,
            project_id,
            last_active_at_ms: Some(now_ms()),
        },
        TabKind::Settings => WorkspaceTabConfig::Settings {
            title,
            active_tab: None,
            last_active_at_ms: Some(now_ms()),
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKind {
    FileTree,
    Device,
    Computer,
    Settings,
}

/// Rows of the workspace `+` menu, without any menu or focus handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewTabItem {
    pub kind: NewTabKind,
    pub label: &'static str,
    pub shortcut: Option<&'static str>,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewTabKind {
    Chat,
    Files,
    Devices,
    Changes,
    Browser,
    Terminal,
    Computer,
}

fn kbd(mac: &'static str, other: &'static str) -> Option<&'static str> {
    Some(if cfg!(target_os = "macos") {
        mac
    } else {
        other
    })
}

/// Computer and Devices belong to a chat's server, so they are disabled
/// without one.
pub fn new_tab_items(has_chat: bool) -> Vec<NewTabItem> {
    let mut items = vec![
        NewTabItem {
            kind: NewTabKind::Chat,
            label: "Chat",
            shortcut: kbd("⌘N", "Ctrl+N"),
            enabled: true,
        },
        NewTabItem {
            kind: NewTabKind::Files,
            label: "Files",
            shortcut: None,
            enabled: true,
        },
    ];
    #[cfg(target_os = "macos")]
    items.push(NewTabItem {
        kind: NewTabKind::Devices,
        label: "Devices",
        shortcut: None,
        enabled: has_chat,
    });
    items.push(NewTabItem {
        kind: NewTabKind::Changes,
        label: "Changes",
        shortcut: None,
        enabled: has_chat,
    });
    #[cfg(not(target_os = "windows"))]
    items.push(NewTabItem {
        kind: NewTabKind::Browser,
        label: "Browser",
        shortcut: kbd("⇧⌘B", "Ctrl+Shift+B"),
        enabled: true,
    });
    items.push(NewTabItem {
        kind: NewTabKind::Terminal,
        label: "Terminal",
        shortcut: kbd("⇧⌘T", "Ctrl+Shift+T"),
        enabled: true,
    });
    #[cfg(target_os = "macos")]
    items.push(NewTabItem {
        kind: NewTabKind::Computer,
        label: "Computer",
        shortcut: None,
        enabled: has_chat,
    });
    items
}

/// A chat that has run has a timestamp newer than its creation; the server
/// remains the authority for locking a chat's folder once it started.
pub fn session_has_messages(sessions: &[SessionListItem], session_id: &str) -> bool {
    sessions
        .iter()
        .find(|session| session.id == session_id)
        .is_some_and(|session| session.updated_at > session.created_at)
}

/// Thinking levels a model supports, from live catalog data, then the saved
/// catalog, then the provider's defaults.
pub fn supported_thinking_levels_for_model(
    selected: Option<&SelectedModel>,
    providers: &[ProviderCatalogEntry],
    models: &HashMap<String, Vec<Model>>,
) -> Vec<ThinkingLevel> {
    let Some(selected) = selected else {
        return Vec::new();
    };
    for candidate in [
        models
            .get(&selected.provider)
            .and_then(|list| list.iter().find(|model| model.id == selected.model_id)),
        providers
            .iter()
            .find(|entry| entry.name == selected.provider)
            .and_then(|entry| {
                entry
                    .models
                    .iter()
                    .find(|model| model.id == selected.model_id)
            }),
    ] {
        if let Some(model) = candidate {
            let levels = console_core::model_thinking_levels(model);
            if !levels.is_empty() {
                return levels;
            }
        }
    }
    match selected.provider.to_ascii_lowercase().as_str() {
        "claude" => vec![
            ThinkingLevel::Low,
            ThinkingLevel::Medium,
            ThinkingLevel::High,
            ThinkingLevel::XHigh,
            ThinkingLevel::Max,
        ],
        "codex" | "openai" => vec![
            ThinkingLevel::None,
            ThinkingLevel::Minimal,
            ThinkingLevel::Low,
            ThinkingLevel::Medium,
            ThinkingLevel::High,
            ThinkingLevel::XHigh,
            ThinkingLevel::Max,
        ],
        "antigravity" | "google" => vec![
            ThinkingLevel::Minimal,
            ThinkingLevel::Low,
            ThinkingLevel::Medium,
            ThinkingLevel::High,
        ],
        _ => vec![
            ThinkingLevel::Low,
            ThinkingLevel::Medium,
            ThinkingLevel::High,
        ],
    }
}

/// The level a pane shows: explicit choice, then Low when supported, then the
/// first supported level.
pub fn effective_thinking_level(
    explicit: Option<ThinkingLevel>,
    supported: &[ThinkingLevel],
) -> Option<ThinkingLevel> {
    if explicit.is_some() {
        return explicit;
    }
    if supported.is_empty() {
        None
    } else if supported.contains(&ThinkingLevel::Low) {
        Some(ThinkingLevel::Low)
    } else {
        supported.first().copied()
    }
}

/// How a file tab is rendered. The server's classification wins over the
/// extension fallback when one was supplied by the file picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilePreviewKind {
    Text,
    Markdown,
    Html,
    RasterImage,
    Svg,
    Video,
    Audio,
    Pdf,
    Details,
}

impl FilePreviewKind {
    pub fn from_path(path: &str) -> Self {
        let extension = std::path::Path::new(path)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match extension.as_str() {
            "md" | "markdown" | "mdx" => Self::Markdown,
            "html" | "htm" => Self::Html,
            "svg" => Self::Svg,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "avif" => Self::RasterImage,
            "mp4" | "webm" | "mov" | "mkv" => Self::Video,
            "mp3" | "wav" | "ogg" | "flac" | "m4a" => Self::Audio,
            "pdf" => Self::Pdf,
            _ => Self::Text,
        }
    }

    pub fn from_server(kind: &str, path: &str) -> Self {
        match kind.to_ascii_lowercase().as_str() {
            "markdown" | "md" => Self::Markdown,
            "text" | "code" => Self::Text,
            "html" => Self::Html,
            "svg" => Self::Svg,
            "image" | "raster" => Self::RasterImage,
            "video" => Self::Video,
            "audio" => Self::Audio,
            "pdf" => Self::Pdf,
            "details" | "binary" => Self::Details,
            _ => Self::from_path(path),
        }
    }

    pub fn is_text(self) -> bool {
        matches!(self, Self::Text | Self::Markdown)
    }
}

impl From<&str> for FilePreviewKind {
    fn from(path: &str) -> Self {
        Self::from_path(path)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Audio,
    Pdf,
}

pub fn media_kind_for(kind: FilePreviewKind) -> Option<MediaKind> {
    match kind {
        FilePreviewKind::Video => Some(MediaKind::Video),
        FilePreviewKind::Audio => Some(MediaKind::Audio),
        FilePreviewKind::Pdf => Some(MediaKind::Pdf),
        _ => None,
    }
}

pub fn is_html_path(path: &str) -> bool {
    FilePreviewKind::from_path(path) == FilePreviewKind::Html
}

/// Viewer keys are raw paths or `file:`/`diff:`/`md:`-prefixed paths; run
/// output is keyed by `run:<script id>`.
pub fn viewer_key_is_open(key: &str, open: &HashSet<String>) -> bool {
    open.contains(key)
        || ["file:", "diff:", "md:"]
            .iter()
            .find_map(|prefix| key.strip_prefix(prefix))
            .is_some_and(|path| open.contains(path))
}

pub fn run_key_is_live(key: &str, live: &HashSet<String>) -> bool {
    key.strip_prefix("run:").is_some_and(|id| live.contains(id))
}

pub fn open_file_paths_everywhere(root: &WorkspaceNode, desks: &DeskMap) -> HashSet<String> {
    let mut open: HashSet<String> = super::panes::open_file_paths(root).into_iter().collect();
    for desk in desks.values() {
        open.extend(super::panes::open_file_paths(desk));
    }
    open
}

pub fn file_path_is_open(path: &str, root: &WorkspaceNode, desks: &DeskMap) -> bool {
    open_file_paths_everywhere(root, desks).contains(path)
}

/// Non-view caches kept per file path, bounded by `trim`.
#[derive(Clone, Debug, Default)]
pub struct FileCaches {
    pub contents: HashMap<String, String>,
    pub errors: HashMap<String, String>,
    pub image_bytes: HashMap<String, Vec<u8>>,
    pub diffs: HashMap<String, (DiffResult, String)>,
    pub etags: HashMap<String, String>,
    pub viewer_keys: HashSet<String>,
}

impl FileCaches {
    /// A dirty editor keeps its state: its unsaved text has no copy on disk.
    pub fn evict(&mut self, path: &str, dirty: bool) {
        self.contents.remove(path);
        self.errors.remove(path);
        self.image_bytes.remove(path);
        self.diffs.remove(path);
        if !dirty {
            self.etags.remove(path);
            self.viewer_keys.remove(path);
            for prefix in ["file:", "diff:", "md:"] {
                self.viewer_keys.remove(&format!("{prefix}{path}"));
            }
        }
    }

    pub fn trim(&mut self, open: &HashSet<String>, live_runs: &HashSet<String>, max: usize) {
        let over = self.contents.len() > max
            || self.image_bytes.len() > max
            || self.diffs.len() > max
            || self.viewer_keys.len() > max;
        if !over {
            return;
        }
        self.contents.retain(|path, _| open.contains(path));
        self.image_bytes.retain(|path, _| open.contains(path));
        self.diffs.retain(|path, _| open.contains(path));
        self.etags.retain(|path, _| open.contains(path));
        self.viewer_keys
            .retain(|key| viewer_key_is_open(key, open) || run_key_is_live(key, live_runs));
    }
}

#[derive(Clone, Debug)]
pub struct FetchedFile {
    pub content: String,
    pub etag: Option<String>,
}

pub async fn fetch_file(client: &ConsoleClient, path: &str) -> Result<FetchedFile, String> {
    let file = client
        .fs
        .read_file_with_etag(path)
        .await
        .map_err(|error| error.to_string())?;
    Ok(FetchedFile {
        content: file.content.content,
        etag: file.etag,
    })
}

pub async fn fetch_file_bytes(
    client: &ConsoleClient,
    path: &str,
) -> Result<(Vec<u8>, String), String> {
    client
        .fs
        .read_file_bytes(path)
        .await
        .map_err(|error| error.to_string())
}

/// Resolve a diff from an explicit patch, a recorded turn change, then the
/// working tree, always against the pane's own checkout.
pub async fn fetch_diff(
    client: &ConsoleClient,
    cwd: Option<&str>,
    path: &str,
    diff_override: Option<String>,
    session_id: Option<&str>,
    turn_index: Option<u32>,
) -> (DiffResult, String) {
    let mut raw = diff_override
        .filter(|diff| !diff.trim().is_empty())
        .unwrap_or_default();
    if raw.trim().is_empty()
        && let (Some(id), Some(turn)) = (session_id, turn_index)
        && let Ok(text) = client
            .sessions
            .get_change_diff(id, path, u64::from(turn))
            .await
    {
        raw = text;
    }
    if raw.trim().is_empty()
        && let Ok(response) = client.git.get_diff(cwd, Some(path), None).await
    {
        raw = response.diff;
    }
    let parsed = if raw.trim().is_empty() {
        DiffResult::default()
    } else {
        parse_unified_diff(&raw)
    };
    (parsed, raw)
}

pub async fn session_changes(
    client: &ConsoleClient,
    session_id: &str,
) -> Result<Vec<SessionFileChange>, String> {
    client
        .sessions
        .get_changes_without_diff(session_id)
        .await
        .map_err(|error| error.to_string())
}

/// Resolve a bare transcript file name through a server-side search. The
/// search is fuzzy; keep only files actually named `name`.
pub async fn resolve_bare_file(
    client: &ConsoleClient,
    name: &str,
    root: Option<&str>,
    cwd: Option<&str>,
) -> Option<String> {
    let found = client
        .assist
        .search_files(None, name, root, false)
        .await
        .ok()?
        .items;
    let mut candidates: Vec<String> = found
        .into_iter()
        .filter(|item| !item.is_dir)
        .map(|item| item.absolute_path)
        .filter(|path| {
            std::path::Path::new(path)
                .file_name()
                .and_then(|part| part.to_str())
                .is_some_and(|part| part.eq_ignore_ascii_case(name))
        })
        .collect();
    candidates.sort_by_key(|path| {
        let under_cwd = cwd.is_some_and(|cwd| path.starts_with(cwd));
        (!under_cwd, path.len())
    });
    candidates.into_iter().next()
}

/// Row metadata for a queued prompt, used by the pane's transcript footer.
pub fn queued_prompt_preview(prompt: &QueuedPrompt) -> String {
    let text = prompt.prompt.trim();
    text.lines().next().unwrap_or(text).to_owned()
}
