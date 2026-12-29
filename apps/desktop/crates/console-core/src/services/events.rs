//! Server-wide realtime event stream (`GET /api/events`).
//!
//! One connection per server carries every write, sequenced so a reconnect
//! resumes with `?since=`; a cursor outside the server's ring arrives as a
//! `reset` frame and the caller refetches instead of replaying.
use crate::types::{BusEvent, BusReset};
use crate::utils::http_transport::HttpStatusError;
use crate::utils::sse_reader::{PING_HEADER, WANTED_PING_SECS};
use crate::utils::{HttpTransport, SseStreamReader};
use anyhow::{Context, Result};
use futures_util::{Stream, StreamExt};
use std::pin::Pin;

/// One frame from the bus: an entity change or a reset instruction.
#[derive(Clone, Debug)]
pub enum BusFrame {
    Event(BusEvent),
    Reset(BusReset),
}

#[derive(Clone)]
pub struct EventBusService {
    transport: HttpTransport,
}

impl EventBusService {
    pub fn new(transport: HttpTransport) -> Self {
        Self { transport }
    }

    pub async fn stream(
        &self,
        since: Option<i64>,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<BusFrame>> + Send>>> {
        let path = match since {
            Some(seq) => format!("/api/events?since={seq}"),
            None => "/api/events".to_string(),
        };
        let url = self.transport.url(&path).await;
        let resp = self
            .transport
            .client()
            .get(&url)
            .headers(self.transport.build_headers().await)
            .header(PING_HEADER, WANTED_PING_SECS)
            .send()
            .await
            .context("Failed to connect to event stream")?;
        if !resp.status().is_success() {
            // Keep the status in the error so the connection manager can sort
            // it into offline vs unpaired instead of a generic parse failure.
            return Err(anyhow::Error::new(HttpStatusError(resp.status())));
        }

        Ok(Box::pin(
            SseStreamReader::parse_named_stream(resp).filter_map(|item| async move {
                match item {
                    Err(err) => Some(Err(err)),
                    Ok(named) => match named.event.as_deref() {
                        Some("reset") => Some(
                            serde_json::from_str::<BusReset>(&named.data)
                                .map(BusFrame::Reset)
                                .with_context(|| {
                                    format!("Failed to parse reset payload: {}", named.data)
                                }),
                        ),
                        Some("bus") | Some("message") | None => Some(
                            serde_json::from_str::<BusEvent>(&named.data)
                                .map(BusFrame::Event)
                                .with_context(|| {
                                    format!("Failed to parse bus payload: {}", named.data)
                                }),
                        ),
                        Some(_) => None,
                    },
                }
            }),
        ))
    }
}
