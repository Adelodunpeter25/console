use super::*;

impl TranscriptView {
    /// Expand or collapse one turn's changed-file row and re-measure it.
    pub(crate) fn toggle_turn_changes(
        &mut self,
        row: usize,
        turn_id: String,
        cx: &mut Context<Self>,
    ) {
        {
            let mut expanded = self.expanded_turn_changes.borrow_mut();
            if !expanded.remove(&turn_id) {
                expanded.insert(turn_id);
            }
        }
        self.remeasure_turn(row);
        cx.notify();
    }

    /// Whether a user message's folded text is expanded via Show more.
    /// Keyed by server id (stable across pagination), falling back to the
    /// row key for optimistic messages that lack one.
    pub fn user_message_expanded(&self, key: &str) -> bool {
        self.expanded_user_messages.borrow().contains(key)
    }

    /// Expand or collapse one user message's folded text and re-measure it.
    pub(crate) fn toggle_user_message_expanded(
        &mut self,
        key: String,
        row: usize,
        cx: &mut Context<Self>,
    ) {
        {
            let mut expanded = self.expanded_user_messages.borrow_mut();
            if !expanded.remove(&key) {
                expanded.insert(key);
            }
        }
        self.remeasure_turn(row);
        cx.notify();
    }

    pub(crate) fn apply_thinking_toggle(
        &mut self,
        thinking_id: String,
        expanded: bool,
        cx: &mut Context<Self>,
    ) {
        let mut expanded_state = self.thinking_expanded.borrow_mut();
        if expanded {
            expanded_state.insert(thinking_id);
        } else {
            expanded_state.remove(&thinking_id);
        }
        drop(expanded_state);
        cx.notify();
    }

    /// Pull the body of a result the server left out of the history page, then
    /// swap it into the message list.
    fn fetch_omitted_result(&mut self, call_id: String, cx: &mut Context<Self>) {
        let Some(load) = self.load_tool_result.clone() else {
            return;
        };
        let Some(message_id) = self.turns.iter().find_map(|turn| {
            turn.run
                .as_ref()?
                .events
                .iter()
                .find_map(|event| match event {
                    ActivityEvent::ToolCall(entry) if entry.call.id == call_id => entry
                        .result
                        .as_ref()
                        .filter(|r| r.omitted_size > 0)
                        .and_then(|r| r.result_message_id.clone()),
                    _ => None,
                })
        }) else {
            return;
        };
        if !self.fetching_results.insert(call_id.clone()) {
            return;
        }
        let task = load(message_id, call_id.clone(), cx);
        cx.spawn(async move |this, cx| {
            let full = task.await;
            let _ = this.update(cx, |this, cx| {
                this.fetching_results.remove(&call_id);
                let Some(full) = full else { return };
                let mut updated_turn = None;
                for (turn_index, turn) in this.turns.iter_mut().enumerate() {
                    if let Some(run) = turn.run.as_mut()
                        && let Some(ActivityEvent::ToolCall(entry)) = run.events.iter_mut().find(|event| {
                            matches!(event, ActivityEvent::ToolCall(e) if e.call.id == call_id)
                        })
                    {
                        entry.result = Some(full);
                        updated_turn = Some(turn_index);
                        break;
                    }
                }
                if let Some(turn_index) = updated_turn {
                    this.remeasure_turn(turn_index);
                }
                this.refresh_list();
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn apply_tool_calls_action(
        &mut self,
        action: ToolCallsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut state = self.tool_calls_state.borrow_mut();
        match action {
            ToolCallsAction::ToggleRun { run_id, expanded } => {
                if expanded {
                    state.expanded_runs.insert(run_id.clone());
                    state.collapsed_runs.remove(&run_id);
                } else {
                    state.expanded_runs.remove(&run_id);
                    state.collapsed_runs.insert(run_id);
                }
            }
            ToolCallsAction::ShowAllRun { run_id } => {
                state.show_all_runs.insert(run_id);
            }
            ToolCallsAction::ToggleCall { call_id, expanded } => {
                if expanded {
                    state.expanded_calls.insert(call_id.clone());
                    drop(state);
                    self.fetch_omitted_result(call_id.clone(), cx);
                    self.fetch_tool_call_diff(call_id, cx);
                    cx.notify();
                    return;
                } else {
                    state.expanded_calls.remove(&call_id);
                }
            }
            ToolCallsAction::ToggleThinking { id, expanded } => {
                if expanded {
                    state.thinking_expanded.insert(id);
                } else {
                    state.thinking_expanded.remove(&id);
                }
            }
            ToolCallsAction::ViewSubagentInPanel { call_id } => {
                let handler = self.on_view_subagent.clone();
                drop(state);
                if let Some(handler) = handler {
                    handler(call_id, window, cx);
                }
                return;
            }
        }
        drop(state);
        cx.notify();
    }
}
