use anyhow::{Context, Result};
use eventsource_stream::Eventsource;
use futures_util::{Stream, StreamExt};
use reqwest::Response;
use serde::de::DeserializeOwned;

use crate::types::events::AgentSessionEvent;

pub struct SseStreamReader;

/// One raw SSE frame: the optional event name, its resume cursor, and its data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedEvent {
    pub event: Option<String>,
    pub id: Option<String>,
    pub data: String,
}

impl SseStreamReader {
    pub fn parse_stream(
        response: Response,
    ) -> impl Stream<Item = Result<AgentSessionEvent>> {
        Self::parse_typed_stream::<AgentSessionEvent>(response)
    }

    /// Run stream frames with their hub sequence, so the caller can track a
    /// resume cursor across reconnects.
    pub fn parse_run_stream(
        response: Response,
    ) -> impl Stream<Item = Result<(Option<u64>, AgentSessionEvent)>> {
        response
            .bytes_stream()
            .eventsource()
            .filter_map(|item| async move {
                let event = match item.context("SSE stream connection error") {
                    Ok(event) => event,
                    Err(err) => return Some(Err(err)),
                };
                let seq = (!event.id.is_empty()).then(|| event.id.clone()).and_then(|id| id.parse().ok());
                decode_frame::<AgentSessionEvent>(&event.data)
                    .await
                    .map(|event| Ok((seq, event)))
            })
    }

    pub fn parse_typed_stream<T: DeserializeOwned + Send + 'static>(
        response: Response,
    ) -> impl Stream<Item = Result<T>> {
        response
            .bytes_stream()
            .eventsource()
            .filter_map(|item| async move {
                let event = match item.context("SSE stream connection error") {
                    Ok(event) => event,
                    Err(err) => return Some(Err(err)),
                };
                decode_frame::<T>(&event.data)
                    .await
                    .map(Ok)
            })
    }

    /// One SSE frame with its event name and cursor kept. Multi-event streams
    /// (the server-wide bus sends `bus` and `reset`) need the name to pick a
    /// payload type; [`parse_typed_stream`] flattens it away.
    pub fn parse_named_stream(
        response: Response,
    ) -> impl Stream<Item = Result<NamedEvent>> {
        response
            .bytes_stream()
            .eventsource()
            .filter_map(|item| async move {
                let event = match item.context("SSE stream connection error") {
                    Ok(event) => event,
                    Err(err) => return Some(Err(err)),
                };
                Some(Ok(NamedEvent {
                    event: Some(event.event),
                    id: (!event.id.is_empty()).then_some(event.id),
                    data: event.data,
                }))
            })
    }

}

/// Decode one frame's payload. A frame the client cannot parse is skipped
/// with a log rather than tearing the stream down: one malformed frame must
/// not cost a full reconnect cycle (matching the mobile client's behavior).
/// Transport errors still propagate and end the stream.
async fn decode_frame<T: DeserializeOwned>(data: &str) -> Option<T> {
    match serde_json::from_str::<T>(data) {
        Ok(value) => Some(value),
        Err(err) => {
            log::warn!("Skipping unparseable SSE frame: {err}");
            None
        }
    }
}
