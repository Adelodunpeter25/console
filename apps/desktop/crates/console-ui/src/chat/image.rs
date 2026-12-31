//! Workspace image loading for chat: `image` visual blocks and markdown
//! `![alt](path)` both resolve a path against the session cwd and fetch the
//! bytes through the authenticated fs endpoint, because GPUI's `img` cannot
//! attach the session's Bearer token.
//!
//! The client, decoded images, and the preview-zoom handler live in globals
//! so deeply nested markdown renderers (which have no access to app state)
//! can fetch and zoom without plumbing.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use base64::Engine as _;
use console_core::{ConsoleClient, FsService, SessionService};
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, StyledImage, div, img, prelude::FluentBuilder as _, px,
};

use crate::theme::Theme;

/// Invoked with the decoded image when the user clicks a workspace image,
/// opening the app's image preview modal. Send+Sync so the shared registry
/// can hand it to any thread.
pub type ImagePreviewHandler =
    std::sync::Arc<dyn Fn(Arc<gpui::Image>, &mut gpui::Window, &mut App) + Send + Sync + 'static>;

/// Where a workspace image stands.
#[derive(Clone)]
pub enum WorkspaceImageState {
    /// Decoded and ready to paint, with sniffed pixel dimensions when known.
    Ready {
        /// Downscaled copy the tiles paint, so a huge screenshot is never
        /// decoded to full-size RGBA just to fill a 560px tile.
        image: Arc<gpui::Image>,
        /// The original encoded bytes, decoded only when the preview opens.
        full: Arc<gpui::Image>,
        dims: Option<(u32, u32)>,
    },
    /// A fetch is running; the card shows a placeholder until repaint.
    Loading,
    /// The fetch failed or the path is not a fetchable image.
    Failed,
}

struct ImageRegistry {
    fs: Option<FsService>,
    sessions: Option<SessionService>,
    /// The client of the server each chat lives on. A chat's image refs are
    /// only valid on that server, so a fetch never goes to whichever server the
    /// shared client happens to point at.
    session_clients: HashMap<String, SessionService>,
    preview: Option<ImagePreviewHandler>,
    states: HashMap<String, WorkspaceImageState>,
    ref_images: HashMap<String, (Arc<gpui::Image>, Arc<gpui::Image>)>,
    in_flight: std::collections::HashSet<String>,
    order: std::collections::VecDeque<String>,
}

/// Decoded images kept alive at once; the least recently rendered are
/// dropped past this. Every visible image is touched each frame, so with a
/// cap far above one screenful an on-screen image is never the one evicted.
const MAX_CACHED_IMAGES: usize = 64;
/// Longest edges of a transcript tile's backing image: 2x the largest tile
/// (560x320) so it stays sharp on HiDPI.
const TILE_THUMB_MAX: (u32, u32) = (1120, 640);
const ANNOTATION_THUMB_MAX: (u32, u32) = (256, 256);

impl ImageRegistry {
    fn get_state(&mut self, key: &str) -> Option<WorkspaceImageState> {
        let state = self.states.get(key).cloned()?;
        if self.order.back().is_none_or(|last| last != key)
            && let Some(pos) = self.order.iter().position(|k| k == key)
            && let Some(k) = self.order.remove(pos)
        {
            self.order.push_back(k);
        }
        Some(state)
    }

    /// Store a state and evict the oldest past the cap, returning the evicted
    /// images so the caller can release their GPUI texture caches.
    fn insert_state(
        &mut self,
        key: String,
        state: WorkspaceImageState,
    ) -> Vec<(Arc<gpui::Image>, Arc<gpui::Image>)> {
        if self.states.insert(key.clone(), state).is_none() {
            self.order.push_back(key);
        }
        let mut evicted = Vec::new();
        while self.order.len() > MAX_CACHED_IMAGES {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some(WorkspaceImageState::Ready { image, full, .. }) = self.states.remove(&old) {
                self.ref_images
                    .retain(|_, (thumb, _)| !Arc::ptr_eq(thumb, &image));
                evicted.push((image, full));
            }
        }
        evicted
    }
}

static REGISTRY: LazyLock<Mutex<ImageRegistry>> = LazyLock::new(|| {
    Mutex::new(ImageRegistry {
        fs: None,
        sessions: None,
        session_clients: HashMap::new(),
        preview: None,
        states: HashMap::new(),
        ref_images: HashMap::new(),
        in_flight: std::collections::HashSet::new(),
        order: std::collections::VecDeque::new(),
    })
});

/// Point image fetching at the session's client. Called once the app's
/// client exists (app boot and after server reconfiguration).
pub fn set_workspace_image_client(client: &ConsoleClient) {
    if let Ok(mut reg) = REGISTRY.lock() {
        reg.fs = Some(client.fs.clone());
        reg.sessions = Some(client.sessions.clone());
    }
}

/// The fs client chip previews read files through.
pub fn workspace_fs() -> Option<FsService> {
    REGISTRY.lock().ok()?.fs.clone()
}

/// Point one chat's image fetches at the server it lives on.
pub fn set_session_image_client(session_id: &str, client: &ConsoleClient) {
    if let Ok(mut reg) = REGISTRY.lock() {
        reg.session_clients
            .insert(session_id.to_string(), client.sessions.clone());
    }
}

/// Forget the server bound to a chat: its refs belong to a server that is gone
/// (or was re-pointed), and the next chat shown here re-binds them.
pub fn clear_session_image_client(session_id: &str) {
    if let Ok(mut reg) = REGISTRY.lock() {
        reg.session_clients.remove(session_id);
    }
}

/// The transcript's image-preview modal handler, shared so markdown and
/// visual cards can offer click-to-zoom without prop drilling.
pub fn set_workspace_image_preview(handler: Option<ImagePreviewHandler>) {
    if let Ok(mut reg) = REGISTRY.lock() {
        reg.preview = handler;
    }
}

/// The registered preview handler, if the transcript wired one.
pub fn workspace_image_preview() -> Option<ImagePreviewHandler> {
    REGISTRY.lock().ok()?.preview.clone()
}

/// Classify a markdown `![alt](url)` / image-block target: `Some(path)` when
/// it names a workspace file (`/abs`, `~/…`, `file://…`, or a bare relative
/// path), `None` for remote/data URLs that keep their own loaders.
pub fn workspace_image_target(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.starts_with("data:") {
        return None;
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("file://") {
        // file:///abs/path or file://localhost/abs/path
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        return Some(percent_decode(path));
    }
    if trimmed.contains("://") {
        return None;
    }
    Some(percent_decode(trimmed))
}

/// Resolve a workspace path against the session cwd: absolute and `~` paths
/// stay, relative paths join `cwd`, and the result is cleaned.
pub fn resolve_workspace_path(path: &str, cwd: Option<&str>) -> String {
    let mut p = path.trim().to_string();
    if p == "~" {
        if let Some(home) = dirs_home() {
            p = home;
        }
    } else if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\"))
        && let Some(home) = dirs_home()
    {
        p = format!("{home}/{rest}");
    }
    let candidate = if Path::new(&p).is_absolute() {
        p
    } else if let Some(cwd) = cwd.filter(|c| !c.is_empty()) {
        format!("{}/{}", cwd.trim_end_matches('/'), p)
    } else {
        p
    };
    PathBuf::from(&candidate)
        .canonicalize()
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or(candidate)
}

fn dirs_home() -> Option<String> {
    std::env::var_os("HOME").map(|h| h.to_string_lossy().into_owned())
}

/// Minimal percent-decoding for the escapes file URLs carry.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A transcript attachment whose bytes were replaced with `ref:<sha256>`.
pub fn session_image_ref(data: &str) -> Option<&str> {
    data.strip_prefix("ref:")
}

fn session_image_key(session_id: &str, ref_id: &str) -> String {
    format!("{session_id}:{ref_id}")
}

/// Decoded bytes for a content-addressed ref, independent of session. Lets
/// synchronous bubble and hover renderers use an image after a fetch completes.
pub fn cached_ref_image(ref_id: &str) -> Option<Arc<gpui::Image>> {
    REGISTRY
        .lock()
        .ok()?
        .ref_images
        .get(ref_id)
        .map(|(_, full)| full.clone())
}

/// The downscaled copy of a fetched ref, for small in-place renderers.
pub fn cached_ref_thumb(ref_id: &str) -> Option<Arc<gpui::Image>> {
    REGISTRY
        .lock()
        .ok()?
        .ref_images
        .get(ref_id)
        .map(|(thumb, _)| thumb.clone())
}

/// Free an evicted image's decoded frames and, for the painted thumbnail, its
/// texture in every window's sprite atlas (`remove_asset` alone leaves that
/// behind). The original is only decoded if the preview opened, so it is not
/// looked up here: that would start a full-size decode just to drop it.
fn release_images(evicted: Vec<(Arc<gpui::Image>, Arc<gpui::Image>)>, cx: &mut App) {
    for (thumb, full) in evicted {
        // The thumbnail was painted, so its decode is already cached and this
        // only looks it up.
        let render = cx.windows().into_iter().next().and_then(|handle| {
            handle
                .update(cx, |_, window, cx| {
                    thumb.clone().get_render_image(window, cx)
                })
                .ok()
                .flatten()
        });
        if let Some(render) = render {
            cx.drop_image(render, None);
        }
        let same = Arc::ptr_eq(&thumb, &full);
        thumb.remove_asset(cx);
        if !same {
            full.remove_asset(cx);
        }
    }
}

/// Kick off a fetch for a session image ref when it first comes into view.
/// The decode result is cached globally, so scrolling back is free.
pub fn session_image_state(
    session_id: &str,
    ref_id: &str,
    mime_type: &str,
    cx: &mut App,
) -> Option<WorkspaceImageState> {
    let sessions = {
        let reg = REGISTRY.lock().ok()?;
        reg.session_clients
            .get(session_id)
            .cloned()
            .or_else(|| reg.sessions.clone())?
    };
    let key = session_image_key(session_id, ref_id);
    if let Some(state) = REGISTRY.lock().ok()?.get_state(&key) {
        return Some(state);
    }
    let mut reg = REGISTRY.lock().ok()?;
    if !reg.in_flight.insert(key.clone()) {
        return Some(WorkspaceImageState::Loading);
    }
    drop(reg);

    let (tx, rx) = tokio::sync::oneshot::channel();
    let fetch_key = key;
    let fetch_sessions = sessions;
    let fetch_session = session_id.to_string();
    let fetch_ref = ref_id.to_string();
    let fetch_mime = mime_type.to_string();
    let cache_ref = fetch_ref.clone();
    // The app enters a Tokio runtime before gpui starts, as in the workspace
    // image loader above.
    tokio::spawn(async move {
        let state = match fetch_sessions.get_image(&fetch_session, &fetch_ref).await {
            Ok(bytes) => decode_off_runtime(bytes, fetch_mime).await,
            Err(_) => WorkspaceImageState::Failed,
        };
        let _ = tx.send(state);
    });
    cx.spawn(async move |cx| {
        let state = rx.await.unwrap_or(WorkspaceImageState::Failed);
        cx.update(|cx| {
            let mut evicted = Vec::new();
            if let Ok(mut reg) = REGISTRY.lock() {
                reg.in_flight.remove(&fetch_key);
                if let WorkspaceImageState::Ready { image, full, .. } = &state {
                    reg.ref_images
                        .insert(cache_ref.clone(), (image.clone(), full.clone()));
                }
                evicted = reg.insert_state(fetch_key, state);
            }
            release_images(evicted, cx);
            cx.refresh_windows();
        });
    })
    .detach();
    Some(WorkspaceImageState::Loading)
}

/// The current state for an absolute workspace path, kicking off the fetch
/// when it has not run yet. `None` when no client is wired (tests, before
/// boot); callers then fall back to their placeholder.
pub fn workspace_image_state(path: &str, cx: &mut App) -> Option<WorkspaceImageState> {
    let fs = REGISTRY.lock().ok()?.fs.clone()?;
    let mut reg = REGISTRY.lock().ok()?;
    if let Some(state) = reg.get_state(path) {
        return Some(state);
    }
    if !reg.in_flight.insert(path.to_string()) {
        return Some(WorkspaceImageState::Loading);
    }
    drop(reg);

    let (tx, rx) = tokio::sync::oneshot::channel();
    let fetch_path = path.to_string();
    let fetch_fs = fs;
    // The app holds a Tokio runtime for its whole lifetime (main.rs enters
    // it before gpui starts), so tokio::spawn works from render code.
    tokio::spawn(async move {
        let state = match fetch_fs.read_file_bytes(&fetch_path).await {
            Ok((bytes, content_type)) => decode_off_runtime(bytes, content_type).await,
            Err(_) => WorkspaceImageState::Failed,
        };
        let _ = tx.send(state);
    });
    let cache_path = path.to_string();
    cx.spawn(async move |cx| {
        let state = rx.await.unwrap_or(WorkspaceImageState::Failed);
        cx.update(|cx| {
            let mut evicted = Vec::new();
            if let Ok(mut reg) = REGISTRY.lock() {
                reg.in_flight.remove(&cache_path);
                evicted = reg.insert_state(cache_path.clone(), state);
            }
            release_images(evicted, cx);
            cx.refresh_windows();
        });
    })
    .detach();
    Some(WorkspaceImageState::Loading)
}

/// Decode raw bytes into a `gpui::Image` when the content type (or magic
/// bytes) names a format GPUI can paint.
fn decode_image(bytes: &[u8], content_type: &str) -> Option<Arc<gpui::Image>> {
    // The header wins over the declared type: a JPEG labelled PNG paints nothing.
    let sniffed = if bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47]) {
        Some(gpui::ImageFormat::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(gpui::ImageFormat::Jpeg)
    } else if bytes.starts_with(b"GIF8") {
        Some(gpui::ImageFormat::Gif)
    } else if bytes.starts_with(b"RIFF") && bytes.len() > 12 && &bytes[8..12] == b"WEBP" {
        Some(gpui::ImageFormat::Webp)
    } else {
        None
    };
    let format = sniffed.or_else(|| gpui::ImageFormat::from_mime_type(content_type))?;
    Some(Arc::new(gpui::Image::from_bytes(format, bytes.to_vec())))
}

/// Decoding and re-encoding a screenshot is CPU-bound. The Tokio workers also
/// drive every request and the iroh tunnel, so it must not run on them.
async fn decode_off_runtime(bytes: Vec<u8>, content_type: String) -> WorkspaceImageState {
    static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let Ok(_permit) = LIMIT.acquire().await else {
        return WorkspaceImageState::Failed;
    };
    tokio::task::spawn_blocking(move || ready_state(&bytes, &content_type, TILE_THUMB_MAX))
        .await
        .unwrap_or(WorkspaceImageState::Failed)
}

/// Decode once into a tile-sized thumbnail plus the untouched original.
/// Falls back to the original when the format cannot be re-decoded (GIF
/// stays animated) or is already small enough.
fn ready_state(bytes: &[u8], content_type: &str, max: (u32, u32)) -> WorkspaceImageState {
    let Some(full) = decode_image(bytes, content_type) else {
        return WorkspaceImageState::Failed;
    };
    let dims = crate::image_dimensions(bytes);
    let image = match dims {
        Some((w, h)) if w > max.0 || h > max.1 => {
            downscale(bytes, max).unwrap_or_else(|| full.clone())
        }
        _ => full.clone(),
    };
    WorkspaceImageState::Ready { image, full, dims }
}

fn downscale(bytes: &[u8], (max_w, max_h): (u32, u32)) -> Option<Arc<gpui::Image>> {
    let thumb = image::load_from_memory(bytes).ok()?.thumbnail(max_w, max_h);
    let mut out = std::io::Cursor::new(Vec::new());
    thumb.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(Arc::new(gpui::Image::from_bytes(
        gpui::ImageFormat::Png,
        out.into_inner(),
    )))
}

/// A workspace image: bounded height, rounded corners, optional alt caption,
/// click-to-zoom via the registered preview handler. While loading it shows a
/// quiet placeholder; a failed fetch falls back to the alt/path text so
/// nothing silently disappears.
#[derive(gpui::IntoElement)]
pub struct ChatImage {
    path: Arc<str>,
    alt: Option<String>,
    cwd: Option<String>,
    preview: Option<ImagePreviewHandler>,
    centered: bool,
    // Rendered-image bytes in the session store; preferred over the workspace
    // path, which may have been moved or deleted since the card was made.
    session_ref: Option<(String, String, String)>,
}

impl ChatImage {
    pub fn new(path: impl Into<Arc<str>>, cwd: Option<String>) -> Self {
        let path = path.into();
        let trimmed = path.trim();
        let path = if trimmed.len() == path.len() {
            path
        } else {
            Arc::from(trimmed)
        };
        Self {
            path,
            alt: None,
            cwd,
            preview: None,
            centered: false,
            session_ref: None,
        }
    }

    pub fn alt(mut self, alt: Option<String>) -> Self {
        self.alt = alt.filter(|a| !a.trim().is_empty());
        self
    }

    pub fn preview(mut self, handler: Option<ImagePreviewHandler>) -> Self {
        self.preview = handler;
        self
    }

    /// Center the image and its caption in the available width. Visual cards
    /// and assistant markdown images use this; composer bubbles stay left-aligned.
    pub fn session_ref(mut self, session_id: String, ref_id: String, mime_type: &str) -> Self {
        self.session_ref = Some((session_id, ref_id, mime_type.to_owned()));
        self
    }

    pub fn centered(mut self) -> Self {
        self.centered = true;
        self
    }
}

fn decode_data_uri(uri: &str) -> WorkspaceImageState {
    let Some(rest) = uri.strip_prefix("data:") else {
        return WorkspaceImageState::Failed;
    };
    let Some((meta, payload)) = rest.split_once(',') else {
        return WorkspaceImageState::Failed;
    };
    let mime = meta.split(';').next().unwrap_or("").trim();
    if !meta
        .split(';')
        .any(|p| p.trim().eq_ignore_ascii_case("base64"))
    {
        return WorkspaceImageState::Failed;
    }
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(payload.trim()) else {
        return WorkspaceImageState::Failed;
    };
    ready_state(&bytes, mime, TILE_THUMB_MAX)
}

/// Hashing a full data URI would scan megabytes on every scroll frame. A
/// length and evenly spaced samples identify the payload without that cost.
fn inline_cache_key(kind: &str, mime: &str, data: &str) -> String {
    const SAMPLE_BYTES: usize = 64;
    const SAMPLES: usize = 8;

    let bytes = data.as_bytes();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    kind.hash(&mut hasher);
    mime.hash(&mut hasher);
    bytes.len().hash(&mut hasher);
    for index in 0..SAMPLES {
        let start = bytes.len().saturating_sub(SAMPLE_BYTES) * index / (SAMPLES - 1);
        let end = (start + SAMPLE_BYTES).min(bytes.len());
        bytes[start..end].hash(&mut hasher);
    }
    format!("{kind}:{mime}:{:016x}", hasher.finish())
}

fn cached_state(
    key: String,
    decode: impl FnOnce() -> WorkspaceImageState,
) -> (String, WorkspaceImageState) {
    if let Ok(mut reg) = REGISTRY.lock()
        && let Some(state) = reg.get_state(&key)
    {
        return (key, state);
    }
    let state = decode();
    if let Ok(mut reg) = REGISTRY.lock() {
        reg.insert_state(key.clone(), state.clone());
    }
    (key, state)
}

fn cached_data_uri_state(uri: &str) -> (String, WorkspaceImageState) {
    let Some(rest) = uri.strip_prefix("data:") else {
        return (uri.to_owned(), WorkspaceImageState::Failed);
    };
    let Some((meta, payload)) = rest.split_once(',') else {
        return (uri.to_owned(), WorkspaceImageState::Failed);
    };
    let mime = meta.split(';').next().unwrap_or("").trim();
    let key = inline_cache_key("data-uri", mime, payload);
    cached_state(key, || decode_data_uri(uri))
}

/// Decoded assistant image parts, keyed by their inline payload rather than
/// decoded again whenever a virtualized row is rebuilt.
pub fn cached_inline_image_state(data: &str, mime_type: &str) -> WorkspaceImageState {
    let key = inline_cache_key("assistant-image", mime_type, data);
    cached_state(key, || {
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else {
            return WorkspaceImageState::Failed;
        };
        if bytes.is_empty() {
            return WorkspaceImageState::Failed;
        }
        ready_state(&bytes, mime_type, TILE_THUMB_MAX)
    })
    .1
}

/// The shared decode used by Markdown data URLs.
pub fn cached_data_uri_image(uri: &str) -> Option<Arc<gpui::Image>> {
    match cached_data_uri_state(uri).1 {
        WorkspaceImageState::Ready { image, .. } => Some(image),
        _ => None,
    }
}

/// Thumbnail and original of a browser-annotation screenshot: a fetched ref
/// or inline base64. Cached so scrolling never decodes it again.
pub fn annotation_images(
    session_id: Option<&str>,
    data: &str,
    cx: &mut App,
) -> WorkspaceImageState {
    if let Some(ref_id) = session_image_ref(data) {
        let Some(session_id) = session_id else {
            return WorkspaceImageState::Failed;
        };
        session_image_state(session_id, ref_id, "image/png", cx)
            .unwrap_or(WorkspaceImageState::Failed)
    } else {
        let key = inline_cache_key("annotation", "image/png", data);
        cached_state(key, || {
            match base64::engine::general_purpose::STANDARD.decode(data) {
                Ok(bytes) if !bytes.is_empty() => {
                    ready_state(&bytes, "image/png", ANNOTATION_THUMB_MAX)
                }
                _ => WorkspaceImageState::Failed,
            }
        })
        .1
    }
}

/// The quiet tile an image shows while it loads or after it cannot be shown,
/// so a row never renders as empty space.
pub fn image_notice(text: &'static str, width: f32, height: f32, theme: &Theme) -> AnyElement {
    div()
        .w(px(width))
        .h(px(height))
        .rounded(px(6.0))
        .bg(theme.inset)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text_tertiary)
                .child(text),
        )
        .into_any_element()
}

fn is_remote_url(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"http://"))
        || bytes
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"https://"))
}

fn is_data_uri(s: &str) -> bool {
    s.as_bytes()
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"data:"))
}

impl RenderOnce for ChatImage {
    fn render(self, window: &mut gpui::Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let path = self.path.as_ref();
        let is_remote = is_remote_url(path);
        let is_data = is_data_uri(path);

        let ref_state = self
            .session_ref
            .as_ref()
            .and_then(|(session, ref_id, mime)| session_image_state(session, ref_id, mime, cx));
        let use_ref = matches!(
            ref_state,
            Some(WorkspaceImageState::Ready { .. } | WorkspaceImageState::Loading)
        );
        let (display_key, state) = if use_ref {
            let (session, ref_id, _) = self.session_ref.as_ref().expect("ref state");
            (Arc::from(session_image_key(session, ref_id)), ref_state)
        } else if is_remote {
            (Arc::<str>::from(path), None)
        } else if is_data {
            let (key, st) = cached_data_uri_state(path);
            (Arc::from(key), Some(st))
        } else {
            let target = workspace_image_target(path).unwrap_or_else(|| path.to_owned());
            let abs = resolve_workspace_path(&target, self.cwd.as_deref());
            let st = workspace_image_state(&abs, cx);
            (Arc::from(abs), st)
        };

        let caption = self.alt.clone().unwrap_or_default();
        let ready = match &state {
            Some(WorkspaceImageState::Ready { image, full, dims }) => {
                Some((image.clone(), full.clone(), *dims))
            }
            _ => None,
        };
        let preview = self.preview.clone().or_else(workspace_image_preview);

        let mut col = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when(self.centered, |el| el.items_center())
            .when(!self.centered, |el| el.items_start())
            .gap(px(4.0));
        match state {
            Some(WorkspaceImageState::Ready { .. }) => {
                let (image, full, dims) = ready.expect("ready state carries an image");
                let scale_factor = window.scale_factor();
                let sized = dims.and_then(|(w, h)| {
                    if w == 0 || h == 0 {
                        return None;
                    }
                    let lw = w as f32 / scale_factor;
                    let lh = h as f32 / scale_factor;
                    let s = (560.0 / lw).min(320.0 / lh).min(1.0);
                    Some((lw * s, lh * s))
                });
                let tile = div()
                    .id(gpui::ElementId::Name(
                        format!("chat-image-{display_key}").into(),
                    ))
                    .max_w(gpui::relative(1.0))
                    .max_h(px(320.0))
                    .rounded(px(6.0))
                    .overflow_hidden()
                    .cursor_pointer()
                    .when_some(sized, |el, (w, h)| el.w(px(w)).h(px(h)))
                    .child(match sized {
                        Some(_) => img(image)
                            .size_full()
                            .object_fit(gpui::ObjectFit::Contain)
                            .rounded(px(6.0)),
                        None => img(image)
                            .max_w(gpui::relative(1.0))
                            .max_h(px(320.0))
                            .object_fit(gpui::ObjectFit::ScaleDown)
                            .rounded(px(6.0)),
                    });
                let tile = match preview {
                    Some(handler) => tile.on_click(move |_, window, cx| {
                        (handler)(full.clone(), window, cx);
                        cx.stop_propagation();
                    }),
                    None => tile,
                };
                col = col.child(tile);
            }
            Some(WorkspaceImageState::Loading) => {
                col = col.child(
                    div()
                        .h(px(120.0))
                        .w_full()
                        .rounded(px(6.0))
                        .bg(theme.inset)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_tertiary)
                                .child("Loading image…"),
                        ),
                );
            }
            None if is_remote => {
                col = col.child(
                    div()
                        .max_w(gpui::relative(1.0))
                        .max_h(px(320.0))
                        .rounded(px(6.0))
                        .overflow_hidden()
                        .child(
                            img(display_key.as_ref().to_owned())
                                .max_w(gpui::relative(1.0))
                                .max_h(px(320.0))
                                .object_fit(gpui::ObjectFit::ScaleDown)
                                .rounded(px(6.0)),
                        ),
                );
            }
            _ => {
                col = col.child(
                    div()
                        .h(px(72.0))
                        .w_full()
                        .rounded(px(6.0))
                        .bg(theme.inset)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.text_tertiary)
                                .child("Image unavailable"),
                        ),
                );
            }
        }
        if !caption.is_empty() {
            col = col.child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.text_tertiary)
                    .when(self.centered, |el| el.text_center())
                    .child(caption),
            );
        }
        col.into_any_element()
    }
}

/// Convenience wrapper for markdown `render_image`: a workspace path becomes
/// a [ChatImage]; anything else returns `None` so the caller keeps its own
/// remote/data handling.
pub fn workspace_chat_image(
    url: &str,
    alt: &str,
    cwd: Option<&str>,
    preview: Option<ImagePreviewHandler>,
) -> Option<AnyElement> {
    let target = workspace_image_target(url)?;
    let abs = resolve_workspace_path(&target, cwd);
    Some(
        ChatImage::new(abs, None)
            .alt(Some(alt.to_string()))
            .preview(preview)
            .centered()
            .into_any_element(),
    )
}
