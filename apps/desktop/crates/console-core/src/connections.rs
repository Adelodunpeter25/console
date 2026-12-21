//! One client per server, kept apart.
//!
//! `HttpTransport` keeps its base URL and token behind shared locks, so
//! repointing one clone repoints every clone: a request or stream started for
//! one server can land on another after a switch. The manager hands out
//! clients that are built once for a server and never repointed; a changed
//! address builds a new client and leaves the old clones alone.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use console_shared::realtime::confirmed_offline;

use crate::client::ConsoleClient;
use crate::utils::http_transport::HttpStatusError;

pub use crate::utils::http_transport::CONNECT_TIMEOUT;

/// What the manager last learned about a server.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ServerStatus {
    /// Not checked yet.
    #[default]
    Unknown,
    Probing,
    Online,
    /// The connection dropped and is retrying; not yet confirmed offline.
    Reconnecting,
    /// No connection could be made for the whole grace window.
    Offline,
    /// The server answered 401: it is there, but this device is not paired.
    Unauthorized,
}

/// A failed request, sorted by what the caller can do about it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureKind {
    Unreachable,
    Unauthorized,
    /// The server answered with an error status.
    Server,
    Other,
}

/// Sort an error from a service call. Services return `anyhow` errors; the
/// `reqwest` error sits in the chain, so the sort looks there first.
pub fn classify_failure(error: &anyhow::Error) -> FailureKind {
    for cause in error.chain() {
        if let Some(HttpStatusError(status)) = cause.downcast_ref::<HttpStatusError>() {
            return status_kind(*status);
        }
        if let Some(reqwest_error) = cause.downcast_ref::<reqwest::Error>() {
            if reqwest_error.is_connect() || reqwest_error.is_timeout() {
                return FailureKind::Unreachable;
            }
            if let Some(status) = reqwest_error.status() {
                return status_kind(status);
            }
        }
    }
    let text = format!("{error:#}").to_lowercase();
    if text.contains("could not reach")
        || text.contains("connection refused")
        || text.contains("timed out")
        || text.contains("error sending request")
    {
        FailureKind::Unreachable
    } else if text.contains("authentication required") || text.contains("401") {
        FailureKind::Unauthorized
    } else {
        FailureKind::Other
    }
}

fn status_kind(status: reqwest::StatusCode) -> FailureKind {
    if status == reqwest::StatusCode::UNAUTHORIZED {
        FailureKind::Unauthorized
    } else if status.is_server_error() {
        FailureKind::Server
    } else {
        FailureKind::Other
    }
}

/// One server's connection and its reachability state.
struct Entry {
    url: String,
    token: Option<String>,
    client: ConsoleClient,
    status: ServerStatus,
    /// Failed connection attempts since the current online/reconnect window.
    failures: u32,
    /// When the current window began: last success, or the first failure.
    grace_started: Instant,
}

#[derive(Default)]
struct State {
    entries: HashMap<String, Entry>,
}

/// Shared by every window: one connection pool, one client per server.
#[derive(Clone)]
pub struct ServerConnections {
    http: reqwest::Client,
    state: Arc<Mutex<State>>,
}

impl Default for ServerConnections {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerConnections {
    pub fn new() -> Self {
        Self {
            http: crate::utils::http_transport::shared_http_client(),
            state: Arc::new(Mutex::new(State::default())),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Register a server, or update one already known. An unchanged address
    /// keeps the existing client, and a new token reaches every clone of it, so
    /// a stream reconnecting after a renewal is not refused. A changed address
    /// builds a new client, and clones handed out earlier keep talking to the
    /// old one. Returns the client for the server.
    pub async fn upsert(&self, id: &str, url: &str, token: Option<String>) -> ConsoleClient {
        let known = {
            let mut state = self.lock();
            state
                .entries
                .get_mut(id)
                .filter(|entry| entry.url == url)
                .map(|entry| {
                    let renewed = entry.token != token;
                    entry.token = token.clone();
                    (entry.client.clone(), renewed)
                })
        };
        if let Some((client, renewed)) = known {
            if renewed {
                client.set_auth_token(token).await;
            }
            return client;
        }
        // Built outside the lock: resolving an iroh address can take a moment.
        let client =
            ConsoleClient::with_http(Some(url.to_string()), token.clone(), self.http.clone());
        client.set_base_url(url).await;

        let mut state = self.lock();
        let (status, failures, grace_started) = match state.entries.get(id) {
            // Same address with a new token: what we knew about reachability
            // still holds.
            Some(entry) if entry.url == url => (entry.status, entry.failures, entry.grace_started),
            _ => (ServerStatus::Unknown, 0, Instant::now()),
        };
        state.entries.insert(
            id.to_string(),
            Entry {
                url: url.to_string(),
                token,
                client: client.clone(),
                status,
                failures,
                grace_started,
            },
        );
        client
    }

    /// The client for a server, if it is registered.
    pub fn get(&self, id: &str) -> Option<ConsoleClient> {
        self.lock()
            .entries
            .get(id)
            .map(|entry| entry.client.clone())
    }

    pub fn url(&self, id: &str) -> Option<String> {
        self.lock().entries.get(id).map(|entry| entry.url.clone())
    }

    pub fn remove(&self, id: &str) {
        self.lock().entries.remove(id);
    }

    /// The current status. A reconnect window that has lasted the grace
    /// period, with repeated failures, becomes Offline when read.
    pub fn status(&self, id: &str) -> ServerStatus {
        let mut state = self.lock();
        let Some(entry) = state.entries.get_mut(id) else {
            return ServerStatus::Unknown;
        };
        if entry.status == ServerStatus::Reconnecting
            && confirmed_offline(
                entry.failures,
                entry.grace_started.elapsed().as_millis() as u64,
            )
        {
            entry.status = ServerStatus::Offline;
        }
        entry.status
    }

    /// A proven live server: a stream connected, a list answered, or a probe
    /// succeeded. Clears any reconnect window.
    pub fn mark_online(&self, id: &str) {
        if let Some(entry) = self.lock().entries.get_mut(id) {
            entry.status = ServerStatus::Online;
            entry.failures = 0;
            entry.grace_started = Instant::now();
        }
    }

    /// Start a fresh reconnect window without claiming the server is down.
    /// Used when a window returns to the foreground and restarts its streams.
    pub fn begin_reconnect(&self, id: &str) {
        if let Some(entry) = self.lock().entries.get_mut(id) {
            entry.status = ServerStatus::Reconnecting;
            entry.failures = 0;
            entry.grace_started = Instant::now();
        }
    }

    /// Record one failed stream attempt. A server that answers with an HTTP
    /// error is reachable, so it goes Online; only a transport failure counts
    /// toward the offline grace.
    pub fn note_stream_failure(&self, id: &str, error: &anyhow::Error) {
        let kind = classify_failure(error);
        let mut state = self.lock();
        let Some(entry) = state.entries.get_mut(id) else {
            return;
        };
        match kind {
            FailureKind::Unauthorized => {
                entry.status = ServerStatus::Unauthorized;
                entry.failures = 0;
                entry.grace_started = Instant::now();
            }
            FailureKind::Unreachable => fail_once(entry),
            FailureKind::Server => {
                entry.status = ServerStatus::Online;
                entry.failures = 0;
                entry.grace_started = Instant::now();
            }
            FailureKind::Other => {}
        }
    }

    /// An established stream ended. This is a liveness failure even when the
    /// server process is still running.
    pub fn note_stream_lost(&self, id: &str) {
        if let Some(entry) = self.lock().entries.get_mut(id) {
            fail_once(entry);
        }
    }

    /// Check that a server answers. The result is authoritative only when the
    /// server is not already known to be online: a failed probe must not
    /// demote a healthy stream. A successful probe always promotes.
    pub async fn probe(&self, id: &str, timeout: Duration) -> ServerStatus {
        let Some((url, token)) = self
            .lock()
            .entries
            .get(id)
            .map(|entry| (entry.url.clone(), entry.token.clone()))
        else {
            return ServerStatus::Unknown;
        };
        let before = self.status(id);
        match crate::utils::probe_backend(&url, token.as_deref(), timeout).await {
            Ok(()) => self.mark_online(id),
            Err(error) => {
                if before == ServerStatus::Online {
                    self.mark_online(id);
                } else {
                    self.note_stream_failure(id, &error);
                }
            }
        }
        self.status(id)
    }
}

/// Count one failed attempt. The grace starts at the first failure in a
/// window; the server becomes Offline only after the grace with repeated
/// failures.
fn fail_once(entry: &mut Entry) {
    if entry.status == ServerStatus::Offline {
        return;
    }
    if entry.status != ServerStatus::Reconnecting {
        entry.grace_started = Instant::now();
        entry.failures = 0;
    }
    entry.failures = entry.failures.saturating_add(1);
    entry.status = if confirmed_offline(
        entry.failures,
        entry.grace_started.elapsed().as_millis() as u64,
    ) {
        ServerStatus::Offline
    } else {
        ServerStatus::Reconnecting
    };
}

/// The manager shared by every window of this process.
pub fn shared() -> &'static ServerConnections {
    static SHARED: std::sync::OnceLock<ServerConnections> = std::sync::OnceLock::new();
    SHARED.get_or_init(ServerConnections::new)
}
