//! The live picture of an agent browser tab, over the server's
//! `/api/sessions/:id/browser/ws` socket. View-only: nothing is sent back.

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use tokio::sync::watch;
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

/// The newest state of a stream. A slow reader skips frames instead of
/// falling behind.
#[derive(Clone, Debug, Default)]
pub struct BrowserStreamState {
    pub status: BrowserStreamStatus,
    /// One JPEG.
    pub frame: Option<Arc<Vec<u8>>>,
}

const RETRY_DELAY: Duration = Duration::from_secs(1);
/// The server pings every 2s, so this much silence means a dead connection.
const STALL: Duration = Duration::from_secs(10);

impl SessionService {
    /// Stream a tab until the returned receiver is dropped, reconnecting as
    /// needed. `width` asks for a smaller picture; servers that do not know it
    /// send the full one. Must be called inside the Tokio runtime.
    pub fn watch_browser(
        &self,
        session_id: &str,
        tab_id: &str,
        width: Option<u32>,
    ) -> watch::Receiver<BrowserStreamState> {
        let (tx, rx) = watch::channel(BrowserStreamState::default());
        let transport = self.transport.clone();
        let mut path = format!(
            "/api/sessions/{}/browser/ws?tab={}",
            urlencoding::encode(session_id),
            urlencoding::encode(tab_id)
        );
        if let Some(width) = width {
            path.push_str(&format!("&width={width}"));
        }
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tx.closed() => return,
                    result = stream_once(&transport, &path, &tx) => {
                        if let Err(error) = result {
                            log::debug!("agent browser stream ended: {error:#}");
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
        rx
    }
}

async fn stream_once(
    transport: &HttpTransport,
    path: &str,
    tx: &watch::Sender<BrowserStreamState>,
) -> anyhow::Result<()> {
    let url = transport.url(path).await;
    // http -> ws, https -> wss.
    let url = match url.strip_prefix("http") {
        Some(rest) => format!("ws{rest}"),
        None => url,
    };
    let request = transport.ws_request(&url).await?;
    let (mut socket, _) =
        tokio::time::timeout(STALL, tokio_tungstenite::connect_async(request)).await??;
    // Servers without heartbeats go silent on a still page, so silence only
    // means a dead connection once a ping has been seen.
    let mut saw_ping = false;
    loop {
        let message = if saw_ping {
            tokio::time::timeout(STALL, socket.next()).await?
        } else {
            socket.next().await
        };
        match message {
            Some(Ok(Message::Binary(data))) => {
                tx.send_replace(BrowserStreamState {
                    status: BrowserStreamStatus::Streaming,
                    frame: Some(Arc::new(data.to_vec())),
                });
            }
            Some(Ok(Message::Text(text))) => saw_ping |= text.contains("\"ping\""),
            Some(Ok(Message::Close(_))) | None => return Ok(()),
            Some(Ok(_)) => {}
            Some(Err(error)) => return Err(error.into()),
        }
    }
}
