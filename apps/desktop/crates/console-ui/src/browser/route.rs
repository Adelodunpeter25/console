//! Whose internet connection the browser panel uses.
//!
//! WebKit takes a proxy per data store from macOS 14. The symbols are looked up
//! at run time so the app still launches on older systems.

use gpui::{App, Global};
use std::rc::Rc;

/// One server the panel could browse through.
#[derive(Clone)]
pub struct RouteOption {
    pub id: String,
    pub name: String,
    pub sharing: bool,
}

/// Set by the app when a server on this computer can carry the panel's traffic.
#[derive(Clone)]
pub struct BrowserRoute {
    /// Server id; empty is direct.
    pub selected: String,
    pub options: Vec<RouteOption>,
    pub choose: Rc<dyn Fn(String, &mut App)>,
}

impl Global for BrowserRoute {}

/// Point every web view at the local proxy on `port`, or back to direct.
#[cfg(target_os = "macos")]
pub fn set_web_proxy(port: Option<u16>) -> Result<(), String> {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{
        MainThreadMarker, NSArray, NSObjectNSKeyValueCoding, NSProcessInfo, NSString,
    };
    use objc2_web_kit::WKWebsiteDataStore;
    use std::ffi::{CString, c_char, c_void};

    type Endpoint = unsafe extern "C" fn(*const c_char, *const c_char) -> *mut AnyObject;
    type Connect = unsafe extern "C" fn(*mut AnyObject, *mut c_void) -> *mut AnyObject;

    unsafe extern "C" {
        fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    let mtm = MainThreadMarker::new().ok_or("Not on the main thread.")?;
    if NSProcessInfo::processInfo()
        .operatingSystemVersion()
        .majorVersion
        < 14
    {
        return Err("Browsing through another server needs macOS 14 or newer.".to_string());
    }
    let mut proxies: Vec<Retained<AnyObject>> = Vec::new();
    if let Some(port) = port {
        let unavailable = || "This system cannot set a browser proxy.".to_string();
        let port = CString::new(port.to_string()).map_err(|_| unavailable())?;
        // SAFETY: the signatures match Network.framework's C declarations, and
        // both calls return a retained object or null.
        unsafe {
            let network = dlopen(
                c"/System/Library/Frameworks/Network.framework/Network".as_ptr(),
                1,
            );
            if network.is_null() {
                return Err(unavailable());
            }
            let endpoint = dlsym(network, c"nw_endpoint_create_host".as_ptr());
            let connect = dlsym(network, c"nw_proxy_config_create_http_connect".as_ptr());
            if endpoint.is_null() || connect.is_null() {
                return Err(unavailable());
            }
            let endpoint: Endpoint = std::mem::transmute(endpoint);
            let connect: Connect = std::mem::transmute(connect);
            let endpoint = Retained::from_raw(endpoint(c"127.0.0.1".as_ptr(), port.as_ptr()))
                .ok_or_else(unavailable)?;
            let proxy = Retained::from_raw(connect(
                Retained::as_ptr(&endpoint).cast_mut(),
                std::ptr::null_mut(),
            ))
            .ok_or_else(unavailable)?;
            proxies.push(proxy);
        }
    }
    let proxies = NSArray::from_retained_slice(&proxies);
    // SAFETY: proxyConfigurations is a documented NSArray property from macOS 14.
    unsafe {
        WKWebsiteDataStore::defaultDataStore(mtm)
            .setValue_forKey(Some(&proxies), &NSString::from_str("proxyConfigurations"));
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn set_web_proxy(_port: Option<u16>) -> Result<(), String> {
    Err("Browsing through another server is only available on macOS.".to_string())
}
