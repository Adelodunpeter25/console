use anyhow::{Context, Result};
use eventsource_stream::Eventsource;
use futures_util::{Stream, StreamExt};
use reqwest::Response;
use serde::de::DeserializeOwned;

use super::step_text::StepText;
use crate::types::events::AgentSessionEvent;

/// Asks the server how often to ping a live stream; its reply says what it
/// will do. An older server does not reply and pings every 15 s.
pub const PING_HEADER: &str = "x-ping-seconds";
pub const WANTED_PING_SECS: u64 = 5;
const DEFAULT_PING_SECS: u64 = 15;

/// Three missed pings mean the connection is dead even though the socket
/// still looks open.
fn idle_timeout(response: &Response) -> std::time::Duration {
    let ping = response
        .headers()
        .get(PING_HEADER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok())
        .filter(|secs| *secs > 0)
        .unwrap_or(DEFAULT_PING_SECS);
    std::time::Duration::from_secs(ping * 3)
}

pub struct SseStreamReader;

/// Hold bytes back until their line is complete. The event parser rereads an
/// unfinished line from its start on every chunk, so a line of a few megabytes
/// (the git status of a huge change) would otherwise take minutes.
fn whole_lines<B: AsRef<[u8]>, E>(
    stream: impl Stream<Item = std::result::Result<B, E>>,
) -> impl Stream<Item = std::result::Result<Vec<u8>, E>> {
    let mut held = Vec::new();
    stream.filter_map(move |item| {
        std::future::ready(match item {
            Ok(bytes) => {
                let bytes = bytes.as_ref();
                match bytes.iter().rposition(|byte| *byte == b'\n') {
                    Some(end) => {
                        let mut lines = std::mem::take(&mut held);
                        lines.extend_from_slice(&bytes[..=end]);
                        held.extend_from_slice(&bytes[end + 1..]);
                        Some(Ok(lines))
                    }
                    None => {
                        held.extend_from_slice(bytes);
                        None
                    }
                }
            }
            Err(error) => Some(Err(error)),
        })
    })
}

/// The response's bytes, ended with an error once nothing at all, not even a
/// ping, has arrived for [`idle_timeout`].
pub fn live_bytes(response: Response) -> impl Stream<Item = std::io::Result<Vec<u8>>> + Send {
    let idle = idle_timeout(&response);
    let wakes = super::wake::subscribe();
    let stream = Box::pin(response.bytes_stream());
    let bytes = futures_util::stream::unfold(Some((stream, wakes)), move |state| async move {
        let (mut stream, mut wakes) = state?;
        let next = tokio::select! {
            next = tokio::time::timeout(idle, stream.next()) => next,
            Ok(()) = wakes.changed() => {
                let error = std::io::Error::other("the computer was asleep");
                return Some((Err(error), None));
            }
        };
        match next {
            Ok(Some(Ok(bytes))) => Some((Ok(bytes.to_vec()), Some((stream, wakes)))),
            Ok(Some(Err(error))) => Some((Err(std::io::Error::other(error)), None)),
            Ok(None) => None,
            Err(_) => {
                let error =
                    std::io::Error::new(std::io::ErrorKind::TimedOut, "the stream went quiet");
                Some((Err(error), None))
            }
        }
    });
    whole_lines(bytes)
}

/// One raw SSE frame: the optional event name, its resume cursor, and its data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedEvent {
    pub event: Option<String>,
    pub id: Option<String>,
    pub data: String,
}

impl SseStreamReader {
    pub fn parse_stream(response: Response) -> impl Stream<Item = Result<AgentSessionEvent>> {
        Self::parse_typed_stream::<AgentSessionEvent>(response)
    }

    /// Run stream frames with their hub sequence, so the caller can track a
    /// resume cursor across reconnects.
    pub fn parse_run_stream(
        response: Response,
    ) -> impl Stream<Item = Result<(Option<u64>, AgentSessionEvent)>> {
        run_frames(live_bytes(response).eventsource())
    }

    /// A launch answered as a stream: the new chat's header (the data of the
    /// leading `session` event), then the run's frames as [`Self::parse_run_stream`].
    pub async fn parse_launch_stream(
        response: Response,
    ) -> Result<(
        String,
        impl Stream<Item = Result<(Option<u64>, AgentSessionEvent)>>,
    )> {
        let mut events = Box::pin(live_bytes(response).eventsource());
        let first = events
            .next()
            .await
            .context("The launch stream ended before the chat was named")?
            .context("SSE stream connection error")?;
        if first.event != "session" {
            anyhow::bail!("The launch stream did not start with the chat");
        }
        Ok((first.data, run_frames(events)))
    }

    /// For streams the server does not ping (script runs), so silence here
    /// says nothing and no idle limit applies.
    pub fn parse_typed_stream<T: DeserializeOwned + Send + 'static>(
        response: Response,
    ) -> impl Stream<Item = Result<T>> {
        whole_lines(response.bytes_stream())
            .eventsource()
            .filter_map(|item| async move {
                let event = match item.context("SSE stream connection error") {
                    Ok(event) => event,
                    Err(err) => return Some(Err(err)),
                };
                decode_frame::<T>(&event.data).await.map(Ok)
            })
    }

    /// One SSE frame with its event name and cursor kept. Multi-event streams
    /// (the server-wide bus sends `bus` and `reset`) need the name to pick a
    /// payload type; [`parse_typed_stream`] flattens it away.
    pub fn parse_named_stream(response: Response) -> impl Stream<Item = Result<NamedEvent>> {
        live_bytes(response)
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

fn run_frames<E: std::error::Error + Send + Sync + 'static>(
    events: impl Stream<Item = std::result::Result<eventsource_stream::Event, E>>,
) -> impl Stream<Item = Result<(Option<u64>, AgentSessionEvent)>> {
    let mut step = StepText::default();
    events
        .filter_map(|item| async move {
            let event = match item.context("SSE stream connection error") {
                Ok(event) => event,
                Err(err) => return Some(Err(err)),
            };
            let seq = (!event.id.is_empty())
                .then(|| event.id.clone())
                .and_then(|id| id.parse().ok());
            decode_frame::<AgentSessionEvent>(&event.data)
                .await
                .map(|event| Ok((seq, event)))
        })
        .map(move |item| {
            item.map(|(seq, mut event)| {
                step.restore(&mut event);
                (seq, event)
            })
        })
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
