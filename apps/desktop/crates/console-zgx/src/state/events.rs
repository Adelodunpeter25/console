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

impl super::AppState {
    pub async fn watch_events(&self, index: usize) {
        let Some(server) = self.servers.get(index).cloned() else {
            return;
        };
        let mut cursor: Option<i64> = None;
        let mut backoff_ms: u64 = 1_000;
        loop {
            let state = self.clone();
            let mut next_cursor = cursor;
            let mut needs_refresh = false;
            let mut reload_session: Option<String> = None;
            let res = watch(&server, cursor, |frame| {
                let summary = summarize(&frame);
                state.event_log.update(|log| {
                    log.push(summary);
                    if log.len() > 64 {
                        log.remove(0);
                    }
                });
                match frame {
                    BusFrame::Event(event) => {
                        next_cursor = console_shared::cursors::advance(next_cursor, Some(event.seq));
                        match event.entity.as_str() {
                            "session" | "project" => {
                                needs_refresh = true;
                            }
                            "message" => {
                                if let Some(sid) = event
                                    .data
                                    .as_deref()
                                    .and_then(console_shared::realtime::message_session_id)
                                {
                                    if state
                                        .selected_session
                                        .with_untracked(|s| s.as_deref() == Some(sid.as_str()))
                                    {
                                        reload_session = Some(sid);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    BusFrame::Reset(reset) => {
                        next_cursor = Some(console_shared::cursors::reset(reset.seq));
                        needs_refresh = true;
                    }
                }
                if let Some(sid) = reload_session.take() {
                    let app = state.clone();
                    state.tasks.spawn(async move {
                        app.load_chat(&sid).await;
                    });
                }
                if needs_refresh {
                    needs_refresh = false;
                    let app = state.clone();
                    state.tasks.spawn(async move {
                        app.refresh().await;
                    });
                }
            })
            .await;
            cursor = next_cursor;
            if let Err(error) = res {
                super::errors::push(self.error_log.clone(), error);
            }
            tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            backoff_ms = console_shared::realtime::next_retry_delay_ms(backoff_ms);
        }
    }
}
