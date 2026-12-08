//! Media file viewer: video/audio/PDF tabs plus the fallback panel.

use std::rc::Rc;

use zgx::{compose::prelude::*, theme::token};

use super::{blocked_panel::BlockedFilePanel, canvas, text_color_token};
use crate::icons::{IconName, app_icon};

/// Which inline player a media file tab needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaFileKind {
    Video,
    Audio,
    Pdf,
}

impl MediaFileKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Pdf => "PDF",
        }
    }

    pub fn icon(self) -> IconName {
        IconName::FileType(match self {
            Self::Video => crate::icons::FileTypeIcon::Video,
            Self::Audio => crate::icons::FileTypeIcon::Audio,
            Self::Pdf => crate::icons::FileTypeIcon::Pdf,
        })
    }
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The player page for a webview. `media_url` must already be absolute and
/// carry its `?token=` query — the document has no other way to authenticate.
pub fn media_page_html(kind: MediaFileKind, media_url: &str) -> String {
    let src = html_escape(media_url);
    let body = match kind {
        MediaFileKind::Video => format!(
            r#"<video controls playsinline preload="metadata" src="{src}" style="max-width:100%;max-height:100vh;background:#000"></video>"#
        ),
        MediaFileKind::Audio => format!(
            r#"<audio controls preload="metadata" src="{src}" style="width:min(480px,90vw)"></audio>"#
        ),
        MediaFileKind::Pdf => format!(
            r#"<iframe src="{src}" style="position:fixed;inset:0;width:100%;height:100%;border:0;background:#525659"></iframe>"#
        ),
    };
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><style>
html,body{{margin:0;height:100%;background:#1e1e1e;display:flex;align-items:center;justify-content:center}}
body{{flex-direction:column;gap:24px}}
</style></head><body>{body}</body></html>"#
    )
}

/// One file tab's media view. The GPUI original hosted a native WKWebView
/// surface (macOS only); the compose port keeps the header — icon, title,
/// kind chip, open-external button — and renders the fallback panel where the
/// surface would go, because the native-surface host has not been ported.
pub struct FileMediaView {
    path: String,
    title: String,
    kind: MediaFileKind,
    /// Absolute `/api/fs/file/media` URL including `?token=` when auth is on.
    media_url: String,
    host_error: Option<String>,
    on_open_external: Option<Rc<dyn Fn(String)>>,
}

impl FileMediaView {
    pub fn new(
        path: impl Into<String>,
        title: impl Into<String>,
        kind: MediaFileKind,
        media_url: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            title: title.into(),
            kind,
            media_url: media_url.into(),
            host_error: None,
            on_open_external: None,
        }
    }

    /// Point the view at a (possibly new) media URL — used when the tab is
    /// reopened or the backend origin/token changed.
    pub fn set_media_url(&mut self, url: String) {
        self.media_url = url;
    }

    pub fn on_open_external(mut self, handler: impl Fn(String) + 'static) -> Self {
        self.on_open_external = Some(Rc::new(handler));
        self
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn view(&self) -> View {
        let kind = self.kind;
        let title = self.title.clone();
        let media_url = self.media_url.clone();
        let on_open_external = self.on_open_external.clone();
        let host_error = self.host_error.clone();

        column()
            .id("file-media-view")
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .bg(token("console.surface"))
            .child(
                row()
                    .shrink_0()
                    .h(36.)
                    .px(10.)
                    .items_center()
                    .gap(8.)
                    .border_1()
                    .border_color(token("console.border"))
                    .bg(canvas())
                    .child(app_icon(kind.icon(), 14.))
                    .child(
                        text(title)
                            .grow()
                            .min_w(0.)
                            .overflow_hidden()
                            .truncate()
                            .text_size(12.)
                            .text_color(text_color_token()),
                    )
                    .child(
                        text(kind.label())
                            .shrink_0()
                            .px(6.)
                            .py(2.)
                            .rounded(999.)
                            .bg(token("console.overlay"))
                            .text_size(10.)
                            .text_color(token("console.text_secondary")),
                    )
                    .children(on_open_external.map(|on_open_external| {
                        div()
                            .id("media-open-external")
                            .w(26.)
                            .h(26.)
                            .rounded(6.)
                            .shrink_0()
                            .items_center()
                            .justify_center()
                            .tooltip("Open in default browser")
                            .hover(|style| style.bg(token("console.overlay")))
                            .on_click(move || on_open_external(media_url.clone()))
                            .child(app_icon(IconName::ExternalLink, 13.))
                    })),
            )
            .child(
                BlockedFilePanel::new(
                    format!("{} preview unavailable", kind.label()),
                    host_error.unwrap_or_else(|| "The media preview could not start.".to_owned()),
                )
                .icon(kind.icon())
                .view(),
            )
    }
}
