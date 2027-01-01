use super::*;

fn user_text(turn: &Turn) -> Option<&str> {
    match turn.user.as_ref() {
        Some(AgentMessage::User { content, .. }) => Some(content.as_str()),
        _ => None,
    }
}

impl TranscriptView {
    /// Take back a prompt the server never accepted. Only the newest turn, and
    /// only while nothing has streamed into it.
    pub fn remove_unsent_message(&mut self, content: &str, cx: &mut Context<Self>) {
        let unsent = self.turns.last().is_some_and(|turn| {
            turn.id.is_empty()
                && turn.run.is_none()
                && turn.responses.is_empty()
                && user_text(turn) == Some(content)
        });
        if !unsent {
            return;
        }
        self.turns.pop();
        self.content_revisions.pop();
        self.just_sent = None;
        self.presentation_cache.borrow_mut().clear();
        self.markdown_cache.borrow_mut().clear();
        self.refresh_list();
        cx.notify();
    }

    pub fn set_pagination(&mut self, has_more: bool, next_cursor: Option<i64>) {
        self.has_more = has_more;
        self.next_cursor = next_cursor;
        self.loading_older = false;
    }

    pub fn prepend_turns(
        &mut self,
        older: Vec<Turn>,
        has_more: bool,
        next_cursor: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        self.just_sent = None;
        let older: Vec<Turn> = older
            .into_iter()
            .filter(|old_turn| {
                old_turn.id.is_empty()
                    || !self.turns.iter().any(|existing| existing.id == old_turn.id)
            })
            .collect();

        if older.is_empty() {
            self.has_more = has_more;
            self.next_cursor = next_cursor;
            self.loading_older = false;
            cx.notify();
            return;
        }
        let anchor = self.scroll_anchor();
        let old_len = self.turns.len();
        let mut new_turns = older;
        new_turns.append(&mut self.turns);
        self.turns = new_turns;
        self.content_revisions = vec![0; self.turns.len()];
        self.presentation_cache.borrow_mut().clear();
        self.markdown_cache.borrow_mut().clear();
        self.tool_calls_state.borrow_mut().clear();
        self.thinking_expanded.borrow_mut().clear();
        self.expanded_user_messages.borrow_mut().clear();
        self.has_more = has_more;
        self.next_cursor = next_cursor;
        self.loading_older = false;

        let prepended = self.turns.len() - old_len;
        if let Some(anchor) = anchor {
            if anchor.at_tail {
                self.list_state.set_follow_mode(FollowMode::Tail);
                self.refresh_list();
                self.list_state.scroll_to_end();
            } else {
                let new_row = anchor.row_index + prepended;
                self.list_state.set_follow_mode(FollowMode::Normal);
                self.refresh_list();
                self.list_state.scroll_to(ListOffset {
                    item_ix: new_row,
                    offset_in_item: px(anchor.offset_in_row),
                });
            }
        } else {
            self.refresh_list();
        }
        cx.notify();
    }

    pub fn set_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        if self.loading != loading {
            self.loading = loading;
            cx.notify();
        }
    }

    pub fn set_loading_older(&mut self, loading: bool) {
        self.loading_older = loading;
    }

    /// A page fetch failed. Waits before the next automatic try, so a server
    /// that is down is not asked again on every frame.
    pub fn older_load_failed(&mut self, cx: &mut Context<Self>) {
        self.loading_older = false;
        self.older_retry = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |this, cx| {
                this.older_retry = None;
                cx.notify();
            });
        }));
    }

    /// The handler to run when an older page is wanted: the user scrolled up
    /// near the top, or the loaded turns do not fill the view, so there is
    /// nothing to scroll.
    pub(super) fn take_older_load(&mut self) -> Option<Rc<dyn Fn(&mut Window, &mut App)>> {
        const NEAR_TOP_ROWS: usize = 2;
        self.older_check_pending = false;
        if !self.has_more
            || self.loading_older
            || self.older_retry.is_some()
            || self.turns.is_empty()
            || self.list_state.viewport_bounds().size.height <= px(0.0)
        {
            return None;
        }
        let short = self.list_state.max_offset_for_scrollbar().y <= px(1.0);
        let near_top = !self.list_state.is_following_tail()
            && self.list_state.logical_scroll_top().item_ix <= NEAR_TOP_ROWS;
        if !short && !near_top {
            return None;
        }
        let handler = self.on_load_older.clone()?;
        self.loading_older = true;
        Some(handler)
    }

    pub fn turn_count(&self) -> usize {
        self.turns.len()
    }

    /// Stamp the server-assigned id onto the trailing user message, so
    /// records keyed by it (file changes) attach to the turn already on
    /// screen. True when an id was set.
    pub fn stamp_trailing_user_message_id(&mut self, id: &str) -> bool {
        if id.is_empty() {
            return false;
        }
        let Some(AgentMessage::User { id: slot, .. }) =
            self.turns.last_mut().and_then(|turn| turn.user.as_mut())
        else {
            return false;
        };
        if slot.as_deref() == Some(id) {
            return false;
        }
        *slot = Some(id.to_string());
        true
    }

    /// Re-measure the rows whose chip rows appeared because the trailing
    /// user message just gained its server id. Call after stamping one.
    pub fn refresh_turn_change_rows(&mut self, cx: &mut Context<Self>) {
        self.turn_changes = crate::chat::turn_changes::group_turn_changes(&self.session_changes);
        for index in self.rows_with_turn_changes() {
            self.remeasure_turn(index);
        }
        cx.notify();
    }

    pub fn has_trailing_user_message(&self, content: &str, source: Option<&str>) -> bool {
        matches!(
            self.turns.last().and_then(|turn| turn.user.as_ref()),
            Some(AgentMessage::User {
                content: last_content,
                source: last_source,
                ..
            }) if last_content == content && last_source.as_deref() == source
        )
    }

    pub fn attachments_for_message(&self, message_id: &str) -> Option<Vec<ImageAttachment>> {
        self.turns
            .iter()
            .filter_map(|turn| turn.user.as_ref())
            .find_map(|message| match message {
                AgentMessage::User {
                    id: Some(id),
                    attachments,
                    ..
                } if id == message_id => Some(attachments.clone().unwrap_or_default()),
                _ => None,
            })
    }

    pub fn annotations_for_message(
        &self,
        message_id: &str,
    ) -> Option<Vec<console_core::BrowserElementAnnotation>> {
        self.turns
            .iter()
            .filter_map(|turn| turn.user.as_ref())
            .find_map(|message| match message {
                AgentMessage::User {
                    id: Some(id),
                    annotations,
                    ..
                } if id == message_id => Some(annotations.clone().unwrap_or_default()),
                _ => None,
            })
    }

    pub(super) fn bump_last_content_revision(&mut self) {
        if let Some(revision) = self.content_revisions.last_mut() {
            *revision = revision.wrapping_add(1);
        }
    }

    /// `set_turns` with markdown already parsed by [`PreparsedTurns::parse`]
    /// over the same turns.
    pub fn set_turns_preparsed(
        &mut self,
        turns: Vec<Turn>,
        preparsed: PreparsedTurns,
        cx: &mut Context<Self>,
    ) {
        self.set_turns(turns, cx);
        let mut cache = self.markdown_cache.borrow_mut();
        for (key, parsed) in preparsed.0 {
            cache.insert(key, Rc::new(RefCell::new(MarkdownView::from(parsed))));
        }
    }

    pub fn set_turns(&mut self, turns: Vec<Turn>, cx: &mut Context<Self>) {
        self.loading = false;
        self.just_sent = None;
        self.prompts = Rc::from([]);
        self.prompts_stale = true;
        self.live.clear();
        self.pending_results.clear();
        self.markdown_cache.borrow_mut().clear();
        self.presentation_cache.borrow_mut().clear();
        let anchor = self.scroll_anchor();
        self.turns = turns;
        self.content_revisions = vec![0; self.turns.len()];
        self.scroll_restore_generation = self.scroll_restore_generation.wrapping_add(1);
        self.selection.clear();
        self.tool_calls_state.borrow_mut().clear();
        self.thinking_expanded.borrow_mut().clear();
        self.expanded_user_messages.borrow_mut().clear();
        self.is_streaming = false;
        self.streaming_started_at = None;
        let was_at_tail = anchor.as_ref().map(|anchor| anchor.at_tail).unwrap_or(true);
        // The new turns can be a different window than the old ones: a
        // refresh installs only the latest page, dropping older pages the
        // user had scrolled into. A row index would then point at an
        // unrelated message, so resolve the anchor by message id, and fall
        // back to the tail when that message is no longer loaded.
        let restored_row = anchor.as_ref().filter(|_| !was_at_tail).and_then(|anchor| {
            resolve_anchor_row(&self.turns, anchor.message_id.as_deref(), anchor.row_index)
                .map(|row| (row, anchor.offset_in_row))
        });
        if was_at_tail {
            self.list_state.set_follow_mode(FollowMode::Tail);
            self.list_state.reset(self.row_count());
            self.list_state.scroll_to_end();
        } else if let Some((row_index, offset_in_row)) = restored_row {
            self.list_state.set_follow_mode(FollowMode::Normal);
            let row_index = row_index.min(self.row_count().saturating_sub(1));
            self.list_state.reset(self.row_count());
            self.list_state.scroll_to(ListOffset {
                item_ix: row_index,
                offset_in_item: px(offset_in_row),
            });
        } else {
            self.list_state.set_follow_mode(FollowMode::Tail);
            self.list_state.reset(self.row_count());
            self.list_state.scroll_to_end();
        }
        cx.notify();
    }

    /// Swap the server's final copy of the newest turn in for the one that was
    /// streamed here. False when the two do not line up, and the caller has to
    /// reload the page.
    pub fn adopt_settled_turn(&mut self, turns: Vec<Turn>, cx: &mut Context<Self>) -> bool {
        let Some(mut settled) = turns.into_iter().last() else {
            return false;
        };
        let Some(index) = self.turns.len().checked_sub(1) else {
            return false;
        };
        // Two turns without a server id: more than one ran since the last load.
        if settled.id.is_empty() || (index > 0 && self.turns[index - 1].id.is_empty()) {
            return false;
        }
        let local = &self.turns[index];
        let same = if local.id.is_empty() {
            user_text(local).is_some() && user_text(local) == user_text(&settled)
        } else {
            local.id == settled.id
        };
        if !same {
            return false;
        }
        // The local message still holds the picture bytes; the server's copy
        // names them by reference and would download them again.
        if let Some(AgentMessage::User {
            attachments: local_attachments,
            annotations: local_annotations,
            ..
        }) = self.turns[index].user.take()
            && let Some(AgentMessage::User {
                attachments,
                annotations,
                ..
            }) = settled.user.as_mut()
        {
            if attachments.as_ref().map(Vec::len) == local_attachments.as_ref().map(Vec::len) {
                *attachments = local_attachments;
            }
            if annotations.as_ref().map(Vec::len) == local_annotations.as_ref().map(Vec::len) {
                *annotations = local_annotations;
            }
        }
        self.turns[index] = settled;
        self.live.clear();
        self.pending_results.clear();
        self.markdown_cache
            .borrow_mut()
            .retain(|(turn, _), _| *turn != index);
        self.prompts_stale = true;
        self.bump_last_content_revision();
        self.remeasure_turn(index);
        self.refresh_list();
        self.refetch_expanded_bodies(index, cx);
        cx.notify();
        true
    }

    /// Install a fresh page behind a prompt that was sent after the page was
    /// requested, keeping that prompt and what has streamed into it.
    pub fn replace_history_before_live_turn(
        &mut self,
        mut turns: Vec<Turn>,
        cx: &mut Context<Self>,
    ) {
        self.loading = false;
        let Some(first_local) = self.turns.iter().position(|turn| turn.id.is_empty()) else {
            return;
        };
        let local = self.turns.split_off(first_local);
        if let (Some(last), Some(sent)) = (turns.last(), local.first())
            && user_text(last).is_some()
            && user_text(last) == user_text(sent)
        {
            turns.pop();
        }
        turns.extend(local);
        self.turns = turns;
        self.just_sent = None;
        self.prompts_stale = true;
        self.content_revisions = vec![0; self.turns.len()];
        self.presentation_cache.borrow_mut().clear();
        self.markdown_cache.borrow_mut().clear();
        self.refresh_list();
        cx.notify();
    }

    pub fn push_message(&mut self, msg: AgentMessage, cx: &mut Context<Self>) {
        let created_at = match &msg {
            AgentMessage::User { created_at, .. } => *created_at,
            _ => None,
        };
        let is_user = matches!(msg, AgentMessage::User { .. });
        if is_user {
            self.prompts_stale = true;
        }
        self.close_working_runs(self.streaming_started_at);
        if self.is_streaming {
            self.streaming_started_at =
                Some(created_at.unwrap_or_else(|| chrono::Utc::now().timestamp()));
        }
        self.live.clear();
        self.pending_results.clear();
        self.turns.push(Turn {
            id: String::new(),
            created_at,
            user: is_user.then_some(msg),
            wake_label: None,
            run: None,
            responses: Vec::new(),
        });
        self.content_revisions.push(0);
        if is_user {
            self.just_sent = Some((self.turns.len() - 1, Instant::now()));
        }
        self.list_state.set_follow_mode(FollowMode::Tail);
        self.refresh_list();
        cx.notify();
    }
}
