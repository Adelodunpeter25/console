//! File viewer: the code view plus host-owned overlays.

use zgx::{compose::prelude::*, scene::Color, theme::token};

use super::text_color_token;
use crate::icons::{FileTypeIcon, file_type_color_icon};

/// Render a path header row (directory + filename).
pub fn file_path_header(path: &str) -> View {
    let (dir, name) = match path.rfind('/') {
        Some(index) => (path[..=index].to_string(), path[index + 1..].to_string()),
        None => (String::new(), path.to_string()),
    };
    let key = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let icon = FileTypeIcon::from_key(&key)
        .filter(|_| key != name.to_ascii_lowercase())
        .unwrap_or(FileTypeIcon::File);
    div()
        .shrink_0()
        .w_full()
        .px(12.)
        .py(8.)
        .bg(Color(0, 0, 0, 255))
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.)
                .min_w(0.)
                .py(4.)
                .child(file_type_color_icon(icon, 16.))
                .child(
                    row()
                        .grow()
                        .min_w(0.)
                        .overflow_hidden()
                        .text_size(13.)
                        .child(
                            text(dir)
                                .min_w(0.)
                                .truncate()
                                .text_color(token("console.text_tertiary")),
                        )
                        .child(
                            text(name)
                                .min_w(0.)
                                .truncate()
                                .text_color(text_color_token()),
                        ),
                ),
        )
}

/// One host-rendered comment card plus the 1-based range it belongs under.
///
/// The GPUI original positioned these over the editor's virtualized rows via
/// `EditorView::comment_anchor`; the compose port keeps the type and hands the
/// card's view to the host to place, since compose rows do not report anchors.
pub struct FileCommentOverlay {
    pub start_line: u32,
    pub end_line: u32,
    pub view: View,
}

impl FileCommentOverlay {
    pub fn new(start_line: u32, end_line: u32, view: View) -> Self {
        Self {
            start_line,
            end_line,
            view,
        }
    }
}

/// File viewer: the code view plus a path header. Comments are host elements
/// the host positions; the viewer renders the header and body only.
pub struct FileViewer {
    body: View,
    comments: Vec<FileCommentOverlay>,
    path: Option<String>,
}

impl FileViewer {
    pub fn new(body: View) -> Self {
        Self {
            body,
            comments: Vec::new(),
            path: None,
        }
    }

    /// Shows this (already display-ready) path in a header row above the code.
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn comments(mut self, comments: Vec<FileCommentOverlay>) -> Self {
        self.comments = comments;
        self
    }

    pub fn view(self) -> View {
        let Self {
            body,
            comments,
            path,
        } = self;
        let header = path.as_ref().map(|path| file_path_header(path));
        let mut root = column().w_full().h_full().flex().flex_col();
        if let Some(header) = header {
            root = root.child(header);
        }
        let mut body = div()
            .relative()
            .grow()
            .min_h(0.)
            .w_full()
            .overflow_hidden()
            .bg(Color(0, 0, 0, 255))
            .child(body);
        for comment in comments {
            body = body.child(comment.view);
        }
        root.child(body)
    }
}
