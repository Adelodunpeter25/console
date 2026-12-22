//! Media file viewer: video/audio/PDF inside an embedded WKWebView page
//! served from the server's `/api/fs/file/media` endpoint, plus the fallback
//! panel when the native surface cannot be created.
//!
//! The webview loads a small HTML document whose media element points at the
//! media URL (which carries `?token=` because webviews cannot send an
//! Authorization header on subresource requests either). PDF rides in a
//! full-bleed iframe so WKWebView's PDF plugin renders it while range
//! requests keep working.
//!
//! Mirrors the `DeviceViewer` hosting pattern: the native surface is sized by
//! a layout `canvas`, hidden when the tab is not the active file tab or a GPUI
//! overlay is open, and keyboard focus is reconciled in both directions.

use std::rc::Rc;

use gpui::{
    App, Context, FocusHandle, Focusable, HitboxBehavior, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, canvas, div, px,
};

use crate::browser::host::{HostCallbacks, HostContent, SystemWebviewHost as WebviewHost};
use crate::primitives::{FileTypeIcon, IconName, file_type_icon};
use crate::theme::Theme;
use crate::viewer::BlockedFilePanel;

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
            Self::Video => FileTypeIcon::Video,
            Self::Audio => FileTypeIcon::Audio,
            Self::Pdf => FileTypeIcon::Pdf,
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

/// The player page embedded in the webview. `media_url` must already be
/// absolute and carry its `?token=` query — the document has no other way to
/// authenticate.
///
/// With `click_to_load`, video and audio show only a play button and the
/// player is created on click, so nothing is fetched from the server until
/// the user asks for it. Chat cards use this; file tabs load metadata up front.
pub fn media_page_html(
    kind: MediaFileKind,
    media_url: &str,
    pages: u32,
    click_to_load: bool,
) -> String {
    let src = html_escape(media_url);
    let body = match kind {
        MediaFileKind::Video if click_to_load => click_to_load_player("video", &src),
        MediaFileKind::Audio if click_to_load => click_to_load_player("audio", &src),
        MediaFileKind::Video => format!(
            r#"<video controls playsinline preload="metadata" src="{src}" style="max-width:100%;max-height:100vh;background:#000"></video>"#
        ),
        MediaFileKind::Audio => format!(
            r#"<audio controls preload="metadata" src="{src}" style="width:min(480px,90vw)"></audio>"#
        ),
        MediaFileKind::Pdf => {
            let pages = pages.max(1);
            format!(
                r##"<a id="pdf-base" href="#" data-url="{src}" hidden></a>
<div class="pdf-wrap"><img id="pdf-page" alt="PDF page"><div class="pdf-controls"><button id="pdf-prev">Prev</button><span id="pdf-label"></span><button id="pdf-next">Next</button></div></div>
<script>
const base = document.getElementById('pdf-base').dataset.url;
const pages = {pages};
let page = 1;
function load() {{
  document.getElementById('pdf-page').src = base + '&page=' + page + '&dpi=96';
  document.getElementById('pdf-label').textContent = page + ' / ' + pages;
  document.getElementById('pdf-prev').disabled = page <= 1;
  document.getElementById('pdf-next').disabled = page >= pages;
}}
document.getElementById('pdf-prev').onclick = function() {{ if (page > 1) {{ page--; load(); }} }};
document.getElementById('pdf-next').onclick = function() {{ if (page < pages) {{ page++; load(); }} }};
load();
</script>"##
            )
        }
    };
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><style>
html,body{{margin:0;height:100%;background:#fff;display:flex;align-items:center;justify-content:center;overflow:hidden}}
body{{flex-direction:column;gap:24px}}
.pdf-wrap{{width:100%;height:100%;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:8px;background:#fff}}
#pdf-page{{max-width:100%;max-height:calc(100% - 48px);background:#fff}}
.pdf-controls{{display:flex;align-items:center;gap:12px;color:#444;font:13px sans-serif}}
.pdf-controls button{{padding:4px 12px;border-radius:6px;border:1px solid #ccc;background:#fff;color:#333;cursor:pointer}}
.pdf-controls button:disabled{{opacity:.4;cursor:default}}
</style></head><body>{body}</body></html>"#
    )
}

/// A play button that swaps itself for a playing `<video>` or `<audio>`.
/// `src` must already be HTML-escaped.
fn click_to_load_player(tag: &str, src: &str) -> String {
    let (slot_style, media_style) = if tag == "video" {
        (
            "position:fixed;inset:0;background:#000",
            "width:100%;height:100%;object-fit:contain;background:#000",
        )
    } else {
        ("", "width:min(480px,90vw)")
    };
    format!(
        r##"<div id="media-slot" data-src="{src}" style="display:flex;align-items:center;justify-content:center;{slot_style}"><button id="media-play" aria-label="Play" style="width:56px;height:56px;border-radius:28px;border:none;background:rgba(255,255,255,.92);box-shadow:0 1px 4px rgba(0,0,0,.3);cursor:pointer;display:flex;align-items:center;justify-content:center"><svg width="22" height="22" viewBox="0 0 24 24"><path d="M8 5v14l11-7z" fill="#111"/></svg></button></div>
<script>
document.getElementById('media-play').onclick = function() {{
  var slot = document.getElementById('media-slot');
  var el = document.createElement('{tag}');
  el.controls = true;
  el.autoplay = true;
  el.setAttribute('playsinline', '');
  el.setAttribute('style', '{media_style}');
  el.src = slot.dataset.src;
  slot.replaceChildren(el);
  var playing = el.play();
  if (playing) playing.catch(function() {{}});
}};
</script>"##
    )
}

/// Percent-encode for embedding a `data:` URL in `load_url` (used when the
/// media URL changes after creation — rare, e.g. a server switch).
fn data_url_for_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len() + 32);
    out.push_str("data:text/html;charset=utf-8,");
    for b in html.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// One file tab's media surface. Created per path by the app shell and reused
/// while the tab is open; `close` hides and detaches the native view.
pub struct FileMediaView {
    focus_handle: FocusHandle,
    path: String,
    title: String,
    kind: MediaFileKind,
    /// Absolute `/api/fs/file/media` URL including `?token=` when auth is on.
    media_url: String,
    host: Option<Rc<WebviewHost>>,
    host_error: Option<String>,
    was_natively_focused: bool,
    last_window_focus: Option<FocusHandle>,
}

impl FileMediaView {
    pub fn new(
        path: impl Into<String>,
        title: impl Into<String>,
        kind: MediaFileKind,
        media_url: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            focus_handle: cx.focus_handle(),
            path: path.into(),
            title: title.into(),
            kind,
            media_url: media_url.into(),
            host: None,
            host_error: None,
            was_natively_focused: false,
            last_window_focus: None,
        };
        this.build_webview(window, cx);
        this
    }

    /// Point the surface at a (possibly new) media URL — used when the tab is
    /// reopened or the backend origin/token changed.
    pub fn set_media_url(&mut self, url: String, _window: &mut Window, cx: &mut Context<Self>) {
        if url == self.media_url {
            return;
        }
        self.media_url = url;
        if let Some(host) = &self.host {
            host.load_url(&data_url_for_html(&media_page_html(
                self.kind,
                &self.media_url,
                1,
                false,
            )));
        }
        cx.notify();
    }

    #[cfg(target_os = "macos")]
    fn build_webview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on_responder_change: Box<dyn Fn(bool)> = {
            let executor = cx.foreground_executor().clone();
            let async_cx = cx.to_async();
            let view = cx.entity().downgrade();
            let window_handle = window.window_handle();
            Box::new(move |user_gesture| {
                let mut cx = async_cx.clone();
                let view = view.clone();
                executor
                    .spawn(async move {
                        let _ = window_handle.update(&mut cx, |_, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.native_responder_changed(user_gesture, window, cx);
                            });
                        });
                    })
                    .detach();
            })
        };

        let content = HostContent {
            user_agent: None,
            initialization_script: None,
            html: Some(media_page_html(self.kind, &self.media_url, 1, false)),
            allow_navigation: None,
            on_ipc: None,
            on_title: None,
            on_new_window_url: None,
        };
        let callbacks = HostCallbacks {
            on_responder_change,
            on_nav_start: Box::new(|| {}),
            on_nav_finish: Box::new(|| {}),
            on_nav_error: Box::new(|_err| {}),
        };
        match WebviewHost::create(window, content, callbacks) {
            Ok(host) => {
                self.host = Some(Rc::new(host));
            }
            Err(error) => {
                self.host_error = Some(error);
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn build_webview(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.host_error = Some("Media preview is currently supported on macOS.".to_string());
    }

    /// Push from the app: whether this surface's file tab is the visible one.
    pub fn sync_native_state(&mut self, surface_visible: bool, cx: &mut Context<Self>) {
        let Some(host) = self.host.clone() else {
            return;
        };
        if !surface_visible && host.native_focus_within() {
            self.reclaim_native_keyboard(cx);
        }
        host.set_visible(surface_visible);
    }

    pub fn reclaim_native_keyboard(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = self.host.clone() {
            cx.foreground_executor()
                .spawn(async move {
                    host.focus_parent();
                })
                .detach();
        }
    }

    fn reconcile_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = &self.host else {
            return;
        };
        let natively_focused = host.native_focus_within();
        let native_became_focused = natively_focused && !self.was_natively_focused;
        let window_focus = window.focused(cx);
        let window_focus_changed = window_focus != self.last_window_focus;
        if native_became_focused && !window_focus_changed {
            window.focus(&self.focus_handle, cx);
        }
        self.was_natively_focused = natively_focused;
        self.last_window_focus = window_focus;
    }

    fn native_responder_changed(
        &mut self,
        user_gesture: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let natively_focused = self
            .host
            .as_ref()
            .is_some_and(|host| host.native_focus_within());
        if natively_focused {
            if user_gesture {
                window.focus(&self.focus_handle, cx);
            } else if !self.focus_handle.is_focused(window) && window.focused(cx).is_some() {
                self.reclaim_native_keyboard(cx);
            }
        }
        self.was_natively_focused = natively_focused;
    }

    /// Fully tear down the native surface when the tab closes or the view is
    /// evicted.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = self.host.clone() {
            host.set_visible(false);
            self.reclaim_native_keyboard(cx);
        }
        cx.notify();
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    fn render_fallback(&self, _theme: Theme) -> gpui::AnyElement {
        let message = self
            .host_error
            .clone()
            .unwrap_or_else(|| "The media preview could not start.".to_string());
        BlockedFilePanel::new(
            format!("{} preview unavailable", self.kind.label()),
            message,
        )
        .icon(self.kind.icon())
        .into_any_element()
    }

    fn render_video_area(&self, theme: Theme) -> gpui::AnyElement {
        let host = self.host.clone();
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .bg(theme.canvas)
            .child(
                canvas(
                    move |bounds, window, _| {
                        if let Some(host) = &host {
                            host.sync_bounds(bounds, window.scale_factor());
                        }
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |_, _hitbox, _window, _| {},
                )
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }
}

impl Focusable for FileMediaView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for FileMediaView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        self.reconcile_focus(window, cx);
        let has_host = self.host.is_some();
        div()
            .id("file-media-view")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.surface)
            .child(
                div()
                    .flex_none()
                    .h(px(36.0))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.canvas)
                    .child(file_type_icon(&self.path, 14.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(12.0))
                            .text_color(theme.text)
                            .child(SharedString::from(self.title.clone())),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(10.0))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded_full()
                            .bg(theme.overlay)
                            .text_color(theme.text_secondary)
                            .child(self.kind.label()),
                    ),
            )
            .child(if has_host {
                self.render_video_area(theme)
            } else {
                self.render_fallback(theme)
            })
    }
}
