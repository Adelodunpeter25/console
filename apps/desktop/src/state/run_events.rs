//! Applying one streamed agent event to the transcript and the chat's state.

use std::rc::Rc;

use console_core::AgentSessionEvent;
use gpui::Context;

use super::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// Process a single incoming agent run event for a given session and pane.
    pub(super) fn process_agent_event(
        &mut self,
        run_session_id: &str,
        run_pane_id: &str,
        event: AgentSessionEvent,
        cx: &mut Context<Self>,
    ) {
        let pane_shows_run =
            self.active_session_for_pane(run_pane_id).as_deref() == Some(run_session_id);

        match event {
            AgentSessionEvent::ModelStreamPart { part } => {
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        match &part.part {
                            Some(console_core::ModelStreamPartKind::Text(text)) => {
                                t.append_assistant_text(text, cx);
                            }
                            Some(console_core::ModelStreamPartKind::Thinking(thinking)) => {
                                t.append_assistant_thinking(thinking, cx);
                            }
                            Some(console_core::ModelStreamPartKind::ToolCall(preview)) => {
                                // The wire preview carries id+name plus the
                                // server-classified fields; args arrive with
                                // the toolExecutionStart frame.
                                t.upsert_assistant_tool_call(
                                    console_core::ToolCall {
                                        id: preview.id.clone(),
                                        name: preview.name.clone(),
                                        arguments: serde_json::Value::Null,
                                        thought_signature: None,
                                        label: preview.label.clone(),
                                        kind_flags: preview.kind_flags,
                                        icon: preview.icon.clone(),
                                        summary: None,
                                        arguments_message_id: None,
                                    },
                                    cx,
                                );
                            }
                            None => {}
                        }
                    });
                }
            }
            AgentSessionEvent::ModelStreamEnd { turn, .. } => {
                if let Some(turn) = turn
                    .as_ref()
                    .map(console_core::AssistantMessage::from_proto_assistant)
                    && pane_shows_run
                {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.finalize_assistant_message(turn, cx);
                    });
                }
            }
            AgentSessionEvent::AskQuestion { request } => {
                self.set_pending_question_for_session(
                    run_session_id,
                    Some(console_core::AskQuestionRequest::from_proto(&request)),
                );
                self.clear_question_selected_for_session(run_session_id);
                self.clear_question_inputs_for_session(run_session_id, cx);
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.pause_run_for_question(cx);
                    });
                }
            }
            AgentSessionEvent::QuestionResolved { request_id } => {
                if self
                    .pending_questions
                    .get(run_session_id)
                    .is_some_and(|q| q.request_id == request_id)
                {
                    self.set_pending_question_for_session(run_session_id, None);
                    self.clear_question_selected_for_session(run_session_id);
                    self.clear_question_inputs_for_session(run_session_id, cx);
                }
            }
            AgentSessionEvent::ToolExecutionStart { calls } => {
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.upsert_assistant_tool_calls(
                            calls
                                .iter()
                                .map(console_core::ToolCall::from_proto)
                                .collect(),
                            cx,
                        );
                    });
                }
            }
            AgentSessionEvent::ToolExecutionResult {
                result,
                result_message_id,
                result_size,
            } => {
                if pane_shows_run {
                    let mut result = console_core::ToolResult::from_proto(&result);
                    let size = result_size.unwrap_or(0);
                    // Only a preview came along; expanding the row fetches the
                    // rest, like a result a history page left out.
                    if size > console_core::LIVE_RESULT_PREVIEW_BYTES
                        && let Some(message_id) = result_message_id.filter(|id| !id.is_empty())
                    {
                        result.omitted_size = u32::try_from(size).unwrap_or(u32::MAX);
                        result.result_message_id = Some(message_id);
                    }
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.append_tool_results(vec![result], cx);
                    });
                }
            }
            AgentSessionEvent::ToolExecutionEnd { results } => {
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.append_tool_results(
                            results
                                .iter()
                                .map(console_core::ToolResult::from_proto)
                                .collect(),
                            cx,
                        );
                    });
                }
                self.refresh_file_tree_after_step(cx);
            }
            AgentSessionEvent::SubagentStart { event } => {
                let console_core::SubagentStartEvent {
                    subagent_id,
                    parent_tool_call_id,
                    name,
                    role,
                    prompt,
                    model: _,
                } = event;
                // Wire optionals are absent when the server omits them; the
                // session rows below use plain strings.
                let parent_tool_call_id = parent_tool_call_id.unwrap_or_default();
                let list = self
                    .session_subagents
                    .entry(run_session_id.to_string())
                    .or_insert_with(|| Rc::from([]));
                super::types::rc_slice_edit(list, |list_mut| {
                    if let Some(existing) =
                        list_mut.iter_mut().find(|s| s.subagent_id == subagent_id)
                    {
                        existing.name = name;
                        existing.role = role;
                        existing.prompt = prompt;
                        existing.status = "running".to_string();
                    } else {
                        list_mut.push(console_core::types::SubagentInfo {
                            subagent_id,
                            parent_tool_call_id,
                            name,
                            role,
                            prompt,
                            current_turn: 1,
                            status: "running".to_string(),
                            summary: None,
                            error: None,
                            activities: Vec::new(),
                            ..Default::default()
                        });
                    }
                });
            }
            AgentSessionEvent::SubagentActivity { event } => {
                let console_core::SubagentActivityEvent {
                    subagent_id,
                    turn_index,
                    tool_call_id,
                    tool_name,
                    args,
                    status,
                    error,
                } = event;
                let tool_call_id = tool_call_id.unwrap_or_default();
                let tool_name = tool_name.unwrap_or_default();
                if let Some(list) = self.session_subagents.get_mut(run_session_id) {
                    super::types::rc_slice_update(list, |list_mut| {
                        if let Some(subagent) =
                            list_mut.iter_mut().find(|s| s.subagent_id == subagent_id)
                        {
                            subagent.current_turn = subagent.current_turn.max(turn_index);
                            if let Some(act) = subagent
                                .activities
                                .iter_mut()
                                .find(|a| a.tool_call_id == tool_call_id)
                            {
                                act.status = status;
                                if error.is_some() {
                                    act.error = error;
                                }
                            } else {
                                subagent.activities.push(
                                    console_core::types::SubagentActivityItem {
                                        turn_index,
                                        tool_call_id,
                                        tool_name,
                                        summary: None,
                                        args,
                                        status,
                                        error,
                                    },
                                );
                            }
                        }
                    });
                }
            }
            AgentSessionEvent::SubagentEnd { event } => {
                let console_core::SubagentEndEvent {
                    subagent_id,
                    status,
                    summary,
                    error,
                    total_turns,
                } = event;
                if let Some(list) = self.session_subagents.get_mut(run_session_id) {
                    // A stopped one is done too: the user stopped it.
                    if matches!(status.as_str(), "completed" | "aborted") {
                        super::types::rc_slice_edit(list, |list_mut| {
                            list_mut.retain(|s| s.subagent_id != subagent_id);
                        });
                    } else {
                        super::types::rc_slice_update(list, |list_mut| {
                            if let Some(subagent) =
                                list_mut.iter_mut().find(|s| s.subagent_id == subagent_id)
                            {
                                subagent.status = status;
                                if summary.is_some() {
                                    subagent.summary = summary;
                                }
                                if error.is_some() {
                                    subagent.error = error;
                                }
                                if total_turns > 0 {
                                    subagent.current_turn = total_turns;
                                }
                            }
                        });
                    }
                }
            }
            AgentSessionEvent::BackgroundWorkStarted { work }
            | AgentSessionEvent::BackgroundWorkProgress { work }
            | AgentSessionEvent::BackgroundWorkCompleted { work }
            | AgentSessionEvent::BackgroundWorkFailed { work }
            | AgentSessionEvent::BackgroundWorkCancelled { work } => {
                // Feeds the shell banner and the Shells inspector tab; the
                // transcript itself is untouched.
                self.upsert_background_work(run_session_id, work, cx);
            }
            AgentSessionEvent::BackgroundWorkContinue { message, work } => {
                for item in work {
                    self.upsert_background_work(run_session_id, item, cx);
                }
                // Record the wake for post-reload boundary reconstruction and
                // the resumed-attach timer seed, then split the transcript's
                // run grouping so wake-turn tool calls don't merge into the
                // previous prompt's block.
                let records = self
                    .wake_records
                    .entry(run_session_id.to_string())
                    .or_default();
                records.push(console_core::WakeRecord {
                    message: message.clone(),
                    at: chrono::Utc::now().timestamp(),
                });
                if records.len() > 16 {
                    let excess = records.len() - 16;
                    records.drain(..excess);
                }
                if pane_shows_run {
                    let at = chrono::Utc::now().timestamp();
                    self.wake_boundary_pushed_at
                        .insert(run_session_id.to_string(), at);
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.push_run_boundary(message.clone(), at, cx);
                    });
                }
            }
            AgentSessionEvent::Compaction { summary, .. } => {
                let label = if summary.trim().is_empty() {
                    "Context compacted".to_string()
                } else {
                    summary
                };
                if pane_shows_run {
                    let at = chrono::Utc::now().timestamp();
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.push_run_boundary(label, at, cx);
                    });
                }
            }
            AgentSessionEvent::TurnStart {
                prompt,
                source: event_source,
                source_provider: event_source_provider,
                user_message,
                user_message_id,
            } => {
                self.set_agent_notice_for_session(run_session_id, None);
                // Paint the bubble when the server says this turn is not a
                // local optimistic send — a source-tagged wake, or a drained
                // queued prompt / steer whose full message rode along. A
                // plain local send already painted its bubble and only the
                // trailing check remains to skip the duplicate.
                let is_server_turn = event_source.is_some() || user_message.is_some();
                if is_server_turn && pane_shows_run {
                    let already_present = self
                        .transcript_for_pane(run_pane_id)
                        .read(cx)
                        .has_trailing_user_message(&prompt, event_source.as_deref());
                    if already_present {
                        // Our optimistic bubble is already on screen; give it
                        // the server's id so this turn's file changes attach.
                        if let Some(id) = &user_message_id
                            && pane_shows_run
                        {
                            self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                                if t.stamp_trailing_user_message_id(id) {
                                    t.refresh_turn_change_rows(cx);
                                }
                            });
                        }
                    } else {
                        let now = chrono::Utc::now().timestamp();
                        let user_msg = match &user_message {
                            Some(u) => console_core::AgentMessage::user_from_proto(
                                u,
                                user_message_id.clone(),
                                Some(now),
                            ),
                            None => console_core::AgentMessage::User {
                                id: user_message_id.clone(),
                                content: prompt,
                                attachments: None,
                                context_files: None,
                                annotations: None,
                                created_at: Some(now),
                                approval_mode: None,
                                source: event_source,
                                source_provider: event_source_provider,
                                display_text: None,
                                mentions: Vec::new(),
                            },
                        };
                        self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                            t.push_message(user_msg, cx);
                            t.begin_streaming(cx);
                        });
                    }
                }
            }
            AgentSessionEvent::ContextUpdate { context } => {
                self.context_usage
                    .insert(run_session_id.to_owned(), context);
                cx.notify();
            }
            AgentSessionEvent::TurnEnd { .. } => {
                self.set_pending_question_for_session(run_session_id, None);
                self.clear_question_selected_for_session(run_session_id);
                self.refresh_file_tree_after_step(cx);
            }
            AgentSessionEvent::SessionEnd => {
                // A mid-chain sessionEnd (server auto-popped a queued prompt
                // and the next turn follows on this same stream) must not
                // tear down running state: the SSE loop breaks as soon as
                // `is_session_running` is false and would miss the queued
                // turn's events, leaving the UI stale until the tab reloads.
                let chained = !self.queued_prompts_for_session(run_session_id).is_empty();
                self.set_pending_question_for_session(run_session_id, None);
                self.clear_question_selected_for_session(run_session_id);
                self.clear_question_inputs_for_session(run_session_id, cx);
                if !chained {
                    self.set_session_running(run_session_id, None);
                    if pane_shows_run {
                        self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                            t.finish_streaming(cx);
                        });
                    }
                    // The user is watching this chat finish: that is seeing
                    // the result, so it must not light up unread. The server
                    // marked it unread when the run ended, so report the read
                    // now; the dot never needs to appear on a chat on screen.
                    if pane_shows_run && self.is_window_active {
                        self.schedule_read_after_finish(run_session_id, cx);
                    }
                }
                self.refresh_file_tree_after_step(cx);
            }
            AgentSessionEvent::SessionStart {
                started_at: server_started_at,
                elapsed_ms,
            } => {
                self.set_agent_notice_for_session(run_session_id, None);
                self.clear_suggestions(run_session_id, cx);
                // A chained queued turn re-announces sessionStart on the same
                // stream. Re-engage streaming so the auto-sent prompt visibly
                // keeps working even if queueUpdated(null) arrived out of
                // order or with an empty local queue.
                let started_at = if let Some(elapsed_ms) = elapsed_ms.filter(|ms| *ms >= 0) {
                    chrono::Utc::now().timestamp() - elapsed_ms / 1000
                } else if let Some(value) = server_started_at
                    .as_deref()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                {
                    value.timestamp()
                } else {
                    self.running_sessions
                        .get(run_session_id)
                        .copied()
                        .unwrap_or_else(|| chrono::Utc::now().timestamp())
                };
                self.set_session_running(run_session_id, Some(started_at));
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.resume_streaming(started_at, cx);
                    });
                }
            }
            AgentSessionEvent::SessionTitleUpdated { title } => {
                self.update_sessions(|sessions| {
                    if let Some(session) = sessions
                        .iter_mut()
                        .find(|session| session.id == run_session_id)
                    {
                        session.title = title.clone();
                    }
                });
                self.update_session_title_in_panes(run_session_id, &title, cx);
            }
            AgentSessionEvent::SessionApprovalModeUpdated { approval_mode } => {
                let mode = console_core::ApprovalMode::from_value(&approval_mode);
                self.set_pane_approval_mode(run_pane_id, mode);
                let pane_ids: Vec<String> = self.workspace_pane_states.keys().cloned().collect();
                for pane_id in pane_ids {
                    if self.active_session_for_pane(&pane_id).as_deref() == Some(run_session_id) {
                        self.set_pane_approval_mode(&pane_id, mode);
                    }
                }
                cx.notify();
            }
            AgentSessionEvent::QueueUpdated {
                queued_prompts,
                drained,
                ..
            } => {
                let remote = queued_prompts.unwrap_or_default();
                if !drained {
                    // Queued, edited, deleted here or elsewhere, or cleared by
                    // a stop: the server's list is the queue, and no turn began.
                    self.set_queue_from_server(run_session_id, remote);
                } else {
                    // A staged prompt just started running. The full turnStart
                    // payload paints its bubble with attachments, so here we
                    // only drop the card and restart the turn timer — the
                    // drained prompt is a new turn, not a continuation.
                    self.set_queue_from_server(run_session_id, remote);
                    let started_at = chrono::Utc::now().timestamp();
                    self.set_session_running(run_session_id, Some(started_at));
                    if pane_shows_run {
                        self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                            t.resume_streaming(started_at, cx);
                        });
                    }
                }
            }

            AgentSessionEvent::Error { error } => {
                self.set_session_running(run_session_id, None);
                if pane_shows_run {
                    self.transcript_for_pane(run_pane_id).update(cx, |t, cx| {
                        t.finish_streaming(cx);
                    });
                }
                // As on SessionEnd: a run that fails in front of the user was
                // seen failing, so it must not light up unread either.
                if pane_shows_run && self.is_window_active {
                    self.schedule_read_after_finish(run_session_id, cx);
                }
                let message = error.message.trim();
                if !message.is_empty() {
                    self.set_error_for_session(
                        &run_session_id,
                        format!("Agent run failed: {message}"),
                        cx,
                    );
                }
            }
            _ => {}
        }
    }
}
