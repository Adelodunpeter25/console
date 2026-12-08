//! Chat/session state and its server-backed loads.
//!
//! Mirrors the state half of the GPUI session, pagination, scroll and
//! transcript modules: a single plain snapshot can be dropped into a signal,
//! while the async functions return plain values rather than touching a UI.

use std::collections::{HashMap, HashSet};

use console_core::{
    AskQuestionRequest, ConsoleClient, SessionDetailResponse, SessionFileChange, SessionHeader,
    SessionPrompt, ToolResult, Turn, UpdateSessionDto,
};

pub const OLDER_PAGE_SIZE: usize = 40;
pub const MAX_SCROLL_POSITIONS: usize = 200;

#[derive(Clone, Debug)]
pub struct ChatState {
    pub session_id: Option<String>,
    pub header: Option<SessionHeader>,
    pub turns: Vec<Turn>,
    pub changes: Vec<SessionFileChange>,
    pub pagination: Option<Pagination>,
    pub prompts: Vec<SessionPrompt>,
    pub pending_question: Option<AskQuestionRequest>,
    pub scroll: HashMap<String, ScrollAnchor>,
    pub loading: bool,
    pub loading_older: bool,
    pub error: String,
}

impl PartialEq for ChatState {
    fn eq(&self, other: &Self) -> bool {
        self.session_id == other.session_id
            && self.header == other.header
            && self.turns.len() == other.turns.len()
            && self.changes.len() == other.changes.len()
            && self.pagination == other.pagination
            && self.loading == other.loading
            && self.loading_older == other.loading_older
            && self.error == other.error
    }
}

impl Default for ChatState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pagination {
    pub has_more: bool,
    pub next_cursor: Option<i64>,
}

impl Pagination {
    pub fn from_detail(detail: &SessionDetailResponse) -> Self {
        Self {
            has_more: detail.has_more,
            next_cursor: detail.next_cursor,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollAnchor {
    pub message_id: Option<String>,
    pub row_index: usize,
    pub offset_in_row: f32,
    pub at_tail: bool,
}

#[derive(Clone, Debug)]
pub struct BootstrapDraft {
    pub text: String,
    pub updated_at: i64,
}

#[derive(Clone, Debug)]
pub struct ChatSnapshot {
    pub header: SessionHeader,
    pub turns: Vec<Turn>,
    pub changes: Vec<SessionFileChange>,
    pub pagination: Pagination,
    pub suggestions: Vec<String>,
    pub pending_question: Option<AskQuestionRequest>,
    pub draft: Option<BootstrapDraft>,
}

impl ChatState {
    pub fn new() -> Self {
        Self {
            session_id: None,
            header: None,
            turns: Vec::new(),
            changes: Vec::new(),
            pagination: None,
            prompts: Vec::new(),
            pending_question: None,
            scroll: HashMap::new(),
            loading: false,
            loading_older: false,
            error: String::new(),
        }
    }

    pub fn is_working(&self) -> bool {
        self.header
            .as_ref()
            .is_some_and(|header| header.status == "working")
    }
}

/// Reset the pane before opening another chat. The old chat's scroll anchor
/// is kept: its read is restored by session id, not by row index.
pub fn open(state: &mut ChatState, session_id: &str) {
    state.session_id = Some(session_id.to_owned());
    state.turns.clear();
    state.changes.clear();
    state.prompts.clear();
    state.pagination = None;
    state.pending_question = None;
    state.header = None;
    state.error.clear();
    state.loading = true;
    state.loading_older = false;
}

pub fn apply_snapshot(state: &mut ChatState, session_id: &str, snapshot: ChatSnapshot) {
    state.session_id = Some(session_id.to_owned());
    state.header = Some(snapshot.header);
    state.turns = snapshot.turns;
    state.changes = snapshot.changes;
    state.pagination = Some(snapshot.pagination);
    state.pending_question = snapshot.pending_question;
    state.prompts.clear();
    state.loading = false;
    state.loading_older = false;
    state.error.clear();
}

pub fn set_error(state: &mut ChatState, message: impl Into<String>) {
    state.loading = false;
    state.loading_older = false;
    state.error = message.into();
}

/// Claim the older-page request. A stale task for a chat no longer shown
/// gets no cursor and must not update the state.
pub fn older_cursor(state: &mut ChatState, session_id: &str) -> Option<i64> {
    if state.session_id.as_deref() != Some(session_id)
        || state.loading_older
        || state.pagination.is_none_or(|p| !p.has_more)
    {
        return None;
    }
    let cursor = state.pagination?.next_cursor?;
    state.loading_older = true;
    Some(cursor)
}

pub fn apply_older_page(state: &mut ChatState, session_id: &str, detail: SessionDetailResponse) {
    if state.session_id.as_deref() != Some(session_id) {
        return;
    }
    let pagination = Pagination::from_detail(&detail);
    let mut turns = detail.turns;
    turns.append(&mut state.turns);
    state.turns = turns;
    state.pagination = Some(pagination);
    state.loading_older = false;
}

pub fn fail_older_page(state: &mut ChatState, session_id: &str) {
    if state.session_id.as_deref() == Some(session_id) {
        state.loading_older = false;
    }
}

pub fn set_prompts(state: &mut ChatState, session_id: &str, prompts: Vec<SessionPrompt>) {
    if state.session_id.as_deref() == Some(session_id) {
        state.prompts = prompts;
    }
}

/// A prompt can be scrolled to only when it is among the loaded turns.
pub fn has_prompt(state: &ChatState, from_end: usize) -> bool {
    state
        .turns
        .iter()
        .rev()
        .filter_map(|turn| turn.user.as_ref())
        .nth(from_end)
        .is_some()
}

pub fn remember_scroll(state: &mut ChatState, session_id: &str, anchor: ScrollAnchor) {
    state.scroll.insert(session_id.to_owned(), anchor);
}

pub fn forget_scroll(state: &mut ChatState, session_id: &str) {
    state.scroll.remove(session_id);
}

pub fn prune_scroll(state: &mut ChatState, live_ids: &HashSet<String>) {
    state.scroll.retain(|id, _| live_ids.contains(id));
    let excess = state.scroll.len().saturating_sub(MAX_SCROLL_POSITIONS);
    if excess == 0 {
        return;
    }
    let mut oldest: Vec<(i64, String)> = state
        .scroll
        .keys()
        .map(|id| {
            let recency = state
                .header
                .as_ref()
                .filter(|header| header.id == *id)
                .map(|header| header.updated_at)
                .unwrap_or(i64::MIN);
            (recency, id.clone())
        })
        .collect();
    oldest.sort();
    for (_, id) in oldest.into_iter().take(excess) {
        state.scroll.remove(&id);
    }
}

pub async fn load(client: &ConsoleClient, session_id: &str) -> Result<ChatSnapshot, String> {
    let bootstrap = client
        .sessions
        .get_bootstrap(session_id)
        .await
        .map_err(|error| error.to_string())?;
    let detail = bootstrap.detail;
    let pagination = Pagination::from_detail(&detail);
    let pending = bootstrap
        .pending_questions
        .iter()
        .find(|question| !question.request_id.is_empty())
        .map(|question| AskQuestionRequest {
            request_id: question.request_id.clone(),
            question: question.question.clone(),
            options: (!question.options.is_empty()).then(|| question.options.clone()),
            is_multi_select: question.is_multi_select.then_some(true),
            skippable: question.skippable,
            batch_id: question.batch_id.clone(),
        });
    let draft = bootstrap.draft.map(|draft| BootstrapDraft {
        text: draft.text,
        updated_at: draft.updated_at,
    });
    let changes = client
        .sessions
        .get_changes_without_diff(session_id)
        .await
        .unwrap_or_default();

    Ok(ChatSnapshot {
        header: detail.header,
        turns: detail.turns,
        changes,
        pagination,
        suggestions: bootstrap.suggestions,
        pending_question: pending,
        draft,
    })
}

pub async fn load_older(
    client: &ConsoleClient,
    session_id: &str,
    before: i64,
) -> Result<SessionDetailResponse, String> {
    client
        .sessions
        .get_paginated(session_id, Some(OLDER_PAGE_SIZE), Some(before))
        .await
        .map_err(|error| error.to_string())
}

pub async fn load_prompts(
    client: &ConsoleClient,
    session_id: &str,
) -> Result<Vec<SessionPrompt>, String> {
    client
        .sessions
        .prompts(session_id)
        .await
        .map_err(|error| error.to_string())
}

pub async fn load_tool_result(
    client: &ConsoleClient,
    session_id: &str,
    message_id: &str,
    call_id: &str,
) -> Result<ToolResult, String> {
    client
        .sessions
        .get_tool_result(session_id, message_id, call_id)
        .await
        .map_err(|error| error.to_string())
}

pub async fn load_change_diff(
    client: &ConsoleClient,
    session_id: &str,
    path: &str,
    turn_index: u32,
) -> Result<String, String> {
    client
        .sessions
        .get_change_diff(session_id, path, u64::from(turn_index))
        .await
        .map_err(|error| error.to_string())
}

pub async fn update_settings(
    client: &ConsoleClient,
    session_id: &str,
    payload: UpdateSessionDto,
) -> Result<SessionHeader, String> {
    client
        .sessions
        .update(session_id, payload)
        .await
        .map_err(|error| error.to_string())
}

pub async fn mark_read(client: &ConsoleClient, session_id: &str) -> Result<(), String> {
    client
        .sessions
        .mark_read(session_id)
        .await
        .map_err(|error| error.to_string())
}

pub async fn set_settled(
    client: &ConsoleClient,
    session_id: &str,
    settled: bool,
) -> Result<(), String> {
    if settled {
        client
            .sessions
            .settle(session_id)
            .await
            .map_err(|error| error.to_string())
    } else {
        client
            .sessions
            .unsettle(session_id)
            .await
            .map_err(|error| error.to_string())
    }
}

pub async fn fork(
    client: &ConsoleClient,
    session_id: &str,
    message_id: &str,
) -> Result<SessionHeader, String> {
    client
        .sessions
        .fork(session_id, message_id)
        .await
        .map_err(|error| error.to_string())
}
