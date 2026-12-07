use console_core::BusFrame;
use futures_util::StreamExt;

use super::sessions::client;
use crate::server_config::ServerConfig;

pub fn summarize(frame: &BusFrame) -> String {
    format!("{frame:?}")
}

/// Keep one SSE event stream per server. The callback owns the signals it
/// updates, so no GPUI context reaches this state layer.
pub async fn watch<F>(
    server: &ServerConfig,
    since: Option<i64>,
    mut on_frame: F,
) -> Result<(), String>
where
    F: FnMut(BusFrame),
{
    let mut stream = client(server)
        .events
        .stream(since)
        .await
        .map_err(|error| format!("{}: {error}", server.name))?;

    while let Some(frame) = stream.next().await {
        match frame {
            Ok(frame) => on_frame(frame),
            Err(error) => return Err(format!("{}: {error}", server.name)),
        }
    }
    Ok(())
}

pub fn is_reset(frame: &BusFrame) -> bool {
    matches!(frame, BusFrame::Reset(_))
}
