//! One client per server, kept apart.
//!
//! `HttpTransport` keeps its base URL and token behind shared locks, so
//! repointing one clone repoints every clone: a request or stream started for
//! one server can land on another after a switch. The manager hands out
//! clients that are built once for a server and never repointed; a changed
//! address builds a new client and leaves the old clones alone.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::client::ConsoleClient;
use crate::utils::http_transport::HttpStatusError;

/// How long to wait for a server to accept a connection. Applied to the pool
/// only as a connect timeout: SSE streams must stay open indefinitely, so no
/// total-request timeout is set here.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// What the manager last learned about a server.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ServerStatus {
    /// Not checked yet.
    #[default]
    Unknown,
    Probing,
    Online,
    /// No connection could be made, or the request timed out.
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

/// The status a failure leaves a server in, if it says anything about it.
pub fn status_after_failure(kind: FailureKind) -> Option<ServerStatus> {
    match kind {
        FailureKind::Unreachable => Some(ServerStatus::Offline),
        FailureKind::Unauthorized => Some(ServerStatus::Unauthorized),
        FailureKind::Server | FailureKind::Other => None,
    }
}

struct Entry {
    url: String,
    token: Option<String>,
    client: ConsoleClient,
    status: ServerStatus,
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
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .unwrap_or_default();
        Self {
            http,
            state: Arc::new(Mutex::new(State::default())),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Register a server, or update one already known. An unchanged address
    /// and token keep the existing client; a changed one builds a new client,
    /// and clones handed out earlier keep talking to the old address.
    /// Returns the client for the server.
    pub async fn upsert(&self, id: &str, url: &str, token: Option<String>) -> ConsoleClient {
        {
            let state = self.lock();
            if let Some(entry) = state.entries.get(id)
                && entry.url == url
                && entry.token == token
            {
                return entry.client.clone();
            }
        }
        // Built outside the lock: resolving an iroh address can take a moment.
        let client =
            ConsoleClient::with_http(Some(url.to_string()), token.clone(), self.http.clone());
        client.set_base_url(url).await;

        let mut state = self.lock();
        let status = match state.entries.get(id) {
            // Same address with a new token: what we knew about reachability
            // still holds.
            Some(entry) if entry.url == url => entry.status,
            _ => ServerStatus::Unknown,
        };
        state.entries.insert(
            id.to_string(),
            Entry {
                url: url.to_string(),
                token,
                client: client.clone(),
                status,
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

    pub fn status(&self, id: &str) -> ServerStatus {
        self.lock()
            .entries
            .get(id)
            .map(|entry| entry.status)
            .unwrap_or_default()
    }

    pub fn set_status(&self, id: &str, status: ServerStatus) {
        if let Some(entry) = self.lock().entries.get_mut(id) {
            entry.status = status;
        }
    }

    /// Record what a failed request says about the server.
    pub fn note_failure(&self, id: &str, error: &anyhow::Error) {
        if let Some(status) = status_after_failure(classify_failure(error)) {
            self.set_status(id, status);
        }
    }

    /// Check that a server answers, and record the result.
    pub async fn probe(&self, id: &str, timeout: Duration) -> ServerStatus {
        let Some(url) = self.url(id) else {
            return ServerStatus::Unknown;
        };
        self.set_status(id, ServerStatus::Probing);
        let status = match crate::utils::probe_backend(&url, timeout).await {
            Ok(()) => ServerStatus::Online,
            Err(error) => {
                status_after_failure(classify_failure(&error)).unwrap_or(ServerStatus::Offline)
            }
        };
        self.set_status(id, status);
        status
    }
}

/// The manager shared by every window of this process.
pub fn shared() -> &'static ServerConnections {
    static SHARED: std::sync::OnceLock<ServerConnections> = std::sync::OnceLock::new();
    SHARED.get_or_init(ServerConnections::new)
}
