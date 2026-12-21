//! Renderer for workspace image and media visuals (`read_file`, `showMedia`).
//! Media cards stay static until played; the inline player is mounted on demand.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use console_core::{MediaKind, VisualArtifact, VisualBlock, VisualParse, parse_visual};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement,
    RenderOnce, Styled, Window, div, px,
};
#[cfg(target_os = "macos")]
use gpui::{DispatchPhase, HitboxBehavior, MouseDownEvent, canvas};

#[cfg(target_os = "macos")]
use crate::browser::host::{HostCallbacks, HostContent, SystemWebviewHost as WebviewHost};
use crate::chat::html::resolve_media_url_for_session;
use crate::markdown::file_links;
use crate::markdown::render::{LinkHandler, TranscriptSelection};
use crate::primitives::{IconName, app_icon, file_type_icon};
use crate::theme::Theme;
#[cfg(target_os = "macos")]
use crate::viewer::media_view::{MediaFileKind, media_page_html};

#[derive(Default)]
struct MediaCardState {
    active: bool,
    url: Option<String>,
    url_loading: bool,
    url_failed: bool,
}

static MEDIA_CARDS: LazyLock<Mutex<HashMap<String, MediaCardState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[cfg(target_os = "macos")]
thread_local! {
    static MEDIA_HOSTS: RefCell<HashMap<String, Rc<WebviewHost>>> = RefCell::new(HashMap::new());
}

#[cfg(target_os = "macos")]
use std::cell::RefCell;

/// Called when a chat tab closes: its inline players are detached and the
/// cards return to their static state if the chat is reopened.
pub fn reset_session_media_cards(session_id: &str) {
    let prefix = format!("{session_id}:");
    #[cfg(target_os = "macos")]
    MEDIA_HOSTS.with(|hosts| {
        let mut hosts = hosts.borrow_mut();
        let stale: Vec<String> = hosts
            .keys()
            .filter(|key| key.starts_with(&prefix))
            .cloned()
            .collect();
        for key in stale {
            if let Some(host) = hosts.remove(&key) {
                host.set_visible(false);
            }
        }
    });
    if let Ok(mut cards) = MEDIA_CARDS.lock() {
        cards.retain(|key, _| !key.starts_with(&prefix));
    }
}

fn card_key(session_id: Option<&str>, row: &str, index: usize) -> String {
    format!("{}:{row}:{index}", session_id.unwrap_or("workspace"))
}

fn openable_path(path: &str) -> bool {
    let path = path.trim();
    !path.is_empty() && file_links::is_file_link(path)
}

#[cfg(target_os = "macos")]
fn player_kind(kind: MediaKind) -> MediaFileKind {
    match kind {
        MediaKind::Pdf => MediaFileKind::Pdf,
        MediaKind::Audio => MediaFileKind::Audio,
        MediaKind::Video => MediaFileKind::Video,
    }
}

#[cfg(target_os = "macos")]
fn detach_media_host(hosts: &mut HashMap<String, Rc<WebviewHost>>, key: &str) {
    if let Some(host) = hosts.remove(key) {
        host.set_visible(false);
    }
}

fn activate_media_card(key: &str) {
    if let Ok(mut cards) = MEDIA_CARDS.lock() {
        for (other_key, state) in cards.iter_mut() {
            state.active = other_key == key;
        }
        cards.entry(key.to_owned()).or_default().active = true;
    }
    #[cfg(target_os = "macos")]
    MEDIA_HOSTS.with(|hosts| {
        let mut hosts = hosts.borrow_mut();
        let others: Vec<String> = hosts
            .keys()
            .filter(|other| other.as_str() != key)
            .cloned()
            .collect();
        for other in others {
            detach_media_host(&mut hosts, &other);
        }
    });
}

fn deactivate_media_card(key: &str) {
    if let Ok(mut cards) = MEDIA_CARDS.lock() {
        if let Some(state) = cards.get_mut(key) {
            state.active = false;
            state.url_failed = false;
        }
    }
    #[cfg(target_os = "macos")]
    MEDIA_HOSTS.with(|hosts| {
        let mut hosts = hosts.borrow_mut();
        detach_media_host(&mut hosts, key);
    });
}

/// Resolve the authenticated media URL once per card, after activation.
fn ensure_media_url(
    key: &str,
    path: &str,
    session_id: Option<&str>,
    cx: &mut App,
) -> Option<String> {
    let mut cards = MEDIA_CARDS.lock().ok()?;
    {
        let entry = cards.entry(key.to_owned()).or_default();
        if let Some(url) = &entry.url {
            return Some(url.clone());
        }
        if entry.url_loading || entry.url_failed {
            return None;
        }
        entry.url_loading = true;
    }
    let key = key.to_owned();
    let path = path.to_owned();
    let session = session_id.map(str::to_owned);
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _ = tx.send(resolve_media_url_for_session(&path, session.as_deref()).await);
    });
    cx.spawn(async move |cx| {
        let url = rx.await.ok().flatten();
        let _ = cx.update(|cx| {
            if let Ok(mut cards) = MEDIA_CARDS.lock() {
                let entry = cards.entry(key).or_default();
                entry.url_loading = false;
                entry.url_failed = url.is_none();
                entry.url = url;
            }
            cx.refresh_windows();
        });
    })
    .detach();
    None
}

#[cfg(target_os = "macos")]
struct HostGuard(Rc<WebviewHost>);

#[cfg(target_os = "macos")]
impl Drop for HostGuard {
    fn drop(&mut self) {
        self.0.set_visible(false);
    }
}

/// Native player for one activated card. Reused across renders while active.
#[cfg(target_os = "macos")]
fn ensure_media_host(
    key: &str,
    kind: MediaFileKind,
    url: &str,
    window: &mut Window,
) -> Option<Rc<WebviewHost>> {
    if let Some(host) = MEDIA_HOSTS.with(|hosts| hosts.borrow().get(key).cloned()) {
        return Some(host);
    }
    let content = HostContent {
        user_agent: None,
        initialization_script: None,
        html: Some(media_page_html(kind, url)),
        allow_navigation: None,
        on_ipc: None,
        on_title: None,
        on_new_window_url: None,
    };
    let callbacks = HostCallbacks {
        on_responder_change: Box::new(|_| {}),
        on_nav_start: Box::new(|| {}),
        on_nav_finish: Box::new(|| {}),
        on_nav_error: Box::new(|_| {}),
    };
    let host = Rc::new(WebviewHost::create(window, content, callbacks).ok()?);
    MEDIA_HOSTS.with(|hosts| {
        hosts.borrow_mut().insert(key.to_owned(), host.clone());
    });
    Some(host)
}

fn inline_player(
    key: &str,
    kind: MediaKind,
    path: &str,
    session_id: Option<&str>,
    theme: Theme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let failed = MEDIA_CARDS
        .lock()
        .ok()
        .and_then(|cards| cards.get(key).map(|entry| entry.url_failed))
        .unwrap_or(false);
    let Some(url) = ensure_media_url(key, path, session_id, cx) else {
        return div()
            .w_full()
            .px(px(12.0))
            .py(px(10.0))
            .text_size(px(12.0))
            .text_color(theme.text_tertiary)
            .child(if failed {
                "Media isn't available from this server."
            } else {
                "Loading media…"
            })
            .into_any_element();
    };
    #[cfg(target_os = "macos")]
    {
        if let Some(host) = ensure_media_host(key, player_kind(kind), &url, window) {
            let guarded = host.clone();
            let paint_host = host.clone();
            let guard_key = key.to_owned();
            let _ = window.use_keyed_state(
                ElementId::Name(format!("media-host-guard-{guard_key}").into()),
                cx,
                move |_, _| HostGuard(guarded),
            );
            return div()
                .w_full()
                .h(px(260.0))
                .relative()
                .bg(theme.canvas)
                .child(
                    canvas(
                        move |bounds, window, _| {
                            let visible = window.content_mask().bounds;
                            host.sync_bounds_clipped(bounds, visible, window.scale_factor());
                            window.insert_hitbox(bounds, HitboxBehavior::Normal);
                        },
                        move |bounds, _, window, _| {
                            let paint_host = paint_host.clone();
                            window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
                                if phase == DispatchPhase::Capture
                                    && !bounds.contains(&event.position)
                                    && paint_host.native_focus_within()
                                {
                                    paint_host.focus_parent();
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .into_any_element();
        }
        return div()
            .w_full()
            .px(px(12.0))
            .py(px(10.0))
            .text_size(px(12.0))
            .text_color(theme.text_tertiary)
            .child("Could not start media preview. Open the file in a tab instead.")
            .into_any_element();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, kind, url);
        div()
            .w_full()
            .px(px(12.0))
            .py(px(10.0))
            .text_size(px(12.0))
            .text_color(theme.text_tertiary)
            .child("Inline media preview is macOS-only. Open the file in a tab instead.")
            .into_any_element()
    }
}

/// One card for a `VisualArtifact` (workspace image or media from a tool call).
#[derive(IntoElement)]
pub struct VisualCard {
    artifact: VisualArtifact,
    session_id: Option<String>,
    #[allow(dead_code)]
    row: String,
    #[allow(dead_code)]
    selection: TranscriptSelection,
    on_open_file: Option<LinkHandler>,
}

impl VisualCard {
    /// The chat the card belongs to, so ref-backed images and media fetch from
    /// its server.
    pub fn session_id(mut self, session_id: Option<String>) -> Self {
        self.session_id = session_id;
        self
    }

    /// The transcript's own file-link handler: clicking a media card opens the
    /// same workspace file tab a markdown file link would.
    pub fn on_open_file(mut self, handler: Option<LinkHandler>) -> Self {
        self.on_open_file = handler;
        self
    }

    pub fn new(
        row: impl Into<String>,
        artifact: VisualArtifact,
        selection: TranscriptSelection,
    ) -> Self {
        Self {
            artifact,
            session_id: None,
            row: row.into(),
            selection,
            on_open_file: None,
        }
    }
}

impl RenderOnce for VisualCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let body = match parse_visual(&self.artifact) {
            VisualParse::Ok(spec) => {
                let mut col = div().w_full().flex().flex_col().gap(px(8.0));
                if let Some(title) = spec.title.filter(|t| !t.trim().is_empty()) {
                    col = col.child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme.text)
                            .child(title.to_string()),
                    );
                }
                if let Some(subtitle) = spec.subtitle.filter(|s| !s.trim().is_empty()) {
                    col = col.child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(12.0))
                            .text_color(theme.text_secondary)
                            .child(subtitle.to_string()),
                    );
                }
                for (index, block) in spec.blocks.into_iter().enumerate() {
                    match block {
                        VisualBlock::Image {
                            path,
                            alt,
                            ref_id,
                            mime_type,
                        } => {
                            let mut image = crate::chat::image::ChatImage::new(path, None)
                                .alt(alt.as_deref().map(str::to_owned))
                                .centered();
                            if let (Some(session), Some(ref_id)) =
                                (self.session_id.as_deref(), ref_id.as_deref())
                            {
                                image = image.session_ref(
                                    session.to_owned(),
                                    ref_id.to_owned(),
                                    mime_type.as_deref().unwrap_or("image/png"),
                                );
                            }
                            col = col.child(image);
                        }
                        VisualBlock::Media {
                            kind, path, label, ..
                        } => {
                            let kind_label = match kind {
                                MediaKind::Pdf => "PDF",
                                MediaKind::Audio => "Audio",
                                MediaKind::Video => "Video",
                            };
                            let name = label
                                .as_deref()
                                .filter(|label| !label.trim().is_empty())
                                .unwrap_or_else(|| {
                                    path.rsplit(['/', '\\']).next().unwrap_or(path.as_ref())
                                });
                            let key = card_key(self.session_id.as_deref(), &self.row, index);
                            let clickable = openable_path(&path);
                            let active = clickable
                                && MEDIA_CARDS
                                    .lock()
                                    .ok()
                                    .and_then(|cards| cards.get(&key).map(|entry| entry.active))
                                    .unwrap_or(false);

                            let mut card = div()
                                .id(ElementId::Name(format!("media-card-{key}").into()))
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(theme.border)
                                .bg(theme.inset)
                                .px(px(10.0))
                                .py(px(8.0))
                                .child(file_type_icon(&path, 14.0))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(theme.text_secondary)
                                                .child(kind_label.to_string()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(12.5))
                                                .text_color(theme.text)
                                                .child(name.to_string()),
                                        ),
                                );
                            if clickable {
                                card = card.cursor_pointer().hover(|style| style.bg(theme.overlay));
                                if let Some(handler) = self.on_open_file.clone() {
                                    let open_path = path.to_string();
                                    #[cfg(target_os = "macos")]
                                    let focus_key = key.clone();
                                    card = card.on_mouse_down(
                                        MouseButton::Left,
                                        move |_, window, cx| {
                                            cx.stop_propagation();
                                            #[cfg(target_os = "macos")]
                                            MEDIA_HOSTS.with(|hosts| {
                                                if let Some(host) = hosts.borrow().get(&focus_key)
                                                    && host.native_focus_within()
                                                {
                                                    host.focus_parent();
                                                }
                                            });
                                            handler(&open_path, window, cx);
                                        },
                                    );
                                }
                                card = card.child(app_icon(
                                    IconName::ArrowUpRight,
                                    12.0,
                                    theme.text_tertiary,
                                ));
                                let toggle_key = key.clone();
                                card = card.child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("media-toggle-{toggle_key}").into(),
                                        ))
                                        .px(px(6.0))
                                        .py(px(3.0))
                                        .rounded(px(6.0))
                                        .hover(|style| style.bg(theme.surface))
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_secondary)
                                        .child(if active { "Close" } else { "Play" })
                                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                            cx.stop_propagation();
                                            #[cfg(target_os = "macos")]
                                            MEDIA_HOSTS.with(|hosts| {
                                                if let Some(host) = hosts.borrow().get(&toggle_key)
                                                    && host.native_focus_within()
                                                {
                                                    host.focus_parent();
                                                }
                                            });
                                            if active {
                                                deactivate_media_card(&toggle_key);
                                            } else {
                                                activate_media_card(&toggle_key);
                                            }
                                            cx.refresh_windows();
                                        }),
                                );
                            }
                            col = col.child(card);
                            if active {
                                let media_path = file_links::resolve_file_link(&path, None, None);
                                col = col.child(inline_player(
                                    &key,
                                    kind,
                                    &media_path,
                                    self.session_id.as_deref(),
                                    theme,
                                    window,
                                    cx,
                                ));
                            }
                        }
                    }
                }
                col.into_any_element()
            }
            VisualParse::Unsupported | VisualParse::Invalid => {
                fallback("Visual unavailable", theme)
            }
        };
        div()
            .w_full()
            .py(px(6.0))
            .px(px(4.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(body)
    }
}

fn fallback(message: &str, theme: Theme) -> AnyElement {
    div()
        .text_size(px(12.5))
        .text_color(theme.text_tertiary)
        .child(message.to_string())
        .into_any_element()
}
