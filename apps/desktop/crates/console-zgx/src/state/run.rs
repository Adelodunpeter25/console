//! Prompt execution, run abort, and live run-stream attachment, mirroring
//! GPUI `state/run.rs`.

use console_core::{AgentMessage, AgentSessionEvent, ConsoleClient, RunPromptDto, Turn, services::RunStreamItem};
use futures_util::StreamExt;

use super::{AppState, chat, panes::now_ms, sessions};

impl AppState {
    pub async fn send_prompt(&self, session_id: &str, prompt: String) {
        let trimmed = prompt.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        let Some(server) = self.server_for_session(session_id) else {
            return;
        };
        let client = sessions::client(&server);
        self.composer_text.set(String::new());
        self.chat.update(|chat_state| {
            if chat_state.session_id.as_deref() == Some(session_id) {
                let ts = now_ms() / 1000;
                chat_state.turns.push(Turn {
                    id: format!("optimistic-{ts}"),
                    created_at: Some(ts),
                    user: Some(AgentMessage::User {
                        id: None,
                        content: trimmed.clone(),
                        annotations: None,
                        context_files: None,
                        created_at: Some(ts),
                        approval_mode: None,
                        attachments: None,
                        source: None,
                    }),
                    wake_label: None,
                    run: None,
                    responses: Vec::new(),
                });
                if let Some(header) = chat_state.header.as_mut() {
                    header.status = "working".to_owned();
                }
            }
        });
        let dto = RunPromptDto {
            prompt: trimmed,
            context_files: None,
            model_id: None,
            provider: None,
            approval_mode: None,
            thinking_level: None,
            attachments: None,
            annotations: None,
        };
        match client.runs.stream_prompt(session_id, dto).await {
            Ok(stream) => {
                self.consume_run_stream(&client, session_id, stream).await;
            }
            Err(error) => {
                self.chat
                    .update(|chat_state| chat::set_error(chat_state, error.to_string()));
            }
        }
        self.load_chat(session_id).await;
        self.refresh().await;
    }

    pub async fn abort_run(&self, session_id: &str) {
        let Some(server) = self.server_for_session(session_id) else {
            return;
        };
        let client = sessions::client(&server);
        let _ = client.runs.abort(session_id).await;
        self.load_chat(session_id).await;
        self.refresh().await;
    }

    pub async fn attach_run_stream(&self, session_id: &str) {
        let Some(server) = self.server_for_session(session_id) else {
            return;
        };
        let client = sessions::client(&server);
        let Ok(stream) = client.runs.attach_run_stream(session_id, None).await else {
            return;
        };
        self.consume_run_stream(&client, session_id, stream).await;
        if let Ok(snapshot) = chat::load(&client, session_id).await {
            self.chat
                .update(|chat_state| chat::apply_snapshot(chat_state, session_id, snapshot));
        }
    }

    async fn consume_run_stream<E>(
        &self,
        client: &ConsoleClient,
        session_id: &str,
        mut stream: impl futures_util::Stream<Item = Result<RunStreamItem, E>> + Unpin,
    ) {
        while let Some(item) = stream.next().await {
            if self
                .selected_session
                .with_untracked(|s| s.as_deref() != Some(session_id))
            {
                break;
            }
            match item {
                Ok(item) => {
                    let should_reload = matches!(
                        item.event,
                        AgentSessionEvent::ModelStreamStart { .. }
                            | AgentSessionEvent::ModelStreamEnd { .. }
                            | AgentSessionEvent::ToolExecutionStart { .. }
                            | AgentSessionEvent::ToolExecutionResult { .. }
                            | AgentSessionEvent::ToolExecutionEnd { .. }
                            | AgentSessionEvent::TurnEnd { .. }
                            | AgentSessionEvent::SessionEnd
                            | AgentSessionEvent::Error { .. }
                    );
                    if should_reload {
                        if let Ok(snapshot) = chat::load(client, session_id).await {
                            self.chat.update(|chat_state| {
                                chat::apply_snapshot(chat_state, session_id, snapshot)
                            });
                        }
                    }
                }
                Err(_) => break,
            }
        }
    }
}
