//! Native webview hosting interface and platform integration.
//!
//! Based on the architecture from Waku (`waku/src/browser.rs`) and `docs/plan/browser.md`.
//! Manages native view geometry synchronization, visibility toggling, focus reconciliation,
//! and fallback snapshot pixel repacking.

#[cfg(not(target_os = "macos"))]
use gpui::{Bounds, Pixels};
#[cfg(not(target_os = "macos"))]
use std::cell::Cell;

/// Categorized native navigation failure reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationErrorCategory {
    ConnectionRefused,      // -1004 (NSURLErrorCannotConnectToHost)
    CannotFindHost,         // -1003 (NSURLErrorCannotFindHost)
    TimedOut,               // -1001 (NSURLErrorTimedOut)
    NotConnectedToInternet, // -1009 (NSURLErrorNotConnectedToInternet)
    SecureConnectionFailed, // -1200..=-1206 (SSL certificate error)
    ProcessTerminated,      // Web process crash / OOM
    Generic,
}

/// Rich error information returned directly by the native WebKit engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeNavigationError {
    pub code: isize,
    pub domain: String,
    pub localized_description: String,
    pub category: NavigationErrorCategory,
}

impl NativeNavigationError {
    pub fn new(code: isize, domain: String, localized_description: String) -> Self {
        let category = match code {
            -1004 => NavigationErrorCategory::ConnectionRefused,
            -1003 => NavigationErrorCategory::CannotFindHost,
            -1001 => NavigationErrorCategory::TimedOut,
            -1009 => NavigationErrorCategory::NotConnectedToInternet,
            -1206..=-1200 => NavigationErrorCategory::SecureConnectionFailed,
            _ => NavigationErrorCategory::Generic,
        };
        Self {
            code,
            domain,
            localized_description,
            category,
        }
    }

    pub fn process_crashed() -> Self {
        Self {
            code: -1,
            domain: "WKErrorDomain".to_string(),
            localized_description: "The web content process crashed or ran out of memory."
                .to_string(),
            category: NavigationErrorCategory::ProcessTerminated,
        }
    }

    pub fn title(&self) -> &'static str {
        match self.category {
            NavigationErrorCategory::ConnectionRefused => "This site can’t be reached",
            NavigationErrorCategory::CannotFindHost => "Server not found",
            NavigationErrorCategory::TimedOut => "Connection timed out",
            NavigationErrorCategory::NotConnectedToInternet => "You’re offline",
            NavigationErrorCategory::SecureConnectionFailed => "Your connection is not private",
            NavigationErrorCategory::ProcessTerminated => "Web page crashed",
            NavigationErrorCategory::Generic => "Unable to load page",
        }
    }

    pub fn hint(&self, host: &str) -> String {
        match self.category {
            NavigationErrorCategory::ConnectionRefused => {
                if host.eq_ignore_ascii_case("localhost")
                    || host.starts_with("127.")
                    || host.starts_with("0.0.0.0")
                {
                    format!(
                        "\"{}\" refused to connect. Make sure your local dev server is running on this port.",
                        host
                    )
                } else {
                    format!("\"{}\" refused to connect.", host)
                }
            }
            NavigationErrorCategory::CannotFindHost => {
                format!(
                    "DNS address for \"{}\" could not be found. Check your spelling and network connection.",
                    host
                )
            }
            NavigationErrorCategory::TimedOut => {
                format!("\"{}\" took too long to respond.", host)
            }
            NavigationErrorCategory::NotConnectedToInternet => {
                "Check your internet connection and network settings.".to_string()
            }
            NavigationErrorCategory::SecureConnectionFailed => {
                format!(
                    "The security certificate for \"{}\" is invalid, self-signed, or untrusted.",
                    host
                )
            }
            NavigationErrorCategory::ProcessTerminated => {
                "Something went wrong while displaying this webpage. Reload to restore it."
                    .to_string()
            }
            NavigationErrorCategory::Generic => self.localized_description.clone(),
        }
    }
}

/// Callbacks the host invokes on the owning view. The host calls these from
/// native handlers, so each callback must hop to the GPUI context itself (see
/// the `Deferred` helper at each call site).
pub struct HostCallbacks {
    pub on_responder_change: Box<dyn Fn(bool)>,
    pub on_nav_start: Box<dyn Fn()>,
    pub on_nav_finish: Box<dyn Fn()>,
    pub on_nav_error: Box<dyn Fn(NativeNavigationError)>,
}

/// Optional web content and behavior for a new host surface. The wry backend
/// maps every field 1:1 to a `WebViewBuilder` option; unset fields keep wry
/// defaults.
pub struct HostContent {
    pub user_agent: Option<String>,
    pub initialization_script: Option<String>,
    pub html: Option<String>,
    pub allow_navigation: Option<Box<dyn Fn(String) -> bool>>,
    pub on_ipc: Option<Box<dyn Fn(String)>>,
    pub on_title: Option<Box<dyn Fn(String)>>,
    pub on_new_window_url: Option<Box<dyn Fn(String)>>,
}

/// Shared snapshot result slot. `Arc<Mutex>` (not `Rc<RefCell>`) so the
/// WebKit completion handler can hand the encoded PNG to a background
/// thread for the decode/crop/re-encode without blocking the UI.
pub type SnapshotSlot = std::sync::Arc<std::sync::Mutex<Option<Result<Vec<u8>, String>>>>;

/// Result of a cropped element capture: the element PNG plus the full
/// frame it was cropped from, so the caller can stand the full frame in
/// as a cover without taking a second snapshot (each WebKit snapshot
/// visibly flashes the page while it renders).
pub struct CroppedSnapshot {
    pub png: Vec<u8>,
    pub full_png: Vec<u8>,
}

pub type CroppedSlot = std::sync::Arc<std::sync::Mutex<Option<Result<CroppedSnapshot, String>>>>;

#[cfg(target_os = "macos")]
mod macos_host {
    use std::cell::Cell;

    use gpui::{Bounds, DevicePixels, Pixels, Window, WindowCompositionSurface};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{NSView, NSWindow, NSEvent, NSEventMask};
    use objc2_foundation::{
        MainThreadMarker, NSError, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
    };
    use objc2_foundation::{NSURL, NSURLResponse};
    use objc2_web_kit::{
        WKDownload, WKDownloadDelegate, WKNavigationDelegate, WKNavigationResponse,
        WKNavigationResponsePolicy, WKWebView,
    };
    use wry::WebViewExtMacOS;
    use wry::dpi::{LogicalPosition, LogicalSize};

    use super::{HostCallbacks, HostContent, NativeNavigationError};
    use crate::browser::native_utils::ResponderObserver;
    use crate::markdown::file_links::has_valid_web_host;

    pub(super) struct NavigationDelegateIvars {
        on_start: Box<dyn Fn()>,
        on_finish: Box<dyn Fn()>,
        on_error: Box<dyn Fn(NativeNavigationError)>,
        // WKDownload only holds its delegate weakly.
        download_delegate: Retained<ConsoleDownloadDelegate>,
    }

    define_class!(
        #[unsafe(super(objc2::runtime::NSObject))]
        #[thread_kind = MainThreadOnly]
        pub(super) struct ConsoleDownloadDelegate;

        impl ConsoleDownloadDelegate {
            #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
            fn decide_destination(
                &self,
                _download: &WKDownload,
                _response: &NSURLResponse,
                suggested_filename: &NSString,
                handler: &block2::Block<dyn Fn(*const NSURL)>,
            ) {
                let name = std::path::Path::new(&suggested_filename.to_string())
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| "download".to_string());
                let dir = std::env::var_os("HOME")
                    .map(|home| std::path::PathBuf::from(home).join("Downloads"))
                    .unwrap_or_else(std::env::temp_dir);
                let _ = std::fs::create_dir_all(&dir);
                let (stem, ext) = match name.rsplit_once('.') {
                    Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
                    _ => (name.clone(), String::new()),
                };
                let mut destination = dir.join(&name);
                let mut counter = 1;
                while destination.exists() {
                    destination = dir.join(format!("{stem} ({counter}){ext}"));
                    counter += 1;
                }
                let path = NSString::from_str(&destination.display().to_string());
                let url = NSURL::fileURLWithPath_isDirectory(&path, false);
                handler.call((Retained::as_ptr(&url),));
            }
        }

        unsafe impl NSObjectProtocol for ConsoleDownloadDelegate {}
        unsafe impl WKDownloadDelegate for ConsoleDownloadDelegate {}
    );

    impl ConsoleDownloadDelegate {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let delegate = Self::alloc(mtm).set_ivars(());
            unsafe { msg_send![super(delegate), init] }
        }
    }

    define_class!(
        #[unsafe(super(objc2::runtime::NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = NavigationDelegateIvars]
        pub(super) struct ConsoleNavigationDelegate;

        impl ConsoleNavigationDelegate {
            #[unsafe(method(webView:didStartProvisionalNavigation:))]
            fn did_start(&self, _webview: &WKWebView, _nav: *mut AnyObject) {
                (self.ivars().on_start)();
            }

            #[unsafe(method(webView:didFinishNavigation:))]
            fn did_finish(&self, _webview: &WKWebView, _nav: *mut AnyObject) {
                (self.ivars().on_finish)();
            }

            #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
            fn did_fail_provisional(
                &self,
                _webview: &WKWebView,
                _nav: *mut AnyObject,
                error: &NSError,
            ) {
                let code = error.code();
                let domain = error.domain().to_string();
                let desc = error.localizedDescription().to_string();
                let err = NativeNavigationError::new(code, domain, desc);
                (self.ivars().on_error)(err);
            }

            #[unsafe(method(webView:didFailNavigation:withError:))]
            fn did_fail(&self, _webview: &WKWebView, _nav: *mut AnyObject, error: &NSError) {
                let code = error.code();
                let domain = error.domain().to_string();
                let desc = error.localizedDescription().to_string();
                let err = NativeNavigationError::new(code, domain, desc);
                (self.ivars().on_error)(err);
            }

            #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
            fn decide_response_policy(
                &self,
                _webview: &WKWebView,
                response: &WKNavigationResponse,
                handler: &block2::Block<dyn Fn(WKNavigationResponsePolicy)>,
            ) {
                let attachment = unsafe {
                    let http_response = response.response();
                    let http: &AnyObject = &http_response;
                    let is_http: bool =
                        msg_send![http, respondsToSelector: objc2::sel!(valueForHTTPHeaderField:)];
                    is_http && {
                        let header: Option<Retained<NSString>> = msg_send![
                            http,
                            valueForHTTPHeaderField: &*NSString::from_str("Content-Disposition")
                        ];
                        header.is_some_and(|value| {
                            value.to_string().trim_start().to_lowercase().starts_with("attachment")
                        })
                    }
                };
                let download = attachment || !unsafe { response.canShowMIMEType() };
                handler.call((if download {
                    WKNavigationResponsePolicy::Download
                } else {
                    WKNavigationResponsePolicy::Allow
                },));
            }

            #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
            fn response_became_download(
                &self,
                _webview: &WKWebView,
                _response: &WKNavigationResponse,
                download: &WKDownload,
            ) {
                unsafe {
                    download.setDelegate(Some(ProtocolObject::from_ref(
                        &*self.ivars().download_delegate,
                    )));
                }
            }

            #[unsafe(method(webViewWebContentProcessDidTerminate:))]
            fn process_crashed(&self, _webview: &WKWebView) {
                (self.ivars().on_error)(NativeNavigationError::process_crashed());
            }
        }

        unsafe impl NSObjectProtocol for ConsoleNavigationDelegate {}
        unsafe impl WKNavigationDelegate for ConsoleNavigationDelegate {}
    );

    impl ConsoleNavigationDelegate {
        fn new(
            wk: &WKWebView,
            on_start: Box<dyn Fn()>,
            on_finish: Box<dyn Fn()>,
            on_error: Box<dyn Fn(NativeNavigationError)>,
        ) -> Retained<Self> {
            let mtm = MainThreadMarker::new()
                .expect("ConsoleNavigationDelegate must be created on main thread");
            let delegate = Self::alloc(mtm).set_ivars(NavigationDelegateIvars {
                on_start,
                on_finish,
                on_error,
                download_delegate: ConsoleDownloadDelegate::new(mtm),
            });
            let delegate: Retained<Self> = unsafe { msg_send![super(delegate), init] };
            unsafe {
                wk.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            }
            delegate
        }
    }

    struct SurfaceWindowHandle(raw_window_handle::AppKitWindowHandle);

    impl raw_window_handle::HasWindowHandle for SurfaceWindowHandle {
        fn window_handle(
            &self,
        ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
            // SAFETY: the composition surface's NSView outlives `build_as_child`.
            Ok(unsafe {
                raw_window_handle::WindowHandle::borrow_raw(
                    raw_window_handle::RawWindowHandle::AppKit(self.0),
                )
            })
        }
    }

    pub struct WebviewHost {
        pub webview: wry::WebView,
        wk: Retained<WKWebView>,
        surface: WindowCompositionSurface,
        last_bounds: Cell<Option<Bounds<DevicePixels>>>,
        last_clip: Cell<Option<Bounds<DevicePixels>>>,
        visible: Cell<bool>,
        _responder_observer: Option<Retained<ResponderObserver>>,
        _navigation_delegate: Option<Retained<ConsoleNavigationDelegate>>,
        _wheel_monitor: Option<Retained<AnyObject>>,
    }

    impl WebviewHost {
        /// Builds the native child view for `window`, wiring `content` and
        /// `callbacks`.
        pub fn create(
            window: &mut Window,
            content: HostContent,
            callbacks: HostCallbacks,
        ) -> Result<Self, String> {
            // Hidden at a sane size, not 0x0: a page loading in a background
            // tab would lay out at zero width. `sync_bounds` sets the real
            // size when shown.
            let mut builder = wry::WebViewBuilder::new()
                .with_bounds(wry::Rect {
                    position: LogicalPosition::new(0.0, 0.0).into(),
                    size: LogicalSize::new(800.0, 600.0).into(),
                })
                .with_visible(false)
                .with_focused(false)
                .with_accept_first_mouse(true)
                .with_devtools(true);
            if let Some(user_agent) = content.user_agent {
                builder = builder.with_user_agent(user_agent);
            }
            if let Some(script) = content.initialization_script {
                builder = builder.with_initialization_script(script);
            }
            if let Some(html) = content.html {
                builder = builder.with_html(html);
            }
            if let Some(allow_navigation) = content.allow_navigation {
                builder = builder.with_navigation_handler(allow_navigation);
            }
            if let Some(on_ipc) = content.on_ipc {
                builder = builder.with_ipc_handler(move |request: wry::http::Request<String>| {
                    on_ipc(request.body().clone());
                });
            }
            if let Some(on_title) = content.on_title {
                builder = builder.with_document_title_changed_handler(on_title);
            }
            if let Some(on_new_window_url) = content.on_new_window_url {
                builder = builder.with_new_window_req_handler(move |url, _features| {
                    on_new_window_url(url);
                    wry::NewWindowResponse::Deny
                });
            }
            let composition = window
                .enable_window_composition()
                .map_err(|error| error.to_string())?;
            let surface = composition
                .create_native_surface()
                .map_err(|error| error.to_string())?;
            let surface_handle = surface
                .platform_surface()
                .map_err(|error| error.to_string())?
                .platform_handle()
                .map_err(|error| error.to_string())?;
            let ns_view_ptr = surface_handle
                .downcast::<usize>()
                .map(|handle| *handle as *mut std::ffi::c_void)
                .map_err(|_| "native surface did not provide an AppKit view".to_string())?;
            let ns_view = std::ptr::NonNull::new(ns_view_ptr)
                .ok_or_else(|| "native surface AppKit view pointer was null".to_string())?;
            let parent_handle =
                SurfaceWindowHandle(raw_window_handle::AppKitWindowHandle::new(ns_view));

            match builder.build_as_child(&parent_handle) {
                Ok(webview) => Ok(Self::with_navigation_callbacks(
                    webview,
                    surface,
                    callbacks.on_responder_change,
                    callbacks.on_nav_start,
                    callbacks.on_nav_finish,
                    callbacks.on_nav_error,
                )),
                Err(error) => Err(error.to_string()),
            }
        }

        fn with_navigation_callbacks(
            webview: wry::WebView,
            surface: WindowCompositionSurface,
            on_responder_change: Box<dyn Fn(bool)>,
            on_nav_start: Box<dyn Fn()>,
            on_nav_finish: Box<dyn Fn()>,
            on_nav_error: Box<dyn Fn(NativeNavigationError)>,
        ) -> Self {
            let wk: Retained<WKWebView> = Retained::into_super(webview.webview());
            let _ = surface
                .platform_surface()
                .and_then(|platform| platform.set_visible(false));
            let responder_observer = wk
                .window()
                .map(|window| ResponderObserver::new(window, on_responder_change));
            let navigation_delegate =
                ConsoleNavigationDelegate::new(&wk, on_nav_start, on_nav_finish, on_nav_error);
            Self {
                webview,
                wk,
                surface,
                last_bounds: Cell::new(None),
                last_clip: Cell::new(None),
                visible: Cell::new(false),
                _responder_observer: responder_observer,
                _navigation_delegate: Some(navigation_delegate),
                _wheel_monitor: None,
            }
        }

        pub fn wk(&self) -> &WKWebView {
            &self.wk
        }

        pub fn ns_view(&self) -> &NSView {
            &self.wk
        }

        pub fn sync_bounds(&self, bounds: Bounds<Pixels>, scale: f32) {
            let device_bounds = bounds.to_device_pixels(scale);
            if self.last_bounds.get() == Some(device_bounds) && self.last_clip.get().is_none() {
                return;
            }
            self.last_bounds.set(Some(device_bounds));
            self.last_clip.set(None);
            let _ = self
                .surface
                .platform_surface()
                .and_then(|platform| platform.set_bounds(device_bounds));
            let _ = self.webview.set_bounds(wry::Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: LogicalSize::new(
                    f64::from(bounds.size.width).max(0.0),
                    f64::from(bounds.size.height).max(0.0),
                )
                .into(),
            });
        }

        /// Places the page at `bounds` but shows only the `visible` part of it.
        /// The composition surface's `NSView` masks to bounds, so sizing it to
        /// `clipped` and offsetting `WKWebView` inside keeps the page at full
        /// size (no reflow) while clipping to the scroll viewport.
        pub fn sync_bounds_clipped(
            &self,
            bounds: Bounds<Pixels>,
            visible: Bounds<Pixels>,
            scale: f32,
        ) {
            let clipped = visible.intersect(&bounds);
            if f32::from(clipped.size.width) < 1.0 || f32::from(clipped.size.height) < 1.0 {
                self.set_visible(false);
                return;
            }
            let device_bounds = bounds.to_device_pixels(scale);
            let device_clip = clipped.to_device_pixels(scale);
            if self.last_bounds.get() != Some(device_bounds)
                || self.last_clip.get() != Some(device_clip)
            {
                self.last_bounds.set(Some(device_bounds));
                self.last_clip.set(Some(device_clip));
                let _ = self
                    .surface
                    .platform_surface()
                    .and_then(|platform| platform.set_bounds(device_clip));
                let bx = f64::from(bounds.origin.x);
                let by = f64::from(bounds.origin.y);
                let bw = f64::from(bounds.size.width).max(0.0);
                let bh = f64::from(bounds.size.height).max(0.0);
                let cx = f64::from(clipped.origin.x);
                let cy = f64::from(clipped.origin.y);
                let ch = f64::from(clipped.size.height).max(0.0);
                self.wk.setFrame(NSRect::new(
                    NSPoint::new(bx - cx, ch - (by - cy) - bh),
                    NSSize::new(bw, bh),
                ));
            }
            self.set_visible(true);
        }

        pub fn set_visible(&self, visible: bool) {
            if self.visible.get() == visible {
                return;
            }
            self.visible.set(visible);
            // A hidden view that keeps the first responder swallows every key.
            if !visible && self.native_focus_within() {
                self.focus_parent();
            }
            let _ = self
                .surface
                .platform_surface()
                .and_then(|platform| platform.set_visible(visible));
            let _ = self.webview.set_visible(visible);
        }

        pub fn native_focus_within(&self) -> bool {
            let view = self.ns_view();
            let Some(window) = view.window() else {
                return false;
            };
            window.firstResponder().is_some_and(|responder| {
                responder
                    .downcast_ref::<NSView>()
                    .is_some_and(|responder| responder.isDescendantOf(view))
            })
        }

        /// Returns false, loading nothing, for an address that cannot be opened.
        pub fn load_url(&self, url: &str) -> bool {
            // wry unwraps `URLWithString`, and release builds abort on panic.
            if !has_valid_web_host(url) || NSURL::URLWithString(&NSString::from_str(url)).is_none()
            {
                return false;
            }
            let _ = self.webview.load_url(url);
            true
        }

        /// Committed URL of the underlying `WKWebView`, if any.
        /// Nil-safe (unlike `wry::WebView::url`, which unwraps): a fresh
        /// webview has no URL until its first navigation commits.
        pub fn current_url(&self) -> Option<String> {
            let absolute = unsafe { self.wk.URL() }?.absoluteString()?;
            let bytes_ptr = absolute.UTF8String();
            if bytes_ptr.is_null() {
                return None;
            }
            // 4 represents UTF-8 string encoding.
            let len = absolute.lengthOfBytesUsingEncoding(4);
            if len == 0 {
                return None;
            }
            let bytes = unsafe { std::slice::from_raw_parts(bytes_ptr as *const u8, len) };
            let url = std::str::from_utf8(bytes).ok()?;
            (!url.is_empty()).then(|| url.to_owned())
        }

        pub fn go_back(&self) {
            let _ = self.webview.go_back();
        }

        pub fn go_forward(&self) {
            let _ = self.webview.go_forward();
        }

        pub fn reload(&self) {
            let _ = self.webview.reload();
        }

        pub fn hard_reload(&self) {
            unsafe { self.wk().reloadFromOrigin() };
        }

        pub fn stop(&self) {
            unsafe { self.wk().stopLoading() };
        }

        /// Evaluate JS directly on the `WKWebView`. wry's `evaluate_script`
        /// queues scripts until its own navigation delegate sees the first
        /// commit, but `ConsoleNavigationDelegate` replaces that delegate, so
        /// the queue would never flush and every script would be dropped.
        pub fn evaluate_script(&self, script: &str) {
            unsafe {
                self.wk
                    .evaluateJavaScript_completionHandler(&NSString::from_str(script), None);
            }
        }

        /// Capture the visible page as PNG. The completion handler fires on
        /// the main thread and writes into `slot`, which the caller polls.
        pub fn take_snapshot(&self, slot: super::SnapshotSlot) {
            use block2::RcBlock;
            use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
            use objc2_foundation::{NSDictionary, NSError};
            use objc2_web_kit::WKSnapshotConfiguration;

            let slot_for_error = slot.clone();
            let handler = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
                let result = (|| {
                    if image.is_null() {
                        let detail = unsafe { error.as_ref() }
                            .map(|e| e.localizedDescription().to_string())
                            .unwrap_or_else(|| "no image returned".to_string());
                        return Err(format!("Snapshot failed: {detail}"));
                    }
                    let image = unsafe { &*image };
                    let tiff = image
                        .TIFFRepresentation()
                        .ok_or_else(|| "Snapshot had no bitmap data".to_string())?;
                    let rep = NSBitmapImageRep::imageRepWithData(&tiff)
                        .ok_or_else(|| "Could not decode snapshot bitmap".to_string())?;
                    let props = NSDictionary::new();
                    let png = unsafe {
                        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props)
                    }
                    .ok_or_else(|| "Could not encode snapshot as PNG".to_string())?;
                    Ok(png.to_vec())
                })();
                *slot.lock().unwrap() = Some(result);
            });
            let Some(mtm) = MainThreadMarker::new() else {
                *slot_for_error.lock().unwrap() =
                    Some(Err("Snapshot must run on the main thread".to_string()));
                return;
            };
            unsafe {
                let config = WKSnapshotConfiguration::new(mtm);
                self.wk
                    .takeSnapshotWithConfiguration_completionHandler(Some(&config), &handler);
            }
        }

        /// Cropped PNG of one element: full snapshot, then crop the picked
        /// rect in Rust with the `image` crate. Inspector bounds are CSS
        /// pixels with a viewport top-left origin and the PNG shares that
        /// origin, so no Y-flip applies here. Falls back to the full PNG
        /// on any error or an empty rect. `setRect:` native cropping was
        /// removed earlier (selector crash + point-vs-pixel offset).
        pub fn take_snapshot_cropped(&self, rect: (f64, f64, f64, f64), slot: super::CroppedSlot) {
            use block2::RcBlock;
            use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
            use objc2_foundation::{NSDictionary, NSError};
            use objc2_web_kit::WKSnapshotConfiguration;

            let (x, y, w, h) = rect;
            let view_w = self.wk.frame().size.width;
            let slot_for_error = slot.clone();
            let handler = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
                let result = (|| {
                    if image.is_null() {
                        let detail = unsafe { error.as_ref() }
                            .map(|e| e.localizedDescription().to_string())
                            .unwrap_or_else(|| "no image returned".to_string());
                        return Err(format!("Snapshot failed: {detail}"));
                    }
                    let image = unsafe { &*image };
                    let tiff = image
                        .TIFFRepresentation()
                        .ok_or_else(|| "Snapshot had no bitmap data".to_string())?;
                    let rep = NSBitmapImageRep::imageRepWithData(&tiff)
                        .ok_or_else(|| "Could not decode snapshot bitmap".to_string())?;
                    let props = NSDictionary::new();
                    let full_png = unsafe {
                        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props)
                    }
                    .ok_or_else(|| "Could not encode snapshot as PNG".to_string())?
                    .to_vec();
                    // Decode/crop/re-encode off the main thread: doing it in
                    // this handler froze the UI for ~a second (the page
                    // appeared to go blank while the screenshot was taken).
                    let slot = slot.clone();
                    if w > 0.0 && h > 0.0 {
                        std::thread::spawn(move || {
                            let cover_png = full_png.clone();
                            let result = match image::load_from_memory(&full_png) {
                                Ok(img) => {
                                    let (pw, ph) = (img.width(), img.height());
                                    let scale = if view_w > 0.0 {
                                        pw as f64 / view_w
                                    } else {
                                        1.0
                                    };
                                    let cx0 = (x * scale).round().clamp(0.0, pw as f64) as u32;
                                    let cy0 = (y * scale).round().clamp(0.0, ph as f64) as u32;
                                    let cw = (w * scale)
                                        .round()
                                        .max(1.0)
                                        .min((pw.saturating_sub(cx0)) as f64)
                                        as u32;
                                    let ch = (h * scale)
                                        .round()
                                        .max(1.0)
                                        .min((ph.saturating_sub(cy0)) as f64)
                                        as u32;
                                    if cw > 0 && ch > 0 {
                                        let cropped = img.crop_imm(cx0, cy0, cw, ch);
                                        let mut buf = Vec::new();
                                        match cropped.write_to(
                                            &mut std::io::Cursor::new(&mut buf),
                                            image::ImageFormat::Png,
                                        ) {
                                            Ok(()) => buf,
                                            Err(_) => full_png,
                                        }
                                    } else {
                                        full_png
                                    }
                                }
                                Err(_) => full_png,
                            };
                            *slot.lock().unwrap() = Some(Ok(super::CroppedSnapshot {
                                png: result,
                                full_png: cover_png,
                            }));
                        });
                    } else {
                        let full_png_clone = full_png.clone();
                        *slot.lock().unwrap() = Some(Ok(super::CroppedSnapshot {
                            png: full_png,
                            full_png: full_png_clone,
                        }));
                    }
                    Ok(())
                })();
                // Success is written by the background thread; surface the
                // synchronous failures from the handler itself.
                if let Err(e) = result {
                    *slot.lock().unwrap() = Some(Err(e));
                }
            });
            let Some(mtm) = MainThreadMarker::new() else {
                *slot_for_error.lock().unwrap() =
                    Some(Err("Snapshot must run on the main thread".to_string()));
                return;
            };
            unsafe {
                let config = WKSnapshotConfiguration::new(mtm);
                self.wk
                    .takeSnapshotWithConfiguration_completionHandler(Some(&config), &handler);
            }
        }

        pub fn open_devtools(&self) {
            unsafe {
                if let Some(inspector) = self.inspector() {
                    let _: () = objc2::msg_send![&*inspector, show];
                } else {
                    self.webview.open_devtools();
                }
            }
        }

        pub fn close_devtools(&self) {
            unsafe {
                if let Some(inspector) = self.inspector() {
                    let _: () = objc2::msg_send![&*inspector, close];
                } else {
                    self.webview.close_devtools();
                }
            }
        }

        pub fn is_devtools_open(&self) -> bool {
            unsafe {
                if let Some(inspector) = self.inspector() {
                    let visible: bool = objc2::msg_send![&*inspector, isVisible];
                    visible
                } else {
                    self.webview.is_devtools_open()
                }
            }
        }

        fn inspector(&self) -> Option<Retained<AnyObject>> {
            unsafe {
                use objc2::runtime::NSObjectProtocol;
                let sel = objc2::runtime::Sel::register(c"_inspector");
                if self.wk.respondsToSelector(sel) {
                    let inspector: *mut AnyObject = objc2::msg_send![&*self.wk, _inspector];
                    if !inspector.is_null() {
                        return Retained::retain(inspector);
                    }
                }
                None
            }
        }

        pub fn focus(&self) {
            let _ = self.webview.focus();
        }

        pub fn focus_parent(&self) {
            if let Some(window) = self.ns_view().window()
                && let Some(content_view) = window.contentView()
            {
                // GPUI takes keystrokes on its own view, the content view's
                // child that hosts this webview. Handing the keyboard to the
                // content view itself leaves every key with nowhere to go.
                // SAFETY: plain AppKit view-hierarchy reads on the main thread.
                let gpui_view = unsafe {
                    let mut target = self.ns_view().superview();
                    let mut found = None;
                    while let Some(view) = target {
                        let parent = view.superview();
                        if parent.as_deref() == Some(&*content_view) {
                            found = Some(view);
                            break;
                        }
                        target = parent;
                    }
                    found
                };
                let responder = gpui_view.as_deref().unwrap_or(&content_view);
                let _ = window.makeFirstResponder(Some(responder));
                return;
            }
            let _ = self.webview.focus_parent();
        }

        pub fn can_go_back(&self) -> bool {
            unsafe { self.wk().canGoBack() }
        }

        pub fn can_go_forward(&self) -> bool {
            unsafe { self.wk().canGoForward() }
        }

        /// Installs a local NSEvent monitor that turns scroll-wheel events over
        /// this webview into `handler(dy)` calls (positive scrolls down) and
        /// swallows them, so the transcript scrolls instead of the page, whose
        /// content never uses the wheel. WKWebView consumes wheel events before
        /// the DOM sees them, so a page-side listener cannot do this.
        pub fn install_wheel_forwarder(
            &mut self,
            handler: std::rc::Rc<dyn Fn(f32)>,
            async_cx: gpui::AsyncApp,
        ) {
            let wk = self.wk.clone();
            let block = block2::RcBlock::new(
                move |event: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
                    let event = unsafe { event.as_ref() };
                    let handled = (|| {
                        // Only forward when the pointer is over this webview.
                        // Use the screen pointer instead of event.window():
                        // synthetic events carry no window association, and the
                        // window-number check works for both.
                        let Some(mtm) = MainThreadMarker::new() else {
                            return None;
                        };
                        let screen = NSEvent::mouseLocation();
                        let under = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(
                            screen,
                            0,
                            mtm,
                        );
                        let host_window = unsafe { wk.window() }?;
                        let host_number = unsafe { host_window.windowNumber() };
                        if under != host_number {
                            return None;
                        }
                        let point = host_window.convertPointFromScreen(screen);
                        unsafe { wk.hitTest(point) }?;
                        // AppKit scrolls up for positive deltas; the handler
                        // scrolls down for positive ones.
                        let dy = -event.scrollingDeltaY();
                        if dy != 0.0 {
                            handler(dy as f32);
                        }
                        Some(())
                    })()
                    .is_some();
                    if handled {
                        let mut async_cx = async_cx.clone();
                        let _ = async_cx.update(|cx| cx.refresh_windows());
                        std::ptr::null_mut()
                    } else {
                        std::ptr::from_ref(event).cast_mut()
                    }
                },
            );
            self._wheel_monitor = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    NSEventMask::ScrollWheel,
                    &block,
                )
            };
        }
    }

    impl Drop for WebviewHost {
        fn drop(&mut self) {
            if self.native_focus_within() {
                self.focus_parent();
            }
            unsafe {
                if let Some(monitor) = self._wheel_monitor.take() {
                    NSEvent::removeMonitor(&monitor);
                }
                self.wk.stopLoading();
                self.wk.setNavigationDelegate(None);
                self.ns_view().removeFromSuperview();
            }
        }
    }
}

/// The desktop's only native webview backend: WKWebView via wry. The Devices
/// tab uses this same host; it decodes the sim-go H.264 stream with WebCodecs
/// because WKWebView hands H.264 to the OS decoder.
#[cfg(target_os = "macos")]
pub use macos_host::WebviewHost as SystemWebviewHost;

#[cfg(not(target_os = "macos"))]
pub type SystemWebviewHost = WebviewHost;

/// The browser and device tabs share the system webview host.
pub type BrowserHost = SystemWebviewHost;

#[cfg(not(target_os = "macos"))]
pub struct WebviewHost {
    last_bounds: Cell<Option<(i32, i32, i32, i32)>>,
    visible: Cell<bool>,
}

#[cfg(not(target_os = "macos"))]
impl WebviewHost {
    pub fn new() -> Self {
        Self {
            last_bounds: Cell::new(None),
            visible: Cell::new(false),
        }
    }
    pub fn sync_bounds(&self, _bounds: Bounds<Pixels>, _scale: f32) {}
    pub fn sync_bounds_clipped(
        &self,
        _bounds: Bounds<Pixels>,
        _visible: Bounds<Pixels>,
        _scale: f32,
    ) {
    }
    pub fn set_visible(&self, _visible: bool) {}
    pub fn native_focus_within(&self) -> bool {
        false
    }
    pub fn can_go_back(&self) -> bool {
        false
    }
    pub fn can_go_forward(&self) -> bool {
        false
    }
    pub fn go_back(&self) {}
    pub fn go_forward(&self) {}
    pub fn reload(&self) {}
    pub fn hard_reload(&self) {}
    pub fn stop(&self) {}
    pub fn load_url(&self, _url: &str) -> bool {
        true
    }
    pub fn current_url(&self) -> Option<String> {
        None
    }
    pub fn evaluate_script(&self, _script: &str) {}
    pub fn take_snapshot(&self, slot: super::SnapshotSlot) {
        *slot.lock().unwrap() = Some(Err("Screenshots are only supported on macOS".to_string()));
    }
    pub fn take_snapshot_cropped(&self, _rect: (f64, f64, f64, f64), slot: super::CroppedSlot) {
        *slot.lock().unwrap() = Some(Err("Screenshots are only supported on macOS".to_string()));
    }
    pub fn open_devtools(&self) {}
    pub fn close_devtools(&self) {}
    pub fn is_devtools_open(&self) -> bool {
        false
    }
    pub fn focus(&self) {}
    pub fn focus_parent(&self) {}
}
