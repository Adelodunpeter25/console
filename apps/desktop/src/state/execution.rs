use console_core::ImageAttachment;
use console_core::types::agent::AskQuestionRequest;
use gpui::{Context, Focusable, Window};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::state::app::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// A session is running iff it is present in `running_sessions`. Keyed by
    /// session id so the indicator stays with the owning chat across pane
    /// switches.
    pub(crate) fn is_session_running(&self, session_id: &str) -> bool {
        self.running_sessions.contains_key(session_id)
    }

    /// Mark a session as running (`Some(started_at)`) or idle (`None`). The
    /// started_at drives the sidebar's "Working for Ns" label.
    pub(crate) fn set_session_running(&mut self, session_id: &str, started_at: Option<i64>) {
        match started_at {
            Some(t) => {
                self.running_sessions.insert(session_id.to_string(), t);
                self.update_sessions(|sessions| {
                    if let Some(session) = sessions.iter_mut().find(|s| s.id == session_id) {
                        session.status = "working".to_string();
                    }
                });
            }
            None => {
                self.running_sessions.remove(session_id);
                self.session_run_panes.remove(session_id);
                self.update_sessions(|sessions| {
                    if let Some(session) = sessions.iter_mut().find(|s| s.id == session_id)
                        && session.status == "working"
                    {
                        session.status = "idle".to_string();
                    }
                });
            }
        }
    }

    /// The pane a session's run stream is attached to, when one is.
    pub(crate) fn run_attached_pane(&self, session_id: &str) -> Option<&str> {
        self.session_run_panes.get(session_id).map(String::as_str)
    }

    /// Snapshot of all currently running sessions and their start times, for
    /// the sidebar to highlight every running chat (one per pane).
    pub(crate) fn running_sessions_snapshot(&self) -> HashMap<String, i64> {
        self.running_sessions.clone()
    }

    /// Advance and return the monotonic run token for a session.
    pub(crate) fn next_run_token_for_session(&mut self, session_id: &str) -> u64 {
        let token = self
            .session_run_tokens
            .entry(session_id.to_string())
            .or_insert(0);
        *token = token.wrapping_add(1);
        *token
    }

    /// Read the current run token for a session without advancing it.
    pub(crate) fn current_run_token_for_session(&self, session_id: &str) -> u64 {
        self.session_run_tokens
            .get(session_id)
            .copied()
            .unwrap_or(0)
    }

    /// Whether the session currently displayed in a pane is running. Used by
    /// the composer to show Stop vs Send for the chat the pane is actually
    /// showing, not whichever chat happened to start its run from this pane.
    pub(crate) fn is_active_session_running_for_pane(&self, pane_id: &str) -> bool {
        self.active_session_for_pane(pane_id)
            .is_some_and(|sid| self.is_session_running(&sid))
    }

    pub(crate) fn stream_render_pending_for_pane(&self, pane_id: &str) -> bool {
        self.stream_render_pending
            .get(pane_id)
            .copied()
            .unwrap_or(false)
    }

    pub(crate) fn set_stream_render_pending_for_pane(&mut self, pane_id: &str, pending: bool) {
        if pending {
            self.stream_render_pending.insert(pane_id.to_string(), true);
        } else {
            self.stream_render_pending.remove(pane_id);
        }
    }

    pub(crate) fn pending_question_for_pane(&self, pane_id: &str) -> Option<AskQuestionRequest> {
        self.active_session_for_pane(pane_id)
            .and_then(|sid| self.pending_questions.get(&sid).cloned())
    }

    pub(crate) fn set_pending_question_for_session(
        &mut self,
        session_id: &str,
        q: Option<AskQuestionRequest>,
    ) {
        if let Some(q) = q {
            self.pending_questions.insert(session_id.to_string(), q);
        } else {
            self.pending_questions.remove(session_id);
        }
    }

    pub(crate) fn question_selected_for_pane(&self, pane_id: &str) -> HashSet<String> {
        self.active_session_for_pane(pane_id)
            .and_then(|sid| self.question_selected.get(&sid).cloned())
            .unwrap_or_default()
    }

    pub(crate) fn set_question_selected_for_session(
        &mut self,
        session_id: &str,
        selected: HashSet<String>,
    ) {
        if selected.is_empty() {
            self.question_selected.remove(session_id);
        } else {
            self.question_selected
                .insert(session_id.to_string(), selected);
        }
    }

    pub(crate) fn question_selected_for_session(&self, session_id: &str) -> HashSet<String> {
        self.question_selected
            .get(session_id)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn clear_question_selected_for_session(&mut self, session_id: &str) {
        self.question_selected.remove(session_id);
    }

    pub(crate) fn attachments_for_pane(&self, pane_id: &str) -> Rc<[ImageAttachment]> {
        self.attachments
            .get(pane_id)
            .cloned()
            .unwrap_or_else(|| Rc::from([]))
    }

    pub(crate) fn set_attachments_for_pane(&mut self, pane_id: &str, items: Vec<ImageAttachment>) {
        if items.is_empty() {
            self.attachments.remove(pane_id);
        } else {
            self.attachments
                .insert(pane_id.to_string(), Rc::from(items));
        }
    }

    /// Re-stage the images a recalled prompt carried, so stepping back through
    /// composer history with Up/Down brings each message's screenshots back as
    /// chips alongside its text and @-mentions.
    ///
    /// The composer only knows the message id — image bytes live here and in
    /// the transcript — so the chips are read back out of the loaded messages.
    /// The chips staged before navigation began are parked in
    /// `history_draft_attachments` and restored when the user steps forward
    /// onto the uncommitted draft again. Ids with no loaded message (the sent
    /// prompt the server has not echoed back yet) stage nothing rather than
    /// clearing what is already there.
    pub(crate) fn restore_recalled_attachments(
        &mut self,
        pane_id: &str,
        message_id: Option<&str>,
        is_draft: bool,
        cx: &mut Context<Self>,
    ) {
        if is_draft {
            let parked = self
                .history_draft_attachments
                .remove(pane_id)
                .unwrap_or_else(|| Rc::from([]));
            self.set_attachments_for_pane(pane_id, parked.to_vec());
            self.restore_recalled_annotations(pane_id, message_id, true, cx);
            cx.notify();
            return;
        }

        let Some(message_id) = message_id else {
            return;
        };
        if !self.history_draft_attachments.contains_key(pane_id) {
            let staged = self.attachments_for_pane(pane_id);
            self.history_draft_attachments
                .insert(pane_id.to_string(), staged);
        }

        let Some(attachments) = self
            .transcript_for_pane(pane_id)
            .read(cx)
            .attachments_for_message(message_id)
        else {
            return;
        };
        self.set_attachments_for_pane(pane_id, attachments);
        self.restore_recalled_annotations(pane_id, Some(message_id), false, cx);
        cx.notify();
    }

    /// Append staged images to a pane's chips without cloning the existing
    /// payload vec when it is shared with an in-flight render.
    pub(crate) fn append_attachments_for_pane(
        &mut self,
        pane_id: &str,
        mut items: Vec<ImageAttachment>,
    ) {
        if items.is_empty() {
            return;
        }
        match self.attachments.get_mut(pane_id) {
            Some(existing) => super::types::rc_slice_edit(existing, |v| v.append(&mut items)),
            None => {
                self.attachments
                    .insert(pane_id.to_string(), Rc::from(items));
            }
        }
    }

    pub(crate) fn agent_notice_for_pane(&self, pane_id: &str) -> Option<String> {
        self.active_session_for_pane(pane_id)
            .and_then(|sid| self.agent_notices.get(&sid).cloned())
    }

    pub(crate) fn set_agent_notice_for_session(
        &mut self,
        session_id: &str,
        notice: Option<String>,
    ) {
        if let Some(n) = notice {
            self.agent_notices.insert(session_id.to_string(), n);
        } else {
            self.agent_notices.remove(session_id);
        }
    }

    /// Sessions waiting for a question response, for the sidebar to highlight
    /// each waiting chat independently.
    pub(crate) fn waiting_sessions_snapshot(&self) -> HashSet<String> {
        self.pending_questions.keys().cloned().collect()
    }

    pub(crate) fn queued_prompts_for_session(
        &self,
        session_id: &str,
    ) -> Vec<console_core::QueuedPrompt> {
        self.queued_prompts
            .get(session_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Make the local cards match the server's queue. Cards this device just
    /// queued and the server has not confirmed yet (local ids, no matching
    /// prompt in `remote`) stay at the end so they do not blink out.
    pub(crate) fn set_queue_from_server(
        &mut self,
        session_id: &str,
        remote: Vec<console_core::QueuedPrompt>,
    ) {
        let unconfirmed: Vec<_> = self
            .queued_prompts_for_session(session_id)
            .into_iter()
            .filter(|local| {
                local.id.starts_with("queued-") && !remote.iter().any(|r| r.prompt == local.prompt)
            })
            .collect();
        let mut list = remote;
        list.extend(unconfirmed);
        if list.is_empty() {
            self.queued_prompts.remove(session_id);
        } else {
            self.queued_prompts.insert(session_id.to_string(), list);
        }
    }

    pub(crate) fn add_queued_prompt_for_session(
        &mut self,
        session_id: &str,
        queued: console_core::QueuedPrompt,
    ) {
        let list = self
            .queued_prompts
            .entry(session_id.to_string())
            .or_default();
        if let Some(existing) = list.iter_mut().find(|p| p.id == queued.id) {
            *existing = queued;
        } else if let Some(existing) = list
            .iter_mut()
            .find(|p| p.prompt == queued.prompt && p.id.starts_with("queued-"))
        {
            *existing = queued;
        } else {
            list.push(queued);
        }
    }

    pub(crate) fn remove_queued_prompt_for_session(
        &mut self,
        session_id: &str,
        prompt_id: &str,
    ) -> Option<console_core::QueuedPrompt> {
        if let Some(list) = self.queued_prompts.get_mut(session_id) {
            let idx = list.iter().position(|p| p.id == prompt_id);
            let removed = idx.map(|i| list.remove(i));
            if list.is_empty() {
                self.queued_prompts.remove(session_id);
            }
            removed
        } else {
            None
        }
    }

    pub(crate) fn queued_prompts_for_pane(&self, pane_id: &str) -> Vec<console_core::QueuedPrompt> {
        self.active_session_for_pane(pane_id)
            .and_then(|sid| self.queued_prompts.get(&sid).cloned())
            .unwrap_or_default()
    }

    pub(crate) fn queued_prompt_for_pane(
        &self,
        pane_id: &str,
    ) -> Option<console_core::QueuedPrompt> {
        self.active_session_for_pane(pane_id).and_then(|sid| {
            self.queued_prompts
                .get(&sid)
                .and_then(|v| v.first().cloned())
        })
    }

    pub(crate) fn has_queued_prompt_for_pane(&self, pane_id: &str) -> bool {
        self.active_session_for_pane(pane_id)
            .is_some_and(|sid| self.queued_prompts.get(&sid).is_some_and(|v| !v.is_empty()))
    }
}

impl ConsoleDesktopApp {
    /// Show chips for a chat, unless it is already working again.
    pub(crate) fn set_suggestions(
        &mut self,
        session_id: &str,
        items: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if session_id.is_empty() || items.is_empty() || self.is_session_running(session_id) {
            return;
        }
        self.suggestions.insert(session_id.to_string(), items);
        cx.notify();
    }

    /// Fetch the chat's stored suggestions, for a chat just opened or a
    /// notification stream that reconnected and may have missed the push.
    pub(crate) fn load_suggestions(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client_for_session(&session_id);
        cx.spawn(async move |entity, cx| {
            if let Ok(items) = client.sessions.get_suggestions(&session_id).await {
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.set_suggestions(&session_id, items, cx);
                        });
                    }
                });
            }
        })
        .detach();
    }

    /// Re-fetch suggestions for every chat a pane is showing, except those
    /// whose bootstrap brought them since the streams were last down.
    pub(crate) fn reload_open_suggestions(&mut self, cx: &mut Context<Self>) {
        let open: Vec<String> = self
            .workspace_root
            .leaves()
            .into_iter()
            .filter_map(|leaf| self.active_session_for_pane(&leaf.id))
            .filter(|id| !self.suggestions_from_bootstrap.contains(id))
            .collect();
        for session_id in open {
            self.load_suggestions(session_id, cx);
        }
    }

    pub(crate) fn clear_suggestions(&mut self, session_id: &str, cx: &mut Context<Self>) {
        if self.suggestions.remove(session_id).is_some() {
            cx.notify();
        }
    }

    pub(crate) fn pills_scroll_for_pane(&mut self, pane_id: &str) -> gpui::ScrollHandle {
        self.pills_scrolls
            .entry(pane_id.to_string())
            .or_default()
            .clone()
    }

    pub(crate) fn suggestions_for_pane(&self, pane_id: &str) -> Vec<String> {
        self.active_session_for_pane(pane_id)
            .and_then(|sid| self.suggestions.get(&sid).cloned())
            .unwrap_or_default()
    }

    /// Put a suggestion in the composer for editing, replacing any draft.
    pub(crate) fn edit_suggestion_for_pane(
        &mut self,
        pane_id: &str,
        prompt: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composer = self.composer_for_pane(pane_id);
        composer.update(cx, |input, cx| {
            input.set_content(prompt, cx);
        });
        cx.notify();
        // Menu item callbacks refresh the window after returning; focusing in
        // that same frame gets lost. Defer with the window handle so the focus
        // request runs after the refresh and can still reach the composer.
        window.defer(cx, move |window, cx| {
            composer.update(cx, |input, cx| {
                window.focus(&input.focus_handle(cx), cx);
            });
        });
    }

    /// A chip click sends the suggestion as a normal prompt in that pane.
    pub(crate) fn send_suggestion_for_pane(
        &mut self,
        pane_id: &str,
        prompt: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(sid) = self.active_session_for_pane(pane_id) {
            self.clear_suggestions(&sid, cx);
        }
        if self.is_active_session_running_for_pane(pane_id) {
            self.queue_suggestion_for_pane(pane_id.to_string(), prompt, cx);
            return;
        }
        self.active_pane_id = Some(pane_id.to_string());
        self.selected_session_id = self.active_session_for_pane(pane_id);
        self.submit_suggestion(prompt, cx);
    }
}
