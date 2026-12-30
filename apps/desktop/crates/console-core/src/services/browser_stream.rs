//! The live picture of an agent browser tab, over the server's
//! `/api/sessions/:id/browser/ws` socket. The same socket carries the viewer's
//! input back while it has taken control.

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;

use super::SessionService;
use crate::utils::HttpTransport;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrowserStreamStatus {
    #[default]
    Connecting,
    Streaming,
    Disconnected,
}

/// Who is driving the page, as the server reports it to this viewer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrowserControl {
    /// The agent is.
    #[default]
    Agent,
    /// This viewer is.
    You,
    /// Another device is.
    Other,
}

/// The newest state of a stream. A slow reader skips frames instead of
/// falling behind.
#[derive(Clone, Debug, Default)]
pub struct BrowserStreamState {
    pub status: BrowserStreamStatus,
    /// One JPEG.
    pub frame: Option<Arc<Vec<u8>>>,
    pub control: BrowserControl,
    /// The last thing the server refused, such as another device holding control.
    pub error: Option<String>,
    /// Why the connection last failed, until a picture arrives again.
    pub connect_error: Option<String>,
    /// What the user copied or cut on the page, for their own clipboard.
    pub copied: Option<Arc<str>>,
}

/// A running stream: its state, and a way to send the server a message.
pub struct BrowserWatch {
    pub state: watch::Receiver<BrowserStreamState>,
    /// JSON messages for the server: take, release, mouse, wheel, key, text.
    /// Sent over the live socket and dropped while it is down. When the stream
    /// ends, what is still queued is sent first.
    pub input: mpsc::UnboundedSender<String>,
}

const RETRY_DELAY: Duration = Duration::from_secs(1);
/// A connection that has not finished its handshake in this long is usually
/// dead, and a fresh try goes out on a new stream.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The server pings every 2s, so this much silence means a dead connection.
const STALL: Duration = Duration::from_secs(10);
/// Tells the server a frame arrived, so it sends no more than the link carries.
const ACK: &str = r#"{"type":"ack"}"#;

impl SessionService {
    /// Stream a tab until the returned receiver is dropped, reconnecting as
    /// needed. `width` asks for a smaller picture; servers that do not know it
    /// send the full one. `viewer` names this viewer to the server and keeps
    /// control across reconnects. Must be called inside the Tokio runtime.
    pub fn watch_browser(
        &self,
        session_id: &str,
        tab_id: &str,
        width: Option<u32>,
        viewer: &str,
    ) -> BrowserWatch {
        let (tx, rx) = watch::channel(BrowserStreamState::default());
        let (input, mut queued) = mpsc::unbounded_channel::<String>();
        let transport = self.transport.clone();
        let mut path = format!(
            "/api/sessions/{}/browser/ws?tab={}",
            urlencoding::encode(session_id),
            urlencoding::encode(tab_id)
        );
        path.push_str(&format!("&viewer={}", urlencoding::encode(viewer)));
        if let Some(width) = width {
            path.push_str(&format!("&width={width}"));
        }
        tokio::spawn(async move {
            let mut failures: u32 = 0;
            loop {
                let began = Instant::now();
                tokio::select! {
                    _ = tx.closed() => return,
                    result = stream_once(&transport, &path, &tx, &mut queued) => {
                        if let Err(error) = result {
                            log::debug!("agent browser stream ended: {error:#}");
                            failures += 1;
                            // A long outage would otherwise write a line a second.
                            if failures <= 5 || failures % 10 == 0 {
                                crate::utils::sync_log::note(format!(
                                    "browser preview: attempt {failures} failed after {}ms: {error:#}",
                                    began.elapsed().as_millis()
                                ));
                            }
                            let shown = error.root_cause().to_string();
                            tx.send_modify(|state| state.connect_error = Some(shown));
                        } else {
                            failures = 0;
                        }
                    }
                }
                tx.send_modify(|state| state.status = BrowserStreamStatus::Disconnected);
                tokio::select! {
                    _ = tx.closed() => return,
                    _ = tokio::time::sleep(RETRY_DELAY) => {}
                }
            }
        });
        BrowserWatch { state: rx, input }
    }
}

async fn stream_once(
    transport: &HttpTransport,
    path: &str,
    tx: &watch::Sender<BrowserStreamState>,
    queued: &mut mpsc::UnboundedReceiver<String>,
) -> anyhow::Result<()> {
    let url = transport.url(path).await;
    // http -> ws, https -> wss.
    let url = match url.strip_prefix("http") {
        Some(rest) => format!("ws{rest}"),
        None => url,
    };
    let request = transport.ws_request(&url).await?;
    let dialled = Instant::now();
    // Input is many small messages, which must not wait to be sent together.
    let connect = tokio_tungstenite::connect_async_with_config(request, None, true);
    let (mut socket, _) = tokio::time::timeout(CONNECT_TIMEOUT, connect)
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "the server did not answer the connection within {}s",
                CONNECT_TIMEOUT.as_secs()
            )
        })??;
    crate::utils::sync_log::note(format!(
        "browser preview: connected in {}ms",
        dialled.elapsed().as_millis()
    ));
    // Servers without heartbeats go silent on a still page, so silence only
    // means a dead connection once a ping has been seen.
    let mut saw_ping = false;
    // Older servers take an acknowledgement for input and refuse it.
    let mut acks = false;
    // Messages from before this socket opened are stale.
    while queued.try_recv().is_ok() {}
    loop {
        let message = tokio::select! {
            _ = tx.closed() => {
                // Whoever stopped the stream may have left a last message,
                // such as giving control back.
                while let Ok(text) = queued.try_recv() {
                    let _ = socket.send(Message::Text(text.into())).await;
                }
                let _ = socket.close(None).await;
                return Ok(());
            }
            Some(text) = queued.recv() => {
                socket.send(Message::Text(text.into())).await?;
                continue;
            }
            message = async {
                if saw_ping {
                    tokio::time::timeout(STALL, socket.next()).await
                } else {
                    Ok(socket.next().await)
                }
            } => message?,
        };
        match message {
            Some(Ok(Message::Binary(data))) => {
                tx.send_modify(|state| {
                    state.status = BrowserStreamStatus::Streaming;
                    state.connect_error = None;
                    state.frame = Some(Arc::new(data.to_vec()));
                });
                if acks {
                    socket.send(Message::Text(ACK.into())).await?;
                }
            }
            Some(Ok(Message::Text(text))) => {
                saw_ping |= text.contains("\"ping\"");
                acks |= apply_text(tx, &text);
            }
            Some(Ok(Message::Close(_))) | None => return Ok(()),
            Some(Ok(_)) => {}
            Some(Err(error)) => return Err(error.into()),
        }
    }
}

/// Applies a message from the server. Returns true when it is the one that says
/// the server takes acknowledgements.
fn apply_text(tx: &watch::Sender<BrowserStreamState>, text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    match value["type"].as_str() {
        Some("size") => {
            return value["protocol"]
                .as_u64()
                .is_some_and(|version| version >= 2);
        }
        Some("clipboard") => {
            if let Some(text) = value["text"].as_str() {
                tx.send_modify(|state| state.copied = Some(text.into()));
            }
        }
        Some("control") => {
            let control = match value["state"].as_str() {
                Some("you") => BrowserControl::You,
                Some("other") => BrowserControl::Other,
                _ => BrowserControl::Agent,
            };
            tx.send_modify(|state| {
                state.control = control;
                state.error = None;
            });
        }
        Some("error") => {
            let message = value["message"]
                .as_str()
                .unwrap_or("The browser refused that.");
            tx.send_modify(|state| state.error = Some(message.to_string()));
        }
        _ => {}
    }
    false
}
