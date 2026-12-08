//! The right-hand inspector's hierarchical project file tree, mirroring the
//! GPUI `inspector/file_tree.rs`.
//!
//! Adaptations for zgx: the tree is virtualized with [`virtual_list`] (zgx has
//! no tracked scroll container), the HTML file context menu uses zgx's
//! `context_menu` builder, and the shared Git badge rules are reproduced here
//! because console-zgx does not depend on console-shared (the desktop and
//! Android clients share those rules; keep this copy in step with
//! `console-shared/src/git_badges.rs`).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use console_core::types::{FsTreeEntry, GitFileEntry};
use zgx::{
    compose::{Context, View, prelude::*, virtual_list},
    cursor::Cursor,
    reactive::Signal,
    theme::token,
};

use crate::icons::{FileTypeIcon, IconName, app_icon, file_type_color_icon};

// ---------------------------------------------------------------------------
// Git badges (mirror of console-shared/src/git_badges.rs)
// ---------------------------------------------------------------------------

/// A file's Git state, ordered by how loudly a folder reports it: a folder
/// holding a deleted file and a new one shows the deletion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GitBadge {
    Untracked,
    Added,
    Renamed,
    Modified,
    Deleted,
    Conflict,
}

/// How loudly a badge reports itself; the palette is this client's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitBadgeRole {
    Success,
    Warning,
    Danger,
    Muted,
}

impl GitBadge {
    /// Maps the server's status code (`M`/`A`/`D`/`R`/`U`/`?`); anything else
    /// gets no badge rather than a guess.
    pub fn from_code(code: &str) -> Option<Self> {
        Some(match code {
            "?" => Self::Untracked,
            "A" => Self::Added,
            "R" | "C" => Self::Renamed,
            "M" => Self::Modified,
            "D" => Self::Deleted,
            "U" => Self::Conflict,
            _ => return None,
        })
    }

    /// The letter drawn beside the file.
    pub fn label(self) -> &'static str {
        match self {
            Self::Untracked => "?",
            Self::Added => "A",
            Self::Renamed => "R",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Conflict => "!",
        }
    }

    pub fn role(self) -> GitBadgeRole {
        match self {
            Self::Untracked | Self::Added => GitBadgeRole::Success,
            Self::Renamed => GitBadgeRole::Muted,
            Self::Modified => GitBadgeRole::Warning,
            Self::Deleted | Self::Conflict => GitBadgeRole::Danger,
        }
    }
}

/// The color a badge is drawn in: the role the shared rules give it, mapped
/// onto the zgx console theme. Warning and danger share the badge red — the
/// theme has no separate warning token.
pub fn git_badge_color(badge: GitBadge) -> &'static str {
    match badge.role() {
        GitBadgeRole::Success => "console.success",
        GitBadgeRole::Warning | GitBadgeRole::Danger => "console.badge",
        GitBadgeRole::Muted => "console.text_tertiary",
    }
}

/// One changed file, as the badge logic needs it.
struct ChangedFile<'a> {
    path: &'a str,
    status: &'a str,
}

/// Git badge per absolute path, with every changed file's ancestors carrying
/// the strongest badge beneath them (VS Code's folder tinting). The walk up
/// from a file stops at the first ancestor already showing an equal or
/// stronger badge: that ancestor's own ancestors were raised to at least that
/// level when it was set, so the rest of the chain cannot change.
pub fn aggregate_git_badges(changes: &[GitFileEntry]) -> HashMap<String, GitBadge> {
    let files: Vec<ChangedFile<'_>> = changes
        .iter()
        .map(|change| ChangedFile {
            path: &change.path,
            status: &change.status,
        })
        .collect();
    let mut badges: HashMap<String, GitBadge> = HashMap::with_capacity(files.len() * 2);
    for file in &files {
        let Some(badge) = GitBadge::from_code(file.status) else {
            continue;
        };
        match badges.get_mut(file.path) {
            Some(existing) => *existing = (*existing).max(badge),
            None => {
                badges.insert(file.path.to_owned(), badge);
            }
        }
        for ancestor in Path::new(file.path).ancestors().skip(1) {
            if ancestor.file_name().is_none() {
                break;
            }
            let Some(path) = ancestor.to_str() else {
                break;
            };
            if let Some(existing) = badges.get_mut(path) {
                if *existing >= badge {
                    break;
                }
                *existing = badge;
            } else {
                badges.insert(path.to_owned(), badge);
            }
        }
    }
    badges
}

// ---------------------------------------------------------------------------
// File type icons
// ---------------------------------------------------------------------------

/// The file-type icon for a file name, from its extension. Mirrors the GPUI
/// `file_icons::file_icon_for_name` table for the extensions the server sends;
/// anything else falls back to the plain file glyph.
pub fn file_icon_for_name(name: &str) -> FileTypeIcon {
    let extension = Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or(name)
        .to_ascii_lowercase();
    match extension.as_str() {
        "rs" => FileTypeIcon::Rust,
        "ts" | "tsx" | "mts" | "cts" => FileTypeIcon::Typescript,
        "js" | "jsx" | "mjs" | "cjs" => FileTypeIcon::Javascript,
        "json" | "jsonc" => FileTypeIcon::Json,
        "toml" => FileTypeIcon::Settings,
        "yaml" | "yml" => FileTypeIcon::Yaml,
        "md" | "markdown" => FileTypeIcon::Markdown,
        "py" => FileTypeIcon::Python,
        "go" => FileTypeIcon::Go,
        "java" => FileTypeIcon::Java,
        "kt" | "kts" => FileTypeIcon::Kotlin,
        "swift" => FileTypeIcon::Swift,
        "c" | "h" => FileTypeIcon::C,
        "cpp" | "cc" | "cxx" | "hpp" => FileTypeIcon::Cpp,
        "cs" => FileTypeIcon::Csharp,
        "rb" => FileTypeIcon::Ruby,
        "php" => FileTypeIcon::Php,
        "lua" => FileTypeIcon::Lua,
        "sh" | "bash" | "zsh" => FileTypeIcon::Console,
        "css" | "scss" | "sass" => FileTypeIcon::Css,
        "html" | "htm" => FileTypeIcon::Html,
        "xml" => FileTypeIcon::Xml,
        "sql" => FileTypeIcon::Database,
        "proto" => FileTypeIcon::Proto,
        "dockerfile" => FileTypeIcon::Docker,
        "lock" => FileTypeIcon::Lock,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "bmp" => FileTypeIcon::Image,
        "mp4" | "mov" | "webm" | "mkv" | "avi" => FileTypeIcon::Video,
        "mp3" | "wav" | "ogg" | "flac" | "m4a" => FileTypeIcon::Audio,
        "pdf" => FileTypeIcon::Pdf,
        "zip" | "tar" | "gz" | "7z" => FileTypeIcon::Zip,
        "txt" | "log" | "text" => FileTypeIcon::File,
        _ => FileTypeIcon::File,
    }
}

/// Render a file-type icon at `size`, following the parent's text colour.
pub fn file_icon(kind: FileTypeIcon, size: f32) -> View {
    file_type_color_icon(kind, size)
}

// ---------------------------------------------------------------------------
// Tree model
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct FileTreeNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    /// The server's preview classification, when it sent one.
    pub preview_kind: Option<String>,
    pub children: Vec<FileTreeNode>,
}

/// Build the hierarchical tree from the server's flat entry list: directories
/// first, then case-insensitive alphabetical, with roots at every path whose
/// parent is not itself an entry.
pub fn build_tree_from_entries(entries: &[FsTreeEntry]) -> Vec<FileTreeNode> {
    if entries.is_empty() {
        return Vec::new();
    }

    let mut all_paths: HashSet<&str> = HashSet::new();
    let mut children_by_parent: HashMap<String, Vec<FsTreeEntry>> = HashMap::new();

    for entry in entries {
        all_paths.insert(&entry.path);
        if let Some(parent) = Path::new(&entry.path).parent() {
            children_by_parent
                .entry(parent.to_string_lossy().to_string())
                .or_default()
                .push(entry.clone());
        }
    }

    // Sort every children list: directories first, then case-insensitive
    // alphabetical.
    for list in children_by_parent.values_mut() {
        list.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    }

    // Root entries are those whose parent directory is not in all_paths.
    let mut root_entries: Vec<FsTreeEntry> = entries
        .iter()
        .filter(|entry| {
            Path::new(&entry.path)
                .parent()
                .and_then(|parent| parent.to_str())
                .map(|parent| !all_paths.contains(parent))
                .unwrap_or(true)
        })
        .cloned()
        .collect();

    root_entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    fn assemble(
        entry: FsTreeEntry,
        children_by_parent: &HashMap<String, Vec<FsTreeEntry>>,
    ) -> FileTreeNode {
        let mut children = Vec::new();
        if entry.is_dir
            && let Some(child_entries) = children_by_parent.get(&entry.path)
        {
            for child in child_entries {
                children.push(assemble(child.clone(), children_by_parent));
            }
        }
        FileTreeNode {
            name: entry.name,
            path: entry.path,
            is_dir: entry.is_dir,
            preview_kind: entry.preview_kind,
            children,
        }
    }

    root_entries
        .into_iter()
        .map(|root| assemble(root, &children_by_parent))
        .collect()
}

/// The row the virtualized list paints for one visible node: the node plus the
/// depth it sits at.
#[derive(Clone)]
struct VisibleNode {
    node: FileTreeNode,
    depth: usize,
}

// ---------------------------------------------------------------------------
// FileTreeView
// ---------------------------------------------------------------------------

/// A hierarchical file tree with expandable folders, selection, name search
/// and Git badges. The zgx port virtualizes the visible rows at the fixed
/// 26-point row height; scroll position lives in the `offset` signal the
/// caller owns.
pub struct FileTreeView {
    tree: Rc<[FileTreeNode]>,
    expanded_folders: Rc<HashSet<String>>,
    selected_path: Option<String>,
    search_query: String,
    git_badges: Rc<HashMap<String, GitBadge>>,
    on_toggle_folder: Rc<dyn Fn(String) + 'static>,
    on_select_file: Rc<dyn Fn(String) + 'static>,
    on_open_browser: Option<Rc<dyn Fn(String) + 'static>>,
}

impl FileTreeView {
    pub fn new(
        tree: Rc<[FileTreeNode]>,
        expanded_folders: Rc<HashSet<String>>,
        selected_path: Option<String>,
        search_query: String,
        on_toggle_folder: Rc<dyn Fn(String) + 'static>,
        git_badges: Rc<HashMap<String, GitBadge>>,
        on_select_file: Rc<dyn Fn(String) + 'static>,
    ) -> Self {
        Self {
            tree,
            expanded_folders,
            selected_path,
            search_query,
            on_toggle_folder,
            git_badges,
            on_select_file,
            on_open_browser: None,
        }
    }

    /// HTML files offer an Open-in-browser entry; `None` falls back to the
    /// plain editor selection for both menu items.
    pub fn on_open_browser(mut self, handler: Option<Rc<dyn Fn(String) + 'static>>) -> Self {
        self.on_open_browser = handler;
        self
    }

    /// Depth-first walk of the expanded (or searched) tree, in paint order.
    fn visible_nodes(&self) -> Vec<VisibleNode> {
        let mut rows = Vec::new();
        let query_lower = self.search_query.to_lowercase();
        for node in self.tree.as_ref() {
            self.push_visible(node, 0, &query_lower, &mut rows);
        }
        rows
    }

    fn push_visible(
        &self,
        node: &FileTreeNode,
        depth: usize,
        query_lower: &str,
        rows: &mut Vec<VisibleNode>,
    ) {
        let matches_filter =
            self.search_query.is_empty() || node.name.to_lowercase().contains(query_lower);
        if matches_filter || node.is_dir {
            rows.push(VisibleNode {
                node: node.clone(),
                depth,
            });
        }
        if node.is_dir && (self.expanded_folders.contains(&node.path) || !query_lower.is_empty()) {
            for child in &node.children {
                self.push_visible(child, depth + 1, query_lower, rows);
            }
        }
    }

    fn render_row(&self, visible: &VisibleNode) -> View {
        let node = &visible.node;
        let depth = visible.depth;
        let is_expanded = self.expanded_folders.contains(&node.path);
        let is_selected = self.selected_path.as_deref() == Some(&node.path);
        let badge = self.git_badges.get(&node.path).copied();
        let status_color = badge.map(git_badge_color);

        let mut row = div()
            .id(format!("file-tree-item-{}", node.path))
            .flex()
            .flex_row()
            .justify_start()
            .items_center()
            .h(26.)
            .w_full()
            .px(8.)
            .pl(8. + depth as f32 * 14.)
            .rounded(4.)
            .cursor(Cursor::Pointer)
            .hover(|style| style.bg(token("console.overlay")))
            .when(is_selected, |style| {
                style.bg(token("console.overlay_strong"))
            })
            .on_click({
                let path = node.path.clone();
                let is_dir = node.is_dir;
                let on_toggle = self.on_toggle_folder.clone();
                let on_select = self.on_select_file.clone();
                move || {
                    if is_dir {
                        on_toggle(path.clone());
                    } else {
                        on_select(path.clone());
                    }
                }
            })
            .child(
                // Chevron slot: empty for files, so names line up.
                row()
                    .w(16.)
                    .shrink_0()
                    .items_center()
                    .justify_center()
                    .when(node.is_dir, |el| {
                        el.child(app_icon(
                            if is_expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            },
                            12.,
                        ))
                    }),
            )
            .child(
                row()
                    .mr(6.)
                    .shrink_0()
                    .items_center()
                    .child(if node.is_dir {
                        app_icon(
                            if is_expanded {
                                IconName::FolderOpen
                            } else {
                                IconName::Folder
                            },
                            14.,
                        )
                    } else {
                        file_icon(file_icon_for_name(&node.name), 14.)
                    }),
            )
            .child(
                div()
                    .grow()
                    .truncate()
                    .text_size(12.)
                    .when_some(status_color, |style, color| style.text_color(token(color)))
                    .when(!is_selected && status_color.is_none(), |style| {
                        style.text_color(token("console.text_secondary"))
                    })
                    .when(is_selected, |style| style.text_color(token("console.text")))
                    .child(node.name.clone()),
            );

        if let Some(badge) = badge {
            row = row.child(
                text(badge.label())
                    .w(14.)
                    .shrink_0()
                    .text_size(11.)
                    .text_color(token(git_badge_color(badge))),
            );
        }

        // HTML files open in the browser as well as the editor.
        let is_html = !node.is_dir
            && Path::new(&node.path)
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm")
                });
        if is_html {
            let path = node.path.clone();
            let on_browser = self.on_open_browser.clone();
            let on_select = self.on_select_file.clone();
            row = row.context_menu(move |_event| {
                let browser = menu_item("Open in browser");
                let editor = menu_item("Open in editor");
                let browser_path = path.clone();
                let editor_path = path.clone();
                let on_browser = on_browser.clone();
                let on_select = on_select.clone();
                let browser = if let Some(on_browser) = on_browser {
                    browser.on_click(move || on_browser(browser_path.clone()))
                } else {
                    let on_select = on_select.clone();
                    browser.on_click(move || on_select(browser_path.clone()))
                };
                let on_select = on_select.clone();
                vec![
                    browser,
                    editor.on_click(move || on_select(editor_path.clone())),
                ]
            });
        }

        row
    }

    /// The tree, virtualized at the fixed 26-point row height. `offset` is the
    /// caller's bidirectional logical-pixel scroll position.
    pub fn render(self, offset: Signal<f32>) -> View {
        let view = Rc::new(self);
        let rows = Rc::new(view.visible_nodes());
        let count_rows = rows.clone();
        let build_rows = rows.clone();
        let build_view = view.clone();
        let count = move || count_rows.len();
        // Keys are row indexes: the visible list is rebuilt per frame, so a
        // key carries no state worth keeping.
        let key = move |index: usize| index;
        let build =
            move |_index_signal: Signal<usize>, index: usize, _key: &mut Context| match build_rows
                .get(index)
            {
                Some(visible) => build_view.render_row(visible),
                None => div().h(26.),
            };

        let list = virtual_list(offset, 26., 4, count, key, build)
            .grow()
            .scrollbar(true);

        column()
            .grow()
            .w_full()
            .h_full()
            .min_h(0.)
            .items_stretch()
            .p(6.)
            .child(if rows.is_empty() {
                column()
                    .grow()
                    .items_center()
                    .justify_center()
                    .py(24.)
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(if view.search_query.is_empty() {
                        "No files found"
                    } else {
                        "No matching files"
                    })
            } else {
                list
            })
    }
}

/// Convenience wrapper mirroring the GPUI `FileTreeView::render` call shape:
/// builds the tree from entries, then renders it.
pub fn render_file_tree(
    entries: &[FsTreeEntry],
    expanded_folders: Rc<HashSet<String>>,
    selected_path: Option<String>,
    search_query: String,
    git_badges: Rc<HashMap<String, GitBadge>>,
    on_toggle_folder: Rc<dyn Fn(String) + 'static>,
    on_select_file: Rc<dyn Fn(String) + 'static>,
    offset: Signal<f32>,
) -> View {
    FileTreeView::new(
        Rc::from(build_tree_from_entries(entries)),
        expanded_folders,
        selected_path,
        search_query,
        on_toggle_folder,
        git_badges,
        on_select_file,
    )
    .render(offset)
}
