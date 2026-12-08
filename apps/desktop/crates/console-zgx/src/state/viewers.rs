//! Viewer state: file/diff caches, browser and terminal tabs, review data,
//! annotations, and staged file comments.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use console_core::{
    BrowserElementAnnotation, ChangesRow, DiffResult, GitCommit, GitFileEntry, LeafPaneNode,
    WorkspaceTabConfig, git_change_rows,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ContentFingerprint {
    pub len: usize,
    pub hash: u64,
}

pub fn fingerprint(content: &str) -> ContentFingerprint {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    ContentFingerprint {
        len: content.len(),
        hash: hasher.finish(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct ViewerCache<T> {
    entries: HashMap<String, (ContentFingerprint, T)>,
}

impl<T: Clone> ViewerCache<T> {
    pub fn get(&self, path: &str, content: &str) -> Option<T> {
        let current = fingerprint(content);
        self.entries
            .get(path)
            .filter(|(cached, _)| *cached == current)
            .map(|(_, value)| value.clone())
    }

    pub fn stale(&self, path: &str, content: &str) -> Option<T> {
        let current = fingerprint(content);
        self.entries
            .get(path)
            .filter(|(cached, _)| *cached != current)
            .map(|(_, value)| value.clone())
    }

    pub fn insert(&mut self, path: impl Into<String>, content: &str, value: T) {
        self.entries
            .insert(path.into(), (fingerprint(content), value));
    }

    pub fn refresh(&mut self, path: &str, content: &str, value: T) {
        if let Some(entry) = self.entries.get_mut(path) {
            *entry = (fingerprint(content), value);
        }
    }

    pub fn remove(&mut self, path: &str) -> Option<T> {
        self.entries.remove(path).map(|(_, value)| value)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[derive(Clone, Debug, Default)]
pub struct DiffFingerprint {
    pub len: usize,
    pub hash: u64,
}

pub fn diff_fingerprint(raw_diff: &str, diff: &DiffResult) -> DiffFingerprint {
    let mut hasher = DefaultHasher::new();
    raw_diff.hash(&mut hasher);
    diff.lines.len().hash(&mut hasher);
    DiffFingerprint {
        len: raw_diff.len() + diff.lines.len(),
        hash: hasher.finish(),
    }
}

pub fn default_browser_title(url: &str) -> String {
    let without_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let title = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_scheme);
    if title.is_empty() {
        url.to_owned()
    } else {
        title.to_owned()
    }
}

#[derive(Clone, Debug)]
pub struct BrowserTabInfo {
    pub browser_id: String,
    pub url: String,
    pub title: String,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
}

pub fn new_browser_tab(
    browser_id: impl Into<String>,
    url: Option<String>,
    owner_session: Option<String>,
    project_key: Option<String>,
    now_ms: i64,
) -> WorkspaceTabConfig {
    let browser_id = browser_id.into();
    WorkspaceTabConfig::Browser {
        browser_id: browser_id.clone(),
        url: url.clone().unwrap_or_default(),
        title: url
            .as_deref()
            .map(default_browser_title)
            .unwrap_or_else(|| "New Tab".into()),
        session_id: owner_session,
        project_id: project_key,
        last_active_at_ms: Some(now_ms),
    }
}

pub fn terminal_tab(
    terminal_id: impl Into<String>,
    project_id: Option<String>,
    now_ms: i64,
) -> WorkspaceTabConfig {
    WorkspaceTabConfig::Terminal {
        terminal_id: terminal_id.into(),
        title: "Terminal".to_owned(),
        project_id,
        last_active_at_ms: Some(now_ms),
    }
}

pub fn next_terminal_id(now_ms: i64, existing_count: usize) -> String {
    format!("term-{now_ms}-{existing_count}")
}

pub fn next_browser_id(now_ms: i64, existing_count: usize) -> String {
    format!("browser-{now_ms}-{existing_count}")
}

pub fn active_tab(leaf: &LeafPaneNode) -> Option<&WorkspaceTabConfig> {
    let id = leaf.active_tab_id.as_deref()?;
    leaf.tabs.iter().find(|tab| tab.id() == id)
}

/// Update a browser tab's title/url after the view reports a navigation.
pub fn update_browser_tab(
    tabs: &mut [WorkspaceTabConfig],
    browser_id: &str,
    title: &str,
    url: &str,
) -> bool {
    let mut changed = false;
    for tab in tabs {
        if let WorkspaceTabConfig::Browser {
            browser_id: id,
            title: current_title,
            url: current_url,
            ..
        } = tab
            && id == browser_id
            && (*current_title != title || *current_url != url)
        {
            *current_title = title.to_owned();
            *current_url = url.to_owned();
            changed = true;
        }
    }
    changed
}

pub fn update_terminal_title(
    tabs: &mut [WorkspaceTabConfig],
    terminal_id: &str,
    title: &str,
) -> bool {
    let mut changed = false;
    for tab in tabs {
        if let WorkspaceTabConfig::Terminal {
            terminal_id: id,
            title: current,
            ..
        } = tab
            && id == terminal_id
            && *current != title
        {
            *current = title.to_owned();
            changed = true;
        }
    }
    changed
}

pub fn active_tab_of_kind(
    leaves: &[LeafPaneNode],
    settings_open: bool,
    matches: impl Fn(&WorkspaceTabConfig) -> Option<String>,
) -> HashSet<String> {
    if settings_open {
        return HashSet::new();
    }
    leaves
        .iter()
        .filter_map(|leaf| active_tab(leaf))
        .filter_map(matches)
        .collect()
}

pub fn browser_ids(leaves: &[LeafPaneNode], settings_open: bool) -> HashSet<String> {
    active_tab_of_kind(leaves, settings_open, |tab| match tab {
        WorkspaceTabConfig::Browser { browser_id, .. } => Some(browser_id.clone()),
        _ => None,
    })
}

pub fn media_paths(
    leaves: &[LeafPaneNode],
    settings_open: bool,
    is_media: impl Fn(&str) -> bool,
) -> HashSet<String> {
    if settings_open {
        return HashSet::new();
    }
    leaves
        .iter()
        .filter_map(|leaf| active_tab(leaf))
        .filter_map(|tab| match tab {
            WorkspaceTabConfig::File { path, .. } if is_media(path) => Some(path.clone()),
            _ => None,
        })
        .collect()
}

pub fn pane_hosting_tab(
    leaves: &[LeafPaneNode],
    active_pane_id: Option<&str>,
    tab_id: &str,
) -> Option<String> {
    let hosts = |leaf: &LeafPaneNode| leaf.tabs.iter().any(|tab| tab.id() == tab_id);
    if let Some(active) = active_pane_id
        && leaves.iter().any(|leaf| leaf.id == active && hosts(leaf))
    {
        return Some(active.to_owned());
    }
    leaves
        .iter()
        .find(|leaf| hosts(leaf))
        .map(|leaf| leaf.id.clone())
}

pub const SEARCH_DEBOUNCE_MS: u64 = 220;

#[derive(Clone, Debug, Default)]
pub struct ChangesReviewState {
    pub selection: HashMap<String, Option<String>>,
    pub expanded: HashMap<String, HashSet<String>>,
    pub status: HashMap<String, Vec<GitFileEntry>>,
    pub commit_files: HashMap<String, Vec<GitFileEntry>>,
    pub rows: HashMap<String, Vec<ChangesRow>>,
    pub diffs: HashMap<String, String>,
    pub diff_errors: HashSet<String>,
    pub commits: HashMap<String, Vec<GitCommit>>,
    pub paging: HashMap<String, (Option<String>, bool)>,
    pub query: String,
    search_seq: u64,
    pub watching_status: Option<String>,
    pub watching_commits: Option<String>,
}

impl ChangesReviewState {
    pub fn checkout_key(server_id: Option<&str>, repo_path: &str) -> String {
        format!("{}\n{repo_path}", server_id.unwrap_or("local"))
    }

    pub fn rows_key(tab_id: &str, commit: Option<&str>) -> String {
        format!("{tab_id}|{}", commit.unwrap_or("worktree"))
    }

    pub fn diff_key(tab_id: &str, commit: Option<&str>, path: &str) -> String {
        format!("{tab_id}|{}|{path}", commit.unwrap_or("worktree"))
    }

    pub fn history_key(checkout_key: &str, query: &str) -> String {
        format!("{checkout_key}\0{}", query.trim())
    }

    pub fn title(commit: Option<&str>, commits: &[GitCommit]) -> String {
        let label = match commit {
            None => "Working tree".to_owned(),
            Some(sha) => commits
                .iter()
                .find(|c| c.sha == sha)
                .map(|c| c.subject.clone())
                .unwrap_or_else(|| sha.chars().take(7).collect()),
        };
        format!("Changes: {label}")
    }

    pub fn selected_commit(&self, session_id: &str) -> Option<String> {
        self.selection.get(session_id).cloned().flatten()
    }

    pub fn select_commit(&mut self, session_id: impl Into<String>, commit: Option<String>) {
        self.selection.insert(session_id.into(), commit);
    }

    pub fn toggle_expanded(&mut self, tab_id: &str, path: &str) {
        let set = self.expanded.entry(tab_id.to_owned()).or_default();
        if !set.remove(path) {
            set.insert(path.to_owned());
        }
    }

    pub fn set_status(&mut self, checkout_key: impl Into<String>, files: Vec<GitFileEntry>) {
        self.status.insert(checkout_key.into(), files);
    }

    pub fn set_rows(&mut self, key: impl Into<String>, files: &[GitFileEntry], repo_path: &str) {
        self.rows
            .insert(key.into(), git_change_rows(files, Some(repo_path)));
    }

    pub fn set_commit_files(&mut self, key: impl Into<String>, files: Vec<GitFileEntry>) {
        self.commit_files.insert(key.into(), files);
    }

    pub fn set_diff(&mut self, key: impl Into<String>, diff: String) {
        let key = key.into();
        self.diff_errors.remove(&key);
        self.diffs.insert(key, diff);
    }

    pub fn fail_diff(&mut self, key: impl Into<String>) {
        self.diff_errors.insert(key.into());
    }

    pub fn invalidate_diffs(&mut self, tab_ids: &[String]) {
        if tab_ids.is_empty() {
            return;
        }
        let stale = |key: &String| {
            tab_ids
                .iter()
                .any(|tab_id| key.starts_with(&format!("{tab_id}|")))
        };
        self.diffs.retain(|key, _| !stale(key));
        self.diff_errors.retain(|key| !stale(key));
    }

    pub fn set_commits(
        &mut self,
        key: impl Into<String>,
        commits: Vec<GitCommit>,
        cursor: Option<String>,
        has_more: bool,
    ) {
        let key = key.into();
        self.commits.insert(key.clone(), commits);
        self.paging.insert(key, (cursor, has_more));
    }

    pub fn append_commits(
        &mut self,
        key: &str,
        commits: Vec<GitCommit>,
        cursor: Option<String>,
        has_more: bool,
    ) {
        self.commits
            .entry(key.to_owned())
            .or_default()
            .extend(commits);
        self.paging.insert(key.to_owned(), (cursor, has_more));
    }

    pub fn paging(&self, key: &str) -> Option<(Option<String>, bool)> {
        self.paging.get(key).cloned()
    }

    pub fn begin_search(&mut self) -> u64 {
        self.search_seq = self.search_seq.wrapping_add(1);
        self.search_seq
    }

    pub fn is_current_search(&self, seq: u64) -> bool {
        self.search_seq == seq
    }

    pub fn apply_search(&mut self, query: String) {
        self.query = query.trim().to_owned();
    }

    pub fn is_watching(&self, checkout: &str, key: &str) -> bool {
        self.watching_status.as_deref() == Some(checkout)
            || self.watching_commits.as_deref() == Some(key)
    }

    pub fn trim(&mut self, live: &HashSet<String>) {
        self.status.retain(|key, _| live.contains(key));
        self.commit_files.retain(|key, _| {
            key.split_once('\n')
                .is_none_or(|(checkout, _)| live.contains(checkout))
        });
        self.commits.retain(|key, _| live.contains(key));
        self.paging.retain(|key, _| live.contains(key));
        if self
            .watching_status
            .as_deref()
            .is_some_and(|watched| !live.contains(watched))
        {
            self.watching_status = None;
        }
        if self
            .watching_commits
            .as_deref()
            .is_some_and(|watched| !live.contains(watched))
        {
            self.watching_commits = None;
        }
    }
}

#[derive(Clone, Debug)]
pub struct AnnotationChip {
    pub id: String,
    pub label: String,
    pub tooltip: String,
}

pub fn format_selector_label(selector: &str) -> String {
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let leaf = trimmed
        .rsplit_once(['>', '+', '~', ' '])
        .map(|(_, last)| last.trim())
        .unwrap_or(trimmed);
    if leaf.starts_with('#') {
        return leaf.to_owned();
    }
    let (base_and_classes, pseudo) = leaf.split_once(':').unwrap_or((leaf, ""));
    let mut parts = base_and_classes.split('.').filter(|s| !s.is_empty());
    let mut out = String::new();
    if !base_and_classes.starts_with('.')
        && let Some(tag) = parts.next()
    {
        out.push_str(tag);
    }
    if let Some(class) = parts.next() {
        out.push('.');
        out.push_str(class);
    }
    if !pseudo.is_empty() {
        out.push(':');
        out.push_str(pseudo);
    }
    if out.is_empty() { leaf.to_owned() } else { out }
}

fn annotation_target(annotation: &BrowserElementAnnotation) -> String {
    match (&annotation.component_name, &annotation.source_location) {
        (Some(component), Some(source)) => format!("<{component} />  •  {source}"),
        (Some(component), None) => format!("<{component} />"),
        (None, Some(source)) => source.clone(),
        (None, None) => annotation.selector.clone(),
    }
}

pub fn annotation_chip(annotation: &BrowserElementAnnotation) -> AnnotationChip {
    let label = match (&annotation.component_name, &annotation.source_location) {
        (Some(component), Some(source)) => format!("<{component} />  •  {source}"),
        (Some(component), None) => format!("<{component} />"),
        (None, Some(source)) => source.clone(),
        (None, None) => format_selector_label(&annotation.selector),
    };
    let target = annotation_target(annotation);
    let tooltip = if annotation.user_comment.trim().is_empty() {
        target
    } else {
        format!("{target}\n{}", annotation.user_comment.trim())
    };
    AnnotationChip {
        id: annotation.id.clone(),
        label,
        tooltip,
    }
}

#[derive(Clone, Debug, Default)]
pub struct AnnotationState {
    by_pane: HashMap<String, Vec<BrowserElementAnnotation>>,
    history_draft: HashMap<String, Vec<BrowserElementAnnotation>>,
}

impl AnnotationState {
    pub fn annotations(&self, pane_id: &str) -> Vec<BrowserElementAnnotation> {
        self.by_pane.get(pane_id).cloned().unwrap_or_default()
    }

    pub fn set(&mut self, pane_id: &str, items: Vec<BrowserElementAnnotation>) {
        if items.is_empty() {
            self.by_pane.remove(pane_id);
        } else {
            self.by_pane.insert(pane_id.to_owned(), items);
        }
    }

    pub fn append(&mut self, pane_id: &str, mut items: Vec<BrowserElementAnnotation>) {
        if !items.is_empty() {
            self.by_pane
                .entry(pane_id.to_owned())
                .or_default()
                .append(&mut items);
        }
    }

    pub fn remove(&mut self, pane_id: &str, index: usize) -> Option<BrowserElementAnnotation> {
        let removed = self
            .by_pane
            .get_mut(pane_id)
            .and_then(|items| (index < items.len()).then(|| items.remove(index)));
        if self
            .by_pane
            .get(pane_id)
            .is_some_and(|items| items.is_empty())
        {
            self.by_pane.remove(pane_id);
        }
        removed
    }

    pub fn chips(&self, pane_id: &str) -> Vec<AnnotationChip> {
        self.annotations(pane_id)
            .iter()
            .map(annotation_chip)
            .collect()
    }

    pub fn restore_recalled(
        &mut self,
        pane_id: &str,
        message_annotations: Option<Vec<BrowserElementAnnotation>>,
        is_draft: bool,
    ) {
        if is_draft {
            let parked = self.history_draft.remove(pane_id).unwrap_or_default();
            self.set(pane_id, parked);
            return;
        }
        if !self.history_draft.contains_key(pane_id) {
            self.history_draft
                .insert(pane_id.to_owned(), self.annotations(pane_id));
        }
        if let Some(annotations) = message_annotations {
            self.set(pane_id, annotations);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileCommentState {
    Draft,
    Added,
    Editing,
}

#[derive(Clone, Debug)]
pub struct FileComment {
    pub id: u64,
    pub server_id: Option<String>,
    pub old_side: bool,
    pub staged_session_id: Option<String>,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub text: String,
    pub state: FileCommentState,
    pub focus_pending: bool,
}

impl FileComment {
    pub fn is_staged_for(&self, session_key: &str) -> bool {
        self.staged_session_id.as_deref() == Some(session_key)
    }

    pub fn label(&self) -> String {
        let name = std::path::Path::new(&self.path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&self.path);
        if self.start_line == self.end_line {
            format!("{name} {}", self.start_line)
        } else {
            format!("{name} {}-{}", self.start_line, self.end_line)
        }
    }
}

pub fn comment_lines(start_line: u32, end_line: u32) -> String {
    if start_line == end_line {
        start_line.to_string()
    } else {
        format!("{start_line}–{end_line}")
    }
}

pub fn format_comment_block(path: &str, lines: &str, text: &str) -> String {
    format!(
        "<file_comment path=\"{}\" lines=\"{lines}\">\n{text}\n</file_comment>",
        path.replace('"', "&quot;")
    )
}

pub fn display_path(path: &str, project_root: Option<&str>) -> String {
    project_root
        .and_then(|root| std::path::Path::new(path).strip_prefix(root).ok())
        .map(|relative| relative.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

pub fn comment_snippet_from_file(content: &str, start: u32, end: u32) -> String {
    let take = (end.saturating_sub(start) + 1).min(3) as usize;
    content
        .lines()
        .skip(start.saturating_sub(1) as usize)
        .take(take)
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(240)
        .collect()
}

pub fn comment_snippet_from_diff(
    lines: &[console_core::DiffLine],
    old_side: bool,
    start: u32,
    end: u32,
) -> String {
    let take = (end.saturating_sub(start) + 1).min(3) as usize;
    lines
        .iter()
        .filter(|line| {
            let number = if old_side { line.old_no } else { line.new_no };
            number.is_some_and(|n| n as u32 >= start && n as u32 <= end)
        })
        .take(take)
        .map(|line| line.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(240)
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct FileCommentStore {
    by_pane: HashMap<String, Vec<FileComment>>,
    pending_staged: HashMap<String, Vec<(String, String)>>,
}

impl FileCommentStore {
    pub fn comments(&self, pane_id: &str) -> &[FileComment] {
        self.by_pane
            .get(pane_id)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub fn comments_mut(&mut self, pane_id: &str) -> &mut Vec<FileComment> {
        self.by_pane.entry(pane_id.to_owned()).or_default()
    }

    pub fn staged_prompt(
        &self,
        session_key: &str,
        pane_ids: &[String],
        path_for: impl Fn(&str, &str) -> String,
    ) -> String {
        let mut blocks = Vec::new();
        let mut seen = HashSet::new();
        for pane_id in pane_ids {
            let Some(comments) = self.by_pane.get(pane_id) else {
                continue;
            };
            for comment in comments {
                if !comment.is_staged_for(session_key) || comment.state == FileCommentState::Draft {
                    continue;
                }
                if let Some(server_id) = comment.server_id.as_deref()
                    && !seen.insert(server_id)
                {
                    continue;
                }
                let text = comment.text.trim();
                if text.is_empty() {
                    continue;
                }
                let mut lines = comment_lines(comment.start_line, comment.end_line);
                if comment.old_side {
                    lines.push_str(" (before the change)");
                }
                blocks.push(format_comment_block(
                    &path_for(pane_id, &comment.path),
                    &lines,
                    text,
                ));
            }
        }
        blocks.join("\n\n")
    }

    pub fn clear_staged(&mut self, session_key: &str, pane_ids: &[String]) {
        for pane_id in pane_ids {
            if let Some(comments) = self.by_pane.get_mut(pane_id) {
                for comment in comments {
                    if comment.is_staged_for(session_key) {
                        comment.staged_session_id = None;
                    }
                }
            }
        }
    }

    pub fn merge_prompt(
        &mut self,
        session_key: &str,
        pane_ids: &[String],
        prompt: &str,
        path_for: impl Fn(&str, &str) -> String,
    ) -> String {
        let comments = self.staged_prompt(session_key, pane_ids, path_for);
        let prompt = prompt.trim();
        let merged = match (prompt.is_empty(), comments.is_empty()) {
            (true, _) => comments.clone(),
            (_, true) => prompt.to_owned(),
            _ => format!("{prompt}\n\n{comments}"),
        };
        if !comments.is_empty() && !merged.trim().is_empty() {
            self.clear_staged(session_key, pane_ids);
        }
        merged
    }

    pub fn toggle_staged(&mut self, pane_id: &str, comment_id: u64, target_session: &str) {
        let Some(comment) = self
            .by_pane
            .get_mut(pane_id)
            .and_then(|comments| comments.iter_mut().find(|c| c.id == comment_id))
        else {
            return;
        };
        if comment.state == FileCommentState::Draft {
            return;
        }
        let next = if comment.is_staged_for(target_session) {
            None
        } else {
            Some(target_session.to_owned())
        };
        comment.staged_session_id = next.clone();
        if let Some(server_id) = comment.server_id.clone() {
            for comments in self.by_pane.values_mut() {
                for copy in comments {
                    if copy.server_id.as_deref() == Some(server_id.as_str()) {
                        copy.staged_session_id = next.clone();
                    }
                }
            }
        }
    }

    pub fn carry_staged(&mut self, closing_pane: &str, target_pane: &str) -> bool {
        let Some(closing) = self.by_pane.get(closing_pane) else {
            return false;
        };
        let staged: Vec<(String, String)> = closing
            .iter()
            .filter(|comment| comment.state != FileCommentState::Draft)
            .filter_map(|comment| {
                Some((
                    comment.server_id.clone()?,
                    comment.staged_session_id.clone()?,
                ))
            })
            .collect();
        if staged.is_empty() || closing_pane == target_pane {
            return false;
        }
        self.pending_staged
            .entry(target_pane.to_owned())
            .or_default()
            .extend(staged);
        true
    }

    pub fn take_pending_staged(&mut self, pane_id: &str) -> Vec<(String, String)> {
        self.pending_staged.remove(pane_id).unwrap_or_default()
    }
}

impl super::AppState {
    pub async fn load_diff(&self, path: &str, turn_index: Option<u32>) {
        let already = self.loading_diffs.with_untracked(|set| set.contains(path));
        if already {
            return;
        }
        let selected = self.selected_session.get();
        let Some(server) = selected
            .as_deref()
            .and_then(|id| self.server_for_session(id))
            .or_else(|| self.servers.first().cloned())
        else {
            return;
        };
        self.loading_diffs.update(|set| {
            set.insert(path.to_owned());
        });
        let client = super::sessions::client(&server);
        let result = if let (Some(session_id), Some(turn)) = (selected.as_deref(), turn_index) {
            client
                .sessions
                .get_change_diff(session_id, path, u64::from(turn))
                .await
                .map_err(|err| err.to_string())
        } else {
            let cwd = selected.as_deref().and_then(|id| {
                self.sessions.with_untracked(|sessions| {
                    sessions
                        .iter()
                        .find(|s| s.id == id)
                        .map(|s| s.cwd.clone())
                })
            });
            client
                .git
                .get_diff(cwd.as_deref(), Some(path), None)
                .await
                .map(|d| d.diff)
                .map_err(|err| err.to_string())
        };
        self.open_diffs.update(|map| {
            map.insert(path.to_owned(), result);
        });
        self.loading_diffs.update(|set| {
            set.remove(path);
        });
    }
}
