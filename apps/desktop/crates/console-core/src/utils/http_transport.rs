use anyhow::{Context, Result};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::RwLock;

/// How long to wait for a server to accept a connection.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// How long an ordinary request may go without a single byte arriving. Counts
/// silence, not total time, so a slow download that keeps moving is never cut.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

fn client_builder() -> reqwest::ClientBuilder {
    // The HTTP/2 pings matter as much as the timeouts: one dead connection
    // would otherwise keep swallowing every request multiplexed onto it.
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .tcp_keepalive(Duration::from_secs(30))
        .http2_keep_alive_interval(Duration::from_secs(20))
        .http2_keep_alive_timeout(Duration::from_secs(20))
}

struct Clients {
    ordinary: reqwest::Client,
    /// For requests that may stay silent for minutes.
    slow: reqwest::Client,
}

impl Clients {
    fn new() -> Self {
        Self {
            ordinary: client_builder()
                .read_timeout(READ_TIMEOUT)
                .build()
                .unwrap_or_default(),
            slow: client_builder().build().unwrap_or_default(),
        }
    }
}

fn clients() -> &'static std::sync::RwLock<Clients> {
    static CLIENTS: OnceLock<std::sync::RwLock<Clients>> = OnceLock::new();
    CLIENTS.get_or_init(|| std::sync::RwLock::new(Clients::new()))
}

/// The process-wide client for ordinary requests. Ask for it per request: it
/// is replaced when its connections are known to be dead.
pub fn shared_http_client() -> reqwest::Client {
    clients()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .ordinary
        .clone()
}

fn shared_slow_client() -> reqwest::Client {
    clients()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .slow
        .clone()
}

/// Stop using every connection opened so far: a pooled one that died during
/// sleep would hold the next request until its timeout.
pub(super) async fn drop_connections() {
    let fresh = Clients::new();
    *clients()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = fresh;
    for tunnel in shared_tunnels().read().await.values() {
        tunnel.reconnect();
    }
}

fn shared_tunnels() -> &'static tokio::sync::RwLock<HashMap<String, Arc<console_iroh::Tunnel>>> {
    static TUNNELS: std::sync::OnceLock<
        tokio::sync::RwLock<HashMap<String, Arc<console_iroh::Tunnel>>>,
    > = std::sync::OnceLock::new();
    TUNNELS.get_or_init(Default::default)
}

/// Retrieve or create a long-lived loopback tunnel for an iroh node ID.
///
/// Tunnels are shared across the desktop process (probing, pairing, regular
/// requests) so that dialing happens once and the live connection is reused.
pub async fn get_or_create_tunnel(node_id: &str) -> Result<Arc<console_iroh::Tunnel>> {
    let registry = shared_tunnels();
    if let Some(tunnel) = registry.read().await.get(node_id)
        && tunnel.is_alive()
    {
        tunnel.warm_up();
        return Ok(tunnel.clone());
    }
    let mut write_guard = registry.write().await;
    if let Some(tunnel) = write_guard.get(node_id)
        && tunnel.is_alive()
    {
        tunnel.warm_up();
        return Ok(tunnel.clone());
    }
    let tunnel = Arc::new(console_iroh::Tunnel::new(node_id).await?);
    tunnel.warm_up();
    write_guard.insert(node_id.to_string(), tunnel.clone());
    Ok(tunnel)
}

/// Start building the tunnel and dialing for an iroh address, so the dial runs
/// while the caller still waits on something else, such as the token.
pub async fn prewarm_tunnel(url: &str) {
    if let Some(node_id) = console_shared::pairing::iroh_node_id(url.trim_end_matches('/'))
        && let Err(error) = get_or_create_tunnel(node_id).await
    {
        log::debug!("iroh prewarm for {node_id} failed: {error:#}");
    }
}

#[derive(Clone)]
pub struct HttpTransport {
    base_url: Arc<RwLock<String>>,
    /// The tunnel `base_url` points at, replaced if its port stops.
    tunnel: Arc<RwLock<Option<(String, Arc<console_iroh::Tunnel>)>>>,
    is_tunneled: Arc<RwLock<bool>>,
    auth_token: Arc<RwLock<Option<String>>>,
}

impl HttpTransport {
    pub fn new(base_url: Option<String>) -> Self {
        Self::new_with_auth(base_url, None)
    }

    pub fn new_with_auth(base_url: Option<String>, auth_token: Option<String>) -> Self {
        let resolved_url = base_url
            .or_else(|| std::env::var("CONSOLE_BACKEND_URL").ok())
            .unwrap_or_default();

        Self {
            base_url: Arc::new(RwLock::new(resolved_url)),
            tunnel: Arc::new(RwLock::new(None)),
            is_tunneled: Arc::new(RwLock::new(false)),
            auth_token: Arc::new(RwLock::new(auth_token)),
        }
    }

    /// Point the transport at a server. A `console-iroh://<node-id>` address
    /// is reached through a local tunnel: the base URL becomes the tunnel's
    /// loopback port, so HTTP and WebSocket callers need no changes. The
    /// tunnel is made without touching the network, and a background dial
    /// starts immediately so the connection is usually live by the first
    /// request. If the tunnel cannot be built the iroh address is kept, and
    /// requests fail with a clear connection error rather than reaching a
    /// stale server.
    pub async fn set_base_url(&self, url: impl Into<String>) {
        let url = url.into();
        let mut current = None;
        let (resolved, tunneled) = match console_shared::pairing::iroh_node_id(&url) {
            Some(node_id) => match self.tunnel_for(node_id).await {
                Ok(tunnel) => {
                    tunnel.warm_up();
                    let base = tunnel.base_url();
                    current = Some((node_id.to_string(), tunnel));
                    (base, true)
                }
                Err(err) => {
                    log::warn!("iroh tunnel to {node_id} failed: {err:#}");
                    (url, true)
                }
            },
            None => (url, false),
        };
        *self.is_tunneled.write().await = tunneled;
        *self.tunnel.write().await = current;
        *self.base_url.write().await = resolved;
    }

    /// Move to a new tunnel port when the one in use has stopped.
    async fn revive_tunnel(&self) {
        let dead = match self.tunnel.read().await.as_ref() {
            Some((node_id, tunnel)) if !tunnel.is_alive() => node_id.clone(),
            _ => return,
        };
        match get_or_create_tunnel(&dead).await {
            Ok(tunnel) => {
                let base = tunnel.base_url();
                super::sync_log::note(format!(
                    "iroh {}: port stopped; moved to {base}",
                    &dead[..dead.len().min(10)]
                ));
                *self.tunnel.write().await = Some((dead, tunnel));
                *self.base_url.write().await = base;
            }
            Err(error) => log::warn!("iroh tunnel to {dead} could not be rebuilt: {error:#}"),
        }
    }

    /// True when `base_url` points at a local tunnel (e.g. iroh) to a remote server.
    pub async fn is_tunneled(&self) -> bool {
        *self.is_tunneled.read().await
    }

    async fn tunnel_for(&self, node_id: &str) -> Result<Arc<console_iroh::Tunnel>> {
        get_or_create_tunnel(node_id).await
    }

    pub async fn base_url(&self) -> String {
        self.revive_tunnel().await;
        self.base_url.read().await.clone()
    }

    pub async fn set_auth_token(&self, token: Option<String>) {
        let mut auth = self.auth_token.write().await;
        *auth = token;
    }

    pub async fn auth_token(&self) -> Option<String> {
        self.auth_token.read().await.clone()
    }

    pub async fn build_headers(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        if let Some(token) = self.auth_token.read().await.as_ref()
            && let Ok(val) = HeaderValue::from_str(&format!("Bearer {}", token))
        {
            headers.insert(AUTHORIZATION, val);
        }
        headers
    }

    /// Build a websocket handshake request carrying the same bearer token as
    /// HTTP requests. Sockets to `/api/*` are behind the auth middleware and a
    /// native client has no other way to present its credential.
    pub async fn ws_request(
        &self,
        url: &str,
    ) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request> {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let mut request = url.into_client_request()?;
        if let Some(token) = self.auth_token.read().await.as_ref()
            && !token.is_empty()
        {
            let value = HeaderValue::from_str(&format!("Bearer {}", token))
                .context("invalid auth token for websocket handshake")?;
            request.headers_mut().insert(AUTHORIZATION, value);
        }
        Ok(request)
    }

    pub async fn url(&self, path: &str) -> String {
        self.revive_tunnel().await;
        let base = self.base_url.read().await;
        format!("{}{}", base.trim_end_matches('/'), path)
    }

    /// For ordinary requests: fails after a minute without any bytes.
    pub fn client(&self) -> reqwest::Client {
        shared_http_client()
    }

    /// For requests that are silent for a good reason: the server works for
    /// minutes before it answers, or the body takes minutes to upload (the
    /// read timeout runs during the upload too).
    pub fn slow_client(&self) -> reqwest::Client {
        shared_slow_client()
    }

    /// Decode a response without doing serde work on the UI executor.
    ///
    /// `reqwest::Response::json()` is lazy: its serde work runs wherever the
    /// future is polled. Desktop callers frequently poll service futures from
    /// GPUI's main executor, so the centralized path reads bytes first and
    /// moves the CPU-heavy decode to Tokio's blocking pool.
    pub async fn decode_json<T>(&self, response: reqwest::Response) -> Result<T>
    where
        T: DeserializeOwned + Send + 'static,
    {
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .context("Failed to read response body")?;
        match decode_json_bytes(bytes.to_vec()).await {
            Ok(value) => Ok(value),
            // A proxy, gateway or auth layer can answer an error with no JSON
            // body at all. Without this the caller sees a parse error and
            // cannot tell an unpaired device from a broken server.
            Err(_) if !status.is_success() => Err(anyhow::Error::new(HttpStatusError(status))),
            Err(error) => Err(error),
        }
    }
}

/// A non-success HTTP status whose body held no API error to show.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HttpStatusError(pub reqwest::StatusCode);

impl std::fmt::Display for HttpStatusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 == reqwest::StatusCode::UNAUTHORIZED {
            write!(f, "Authentication required (HTTP 401).")
        } else {
            write!(f, "Server responded with status {}.", self.0)
        }
    }
}

impl std::error::Error for HttpStatusError {}

/// The HTTP status a failed request was answered with, when it was answered.
pub fn http_status(error: &anyhow::Error) -> Option<u16> {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<HttpStatusError>())
        .map(|status| status.0.as_u16())
}

/// True when no connection was made, so the server cannot have seen the
/// request and sending it again is always safe.
pub fn never_sent(error: &anyhow::Error) -> bool {
    error
        .chain()
        .filter_map(|cause| cause.downcast_ref::<reqwest::Error>())
        .any(|error| error.is_connect())
}

/// True when the network, not the server, ended the exchange: the request may
/// or may not have been acted on.
pub fn reply_was_lost(error: &anyhow::Error) -> bool {
    match http_status(error) {
        // A proxy in front of the server answered for it.
        Some(status) => matches!(status, 502..=504),
        None => error.chain().any(|cause| cause.is::<reqwest::Error>()),
    }
}

/// Decode already-buffered JSON off the polling thread.
///
/// Prefers Tokio's blocking pool, but gpui executors poll service futures
/// outside any runtime context where `spawn_blocking` panics — fall back to
/// a plain thread there instead.
pub async fn decode_json_bytes<T>(bytes: Vec<u8>) -> Result<T>
where
    T: DeserializeOwned + Send + 'static,
{
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => handle
            .spawn_blocking(move || serde_json::from_slice::<T>(&bytes))
            .await
            .context("JSON decode worker failed")?
            .context("Failed to decode JSON response"),
        Err(_) => {
            let joined = std::thread::spawn(move || serde_json::from_slice::<T>(&bytes))
                .join()
                .map_err(|_| anyhow::anyhow!("JSON decode worker panicked"))?;
            joined.context("Failed to decode JSON response")
        }
    }
}

/// Probe an arbitrary backend URL for reachability — used by the settings
/// screen's environment editor before saving/activating a URL. A backend
/// answers `GET /api/projects`; any HTTP response within the timeout counts
/// as reachable (auth failures still prove the server is there).
/// Check that a server answers with this device's credential. A 401 comes
/// back as `HttpStatusError` so callers can tell "not paired" from "down".
pub async fn probe_backend(
    url: &str,
    token: Option<&str>,
    timeout: std::time::Duration,
) -> Result<()> {
    let trimmed = url.trim_end_matches('/');
    anyhow::ensure!(!trimmed.is_empty(), "Backend URL is empty.");
    let _tunnel;
    let iroh_base;
    let trimmed = if let Some(node_id) = console_shared::pairing::iroh_node_id(trimmed) {
        let tunnel = get_or_create_tunnel(node_id)
            .await
            .context("Could not reach the server over iroh.")?;
        iroh_base = tunnel.base_url();
        _tunnel = tunnel;
        iroh_base.as_str()
    } else {
        trimmed
    };
    let base = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };

    let mut request = shared_http_client()
        .get(format!("{base}/api/projects"))
        .timeout(timeout);
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        request = request.bearer_auth(token);
    }
    let response = request
        .send()
        .await
        .context("Could not reach the server. Is it running?")?;
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(HttpStatusError(response.status()).into());
    }
    anyhow::ensure!(
        response.status().is_success(),
        "Server responded with status {}",
        response.status()
    );
    Ok(())
}

/// Fetch raw bytes from a URL with a timeout.
pub async fn fetch_url_bytes(url: &str, timeout: std::time::Duration) -> Option<Vec<u8>> {
    let client = reqwest::Client::builder().timeout(timeout).build().ok()?;
    let response = client.get(url).send().await.ok()?;
    if response.status().is_success() {
        response.bytes().await.ok().map(|b| b.to_vec())
    } else {
        None
    }
}
