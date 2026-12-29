//! Hierarchical Project Directory Tree Viewer for the Right Inspector.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use console_core::types::{FsTreeEntry, GitFileEntry};
use gpui::Hsla;
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, RenderOnce, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::primitives::file_icon;
use crate::primitives::file_icons::file_icon_for_name;
use crate::primitives::file_type_icon_for_key;
use crate::primitives::icons::{IconName, app_icon};
use crate::primitives::motion;
use crate::theme::Theme;

// The badge rules live in console-shared, which the Android client reaches
// over JNI, so a file cannot be green on one client and grey on the other.
// Only the palette is the desktop's own.
pub use console_shared::git_badges::{GitBadge, GitBadgeRole};

/// The color a badge is drawn in: the desktop's theme, by the role the shared
/// rules give it.
pub fn git_badge_color(badge: GitBadge, theme: &Theme) -> Hsla {
    match badge.role() {
        GitBadgeRole::Success => theme.success,
        GitBadgeRole::Warning => theme.warning,
        GitBadgeRole::Danger => theme.danger,
        GitBadgeRole::Muted => theme.text_tertiary,
    }
}

/// Git badge per absolute path, with every changed file's ancestors carrying
/// the strongest badge beneath them (VS Code's folder tinting).
///
/// A thin adapter over the shared rules: the desktop's own type becomes the
/// shared one, and the rules run unchanged.
pub fn aggregate_git_badges(changes: &[GitFileEntry]) -> HashMap<String, GitBadge> {
    let files: Vec<console_shared::git_badges::ChangedFile<'_>> = changes
        .iter()
        .map(|change| console_shared::git_badges::ChangedFile {
            path: &change.path,
            status: &change.status,
        })
        .collect();
    console_shared::git_badges::aggregate_git_badges(&files)
}

#[derive(Clone, Debug)]
pub struct FileTreeNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    /// The server's preview classification, when it sent one.
    pub preview_kind: Option<String>,
    pub icon_key: Option<String>,
    /// A dotfile or git-ignored path, revealed by the Files tab eye toggle.
    pub is_hidden: bool,
    pub children: Vec<FileTreeNode>,
}

#[derive(IntoElement)]
pub struct FileTreeView {
    tree: Rc<[FileTreeNode]>,
    expanded_folders: HashSet<String>,
    selected_path: Option<String>,
    search_query: String,
    on_toggle_folder: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    git_badges: Rc<HashMap<String, GitBadge>>,
    on_select_file: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_open_browser: Option<Rc<dyn Fn(String, &mut Window, &mut App) + 'static>>,
    on_download: Option<Rc<dyn Fn(String, &mut Window, &mut App) + 'static>>,
    on_delete: Option<Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static>>,
    scroll_handle: Option<ScrollHandle>,
    /** Path to scroll into view when the tree renders (set by Reveal in file tree). */
    reveal_path: Option<String>,
    /// The directory listing is in flight; show a spinner, not "No files found".
    loading: bool,
}

impl FileTreeView {
    pub fn new(
        tree: Rc<[FileTreeNode]>,
        expanded_folders: HashSet<String>,
        selected_path: Option<String>,
        search_query: String,
        on_toggle_folder: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
        git_badges: Rc<HashMap<String, GitBadge>>,
        on_select_file: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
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
            on_download: None,
            on_delete: None,
            scroll_handle: None,
            reveal_path: None,
            loading: false,
        }
    }

    pub fn on_open_browser(
        mut self,
        handler: Option<Rc<dyn Fn(String, &mut Window, &mut App) + 'static>>,
    ) -> Self {
        self.on_open_browser = handler;
        self
    }

    pub fn on_download(
        mut self,
        handler: Option<Rc<dyn Fn(String, &mut Window, &mut App) + 'static>>,
    ) -> Self {
        self.on_download = handler;
        self
    }

    pub fn on_delete(
        mut self,
        handler: Option<Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static>>,
    ) -> Self {
        self.on_delete = handler;
        self
    }

    pub fn track_scroll(mut self, scroll_handle: ScrollHandle) -> Self {
        self.scroll_handle = Some(scroll_handle);
        self
    }

    pub fn reveal_path(mut self, path: Option<String>) -> Self {
        self.reveal_path = path;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Index of [path] among the rows render_node produces, in the same order.
    pub fn row_index_for_path(
        tree: &[FileTreeNode],
        path: &str,
        expanded: &HashSet<String>,
        query: &str,
    ) -> Option<usize> {
        fn walk(
            nodes: &[FileTreeNode],
            path: &str,
            expanded: &HashSet<String>,
            query: &str,
            index: &mut usize,
        ) -> bool {
            let lower = query.to_lowercase();
            for node in nodes {
                let shown = query.is_empty() || node.name.to_lowercase().contains(&lower);
                if shown || node.is_dir {
                    if node.path == path {
                        return true;
                    }
                    *index += 1;
                }
                if node.is_dir
                    && (expanded.contains(&node.path) || !query.is_empty())
                    && walk(&node.children, path, expanded, query, index)
                {
                    return true;
                }
            }
            false
        }
        let mut index = 0;
        walk(tree, path, expanded, query, &mut index).then_some(index)
    }

    fn render_node(
        node: &FileTreeNode,
        depth: usize,
        expanded_folders: &HashSet<String>,
        selected_path: &Option<String>,
        on_toggle_folder: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
        on_select_file: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
        on_open_browser: &Option<Rc<dyn Fn(String, &mut Window, &mut App) + 'static>>,
        on_download: &Option<Rc<dyn Fn(String, &mut Window, &mut App) + 'static>>,
        on_delete: &Option<Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static>>,
        theme: &Theme,
        search_query: &str,
        git_badges: &HashMap<String, GitBadge>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<gpui::AnyElement> {
        let mut elements = Vec::new();
        let query_lower = search_query.to_lowercase();
        let matches_filter =
            search_query.is_empty() || node.name.to_lowercase().contains(&query_lower);

        let path = node.path.clone();
        let is_expanded = expanded_folders.contains(&node.path);
        let is_selected = selected_path.as_deref() == Some(&node.path);

        if matches_filter || node.is_dir {
            let badge = git_badges.get(&node.path).copied();
            let status_color = badge.map(|badge| git_badge_color(badge, theme));
            let on_toggle = on_toggle_folder.clone();
            let on_select = on_select_file.clone();
            let node_path = path.clone();
            let is_dir = node.is_dir;
            let click_path = path.clone();

            let on_select_click = on_select.clone();
            let row =
                div()
                    .id(format!("file-tree-item-{}", path))
                    .flex()
                    .items_center()
                    .h(px(26.0))
                    .w_full()
                    .px(px(8.0))
                    .pl(px(8.0 + (depth as f32 * 14.0)))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.overlay))
                    .when(is_selected, |s| s.bg(theme.overlay_strong))
                    .on_click(move |_, window, cx| {
                        if is_dir {
                            (on_toggle)(click_path.clone(), window, cx);
                        } else {
                            (on_select_click)(click_path.clone(), window, cx);
                        }
                    })
                    .child(
                        div()
                            .w(px(16.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(node.is_dir, |el| {
                                el.child(if is_expanded {
                                    app_icon(IconName::ChevronDown, 12.0, theme.text_tertiary)
                                } else {
                                    app_icon(IconName::ChevronRight, 12.0, theme.text_tertiary)
                                })
                            }),
                    )
                    .child(div().mr(px(6.0)).flex_none().flex().items_center().child(
                        if node.is_dir {
                            if is_expanded {
                                app_icon(
                                    IconName::FolderOpen,
                                    14.0,
                                    status_color.unwrap_or(theme.text_secondary),
                                )
                                .into_any_element()
                            } else {
                                app_icon(
                                    IconName::Folder,
                                    14.0,
                                    status_color.unwrap_or(theme.text_secondary),
                                )
                                .into_any_element()
                            }
                        } else {
                            match &node.icon_key {
                                Some(k) if !k.is_empty() => {
                                    file_type_icon_for_key(k, 14.0).into_any_element()
                                }
                                _ => file_icon(file_icon_for_name(&node.name), 14.0)
                                    .into_any_element(),
                            }
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(if is_selected {
                                theme.text
                            } else {
                                status_color.unwrap_or(theme.text_secondary)
                            })
                            .child(node.name.clone()),
                    )
                    .when_some(badge, |el, badge| {
                        el.child(
                            div()
                                .w(px(14.0))
                                .flex_none()
                                .text_size(px(11.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(git_badge_color(badge, theme))
                                .child(badge.label()),
                        )
                    });

            let is_html = !is_dir
                && std::path::Path::new(&node_path)
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm")
                    });

            // HTML files get the two open entries plus Download/Delete; other
            // files get Download/Delete; folders only get Delete (recursive).
            let element: gpui::AnyElement = if let Some(on_delete) = on_delete {
                let p = node_path;
                let on_editor = on_select.clone();
                let on_browser = if is_html {
                    on_open_browser.clone().or_else(|| Some(on_select.clone()))
                } else {
                    None
                };
                let on_download = on_download.clone();
                let on_delete = on_delete.clone();
                let browser_path = p.clone();
                let editor_path = p.clone();
                let download_path = p.clone();
                let delete_path = p;
                let delete_is_dir = is_dir;
                crate::primitives::file_context_menu(
                    row,
                    format!("file-tree-item-menu-{}", path),
                    window,
                    cx,
                    crate::primitives::FileMenuActions {
                        is_dir,
                        on_open_editor: Box::new(move |w, cx| {
                            on_editor(editor_path.clone(), w, cx)
                        }),
                        on_open_browser: on_browser.map(|handler| {
                            Box::new(move |w: &mut Window, cx: &mut App| {
                                handler(browser_path.clone(), w, cx)
                            })
                                as Box<dyn Fn(&mut Window, &mut App) + 'static>
                        }),
                        on_download: match on_download {
                            Some(handler) => {
                                Box::new(move |w, cx| handler(download_path.clone(), w, cx))
                            }
                            None => Box::new(|_, _| {}),
                        },
                        on_delete: Box::new(move |w, cx| {
                            on_delete(delete_path.clone(), delete_is_dir, w, cx)
                        }),
                    },
                )
            } else {
                row.into_any_element()
            };
            elements.push(element);
        }

        if node.is_dir && (is_expanded || !search_query.is_empty()) {
            for child in &node.children {
                let mut child_els = Self::render_node(
                    child,
                    depth + 1,
                    expanded_folders,
                    selected_path,
                    on_toggle_folder,
                    on_select_file,
                    on_open_browser,
                    on_download,
                    on_delete,
                    theme,
                    search_query,
                    git_badges,
                    window,
                    cx,
                );
                elements.append(&mut child_els);
            }
        }

        elements
    }
}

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

    // Sort every children list: directories first, then case-insensitive alphabetical
    for list in children_by_parent.values_mut() {
        list.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    }

    // Root entries are those whose parent directory is not in all_paths
    let mut root_entries: Vec<FsTreeEntry> = entries
        .iter()
        .filter(|e| {
            Path::new(&e.path)
                .parent()
                .and_then(|p| p.to_str())
                .map(|p| !all_paths.contains(p))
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
            icon_key: entry.icon_key,
            is_hidden: entry.is_hidden,
            children,
        }
    }

    root_entries
        .into_iter()
        .map(|r| assemble(r, &children_by_parent))
        .collect()
}

impl RenderOnce for FileTreeView {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let mut children = Vec::new();

        for node in self.tree.as_ref() {
            let mut els = Self::render_node(
                node,
                0,
                &self.expanded_folders,
                &self.selected_path,
                &self.on_toggle_folder,
                &self.on_select_file,
                &self.on_open_browser,
                &self.on_download,
                &self.on_delete,
                &theme,
                &self.search_query,
                &self.git_badges,
                _window,
                cx,
            );
            children.append(&mut els);
        }

        // Reveal: scroll the selected/revealed row into view. The scroll handle
        // tracks the container's direct children in render order.
        if let (Some(path), Some(handle)) = (&self.reveal_path, &self.scroll_handle) {
            if let Some(index) = Self::row_index_for_path(
                self.tree.as_ref(),
                path,
                &self.expanded_folders,
                &self.search_query,
            ) {
                // Row heights are fixed, so place the row directly: scroll_to_item
                // needs bounds from a previous frame, which a freshly opened tab lacks.
                let top = px(6.0 + index as f32 * 26.0);
                let bottom = top + px(26.0);
                let view = handle.bounds().size.height;
                let offset = handle.offset();
                let scrolled = -offset.y;
                if top < scrolled || bottom > scrolled + view {
                    let target = if view > px(0.0) {
                        (top - (view - px(26.0)) / 2.0).max(px(0.0))
                    } else {
                        top
                    };
                    handle.set_offset(gpui::point(offset.x, -target));
                }
            }
        }

        let mut container = div()
            .id("file-tree-container")
            .flex_1()
            .w_full()
            .h_full()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(6.0));

        if let Some(scroll_handle) = self.scroll_handle {
            container = container.track_scroll(&scroll_handle);
        }

        if self.loading {
            container = container.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_x(px(8.0))
                    .py(px(24.0))
                    .text_size(px(12.0))
                    .text_color(theme.text_tertiary)
                    .child(motion::spin(
                        IconName::LoadingDot,
                        16.0,
                        theme.text_tertiary,
                    ))
                    .child("Loading files…"),
            );
        } else if children.is_empty() {
            container = container.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .py(px(24.0))
                    .text_size(px(12.0))
                    .text_color(theme.text_tertiary)
                    .child(if self.search_query.is_empty() {
                        "No files found"
                    } else {
                        "No matching files"
                    }),
            );
        } else {
            // Rows are direct children so ScrollHandle::scroll_to_item can
            // address them by the same index row_index_for_path returns.
            container = container.children(children);
        }
        container
    }
}
