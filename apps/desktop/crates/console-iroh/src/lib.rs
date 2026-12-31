//! Reaching a Console server by iroh node ID.
//!
//! The server (built with the `iroh` tag) accepts QUIC connections on the
//! `console-device/1` ALPN and bridges each bidirectional stream, byte for
//! byte, to its local HTTP port. [`Tunnel`] dials a node ID and exposes it as
//! a loopback TCP port: everything that speaks HTTP or WebSocket to
//! `http://127.0.0.1:<port>` (reqwest, tokio-tungstenite) reaches the server
//! over iroh without knowing it.

use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use iroh::endpoint::{Connection, QuicTransportConfig, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId};
use tokio::io::{AsyncWriteExt, copy};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

/// The protocol the device API speaks over iroh. Must match the server.
pub const ALPN: &[u8] = b"console-device/1";

/// How long a request waits for a stream before that is worth a log line. The
/// server caps how many are open at once, and one over the cap waits silently.
const SLOW_OPEN: Duration = Duration::from_secs(2);

struct Shared {
    endpoint: Endpoint,
    addr: EndpointAddr,
    // The live connection, dialled on first use and redialled if it drops.
    conn: Mutex<Option<Connection>>,
}

impl Shared {
    async fn ensure_conn(&self) -> Result<Connection> {
        let mut guard = self.conn.lock().await;
        if let Some(conn) = guard.as_ref() {
            // A QUIC connection is a cloneable handle, so open_bi on a dead
            // peer may hang until its idle timeout instead of failing fast.
            // Drop anything the peer has already closed before reusing it.
            if conn.close_reason().is_none() {
                return Ok(conn.clone());
            }
            *guard = None;
        }
        let conn = self
            .endpoint
            .connect(self.addr.clone(), ALPN)
            .await
            .context("connect to the server over iroh")?;
        *guard = Some(conn.clone());
        Ok(conn)
    }

    /// Forget a cached connection so the next [Self::open] dials again.
    async fn drop_conn(&self) {
        *self.conn.lock().await = None;
    }

    async fn open(&self) -> Result<(SendStream, RecvStream)> {
        let conn = self.ensure_conn().await?;
        match conn.open_bi().await {
            Ok(stream) => Ok(stream),
            Err(err) => {
                // Don't leave a dead handle cached: every later request would
                // hit the same failure until the client's connect timeout.
                log::debug!("iroh connection lost, redialling: {err}");
                self.drop_conn().await;
                let conn = self.ensure_conn().await?;
                match conn.open_bi().await {
                    Ok(stream) => Ok(stream),
                    Err(err) => {
                        self.drop_conn().await;
                        Err(err).context("open stream")
                    }
                }
            }
        }
    }
}

/// A loopback port that forwards to a Console server over iroh.
///
/// The port exists as soon as the tunnel is created; iroh is dialled on the
/// first request, so creating one never blocks on the network.
pub struct Tunnel {
    addr: SocketAddr,
    task: JoinHandle<()>,
    shared: Arc<Shared>,
}

impl Tunnel {
    /// Bind a loopback port for `node_id`. No network traffic yet.
    pub async fn new(node_id: &str) -> Result<Self> {
        // Without keep-alives a peer that vanishes (sleep, Wi-Fi change)
        // leaves the cached connection looking open, and requests wait out
        // the default idle timeout before failing.
        let transport = QuicTransportConfig::builder()
            .keep_alive_interval(Duration::from_secs(5))
            .max_idle_timeout(Some(Duration::from_secs(15).try_into()?))
            .build();
        let endpoint = Endpoint::builder(presets::N0)
            .transport_config(transport)
            .bind()
            .await
            .context("bind iroh endpoint")?;
        Self::over(endpoint, EndpointAddr::new(parse_node_id(node_id)?)).await
    }

    /// Like [`Tunnel::new`], then dial now so a bad node ID or an
    /// unreachable server fails here rather than on the first request.
    pub async fn connect(node_id: &str) -> Result<Self> {
        let tunnel = Self::new(node_id).await?;
        tunnel.shared.ensure_conn().await?;
        Ok(tunnel)
    }

    /// Dial in the background so the first request reuses the live connection
    /// instead of paying the relay wait. Fire-and-forget: a failed warm-up is
    /// only logged, and the dial simply happens again on the first request.
    pub fn warm_up(&self) {
        let shared = self.shared.clone();
        tokio::spawn(async move {
            if let Err(err) = shared.ensure_conn().await {
                log::debug!("iroh warm-up dial failed: {err:#}");
            }
        });
    }

    /// Replace the connection after the device slept or changed networks. The
    /// old one may be dead without knowing it, and everything on it would wait
    /// out the idle timeout; closing it ends those streams at once.
    pub fn reconnect(&self) {
        // Before returning, so the caller's next request cannot pick it up.
        // A held lock means a dial is already under way.
        if let Ok(mut conn) = self.shared.conn.try_lock()
            && let Some(conn) = conn.take()
        {
            conn.close(0u32.into(), b"reconnect");
        }
        let shared = self.shared.clone();
        tokio::spawn(async move {
            shared.endpoint.network_change().await;
            if let Err(err) = shared.ensure_conn().await {
                log::debug!("iroh redial failed: {err:#}");
            }
        });
    }

    /// Like [`Tunnel::new`] with an endpoint and address the caller built
    /// (tests use direct addresses and no relay).
    pub async fn over(endpoint: Endpoint, addr: EndpointAddr) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let local = listener.local_addr()?;
        let shared = Arc::new(Shared {
            endpoint,
            addr,
            conn: Mutex::new(None),
        });
        let task = tokio::spawn(accept_loop(listener, shared.clone()));
        Ok(Self {
            addr: local,
            task,
            shared,
        })
    }

    /// False once the loopback accept loop has stopped. A cached URL pointing
    /// at such a port accepts no TCP connections, so callers must rebuild the
    /// tunnel rather than retry against a dead port until their timeout.
    pub fn is_alive(&self) -> bool {
        !self.task.is_finished()
    }

    /// The loopback address to use as the base URL host.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// `http://127.0.0.1:<port>`, the base URL for the existing HTTP client.
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Parse the 64-hex node ID a pairing URL carries.
pub fn parse_node_id(node_id: &str) -> Result<EndpointId> {
    EndpointId::from_str(node_id).map_err(|e| anyhow::anyhow!("invalid iroh node id: {e}"))
}

/// Where the tunnel reports what went wrong, so the app can keep a record.
static NOTE: std::sync::OnceLock<fn(String)> = std::sync::OnceLock::new();

pub fn set_note_hook(hook: fn(String)) {
    let _ = NOTE.set(hook);
}

fn note(line: String) {
    log::warn!("{line}");
    if let Some(hook) = NOTE.get() {
        hook(line);
    }
}

async fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    let port = listener.local_addr().map(|a| a.port()).unwrap_or_default();
    loop {
        // An accept error is about one connection (aborted while queued, or
        // too many open files for a moment), not the listener: stopping here
        // left the port refusing every request until the app restarted.
        let tcp = match listener.accept().await {
            Ok((tcp, _)) => tcp,
            Err(error) => {
                note(format!(
                    "iroh port {port}: accept failed, retrying: {error}"
                ));
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let shared = shared.clone();
        tokio::spawn(async move {
            if let Err(err) = pipe(tcp, &shared).await {
                log::debug!("iroh stream ended: {err:#}");
            }
        });
    }
}

/// One local TCP connection <-> one QUIC bidirectional stream.
async fn pipe(tcp: TcpStream, shared: &Shared) -> Result<()> {
    let open = shared.open();
    tokio::pin!(open);
    let (mut send, mut recv) = match tokio::time::timeout(SLOW_OPEN, &mut open).await {
        Ok(opened) => opened?,
        Err(_) => {
            note(format!(
                "iroh: no stream to the server after {}s, still waiting",
                SLOW_OPEN.as_secs()
            ));
            open.await?
        }
    };
    let (mut tcp_r, mut tcp_w) = tcp.into_split();
    let up = async {
        copy(&mut tcp_r, &mut send).await?;
        // Half-close: the server sees EOF on the request side.
        send.finish()?;
        anyhow::Ok(())
    };
    let down = async {
        copy(&mut recv, &mut tcp_w).await?;
        tcp_w.shutdown().await?;
        anyhow::Ok(())
    };
    let (u, d) = tokio::join!(up, down);
    u?;
    d?;
    Ok(())
}
