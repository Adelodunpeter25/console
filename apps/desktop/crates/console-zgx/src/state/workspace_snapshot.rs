//! The per-pane chat snapshot, ported from `state/workspace_snapshot.rs`.
//! It gathers session, run and usage state in one pure pass so a shell can
//! render a pane without repeatedly walking server lists.

use std::collections::HashMap;

use console_core::types::agent::AskQuestionRequest;
use console_core::types::{ContextSnapshot, UsageReport};
use console_core::{
    Automation, BackgroundWork, QueuedPrompt, SessionListItem, SubagentInfo, WebhookSubscription,
};

/// A surfaced error: persistent errors carry Retry/Discard actions upstream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneError {
    pub message: String,
    pub persistent: bool,
}

/// Derived chat state for one pane and one render pass.
#[derive(Clone)]
pub struct PaneChatSnapshot {
    pub session_id: Option<String>,
    /// Worktree launch state from the session header, when one is in flight.
    pub launch_state: Option<String>,
    pub error: Option<PaneError>,
    pub notice: Option<String>,
    pub subagents: Vec<SubagentInfo>,
    pub subagents_running: bool,
    pub shells: Vec<BackgroundWork>,
    pub automations: Vec<Automation>,
    pub webhooks: Vec<WebhookSubscription>,
    pub queued_prompts: Vec<QueuedPrompt>,
    pub suggestions: Vec<String>,
    pub pending_question: Option<AskQuestionRequest>,
    pub usage_report: Option<UsageReport>,
    pub usage_loading: bool,
    pub context_snapshot: Option<ContextSnapshot>,
    /// Once a chat has messages its folder/cwd selector is locked.
    pub session_has_messages: bool,
}

/// Inputs collected from plain state by the caller, e.g. the pane's active
/// session from `tabs::session_for_pane` and lists from `EnvironmentState`.
pub struct ChatSnapshotInput<'a> {
    pub session_id: Option<&'a str>,
    pub sessions: &'a [SessionListItem],
    pub session_provider: Option<String>,
    pub selected_model_provider: Option<&'a str>,
    pub fallback_provider: &'a str,
    pub error: Option<PaneError>,
    pub notice: Option<String>,
    pub subagents: Vec<SubagentInfo>,
    pub shells: Vec<BackgroundWork>,
    pub automations: Vec<Automation>,
    pub webhooks: Vec<WebhookSubscription>,
    pub queued_prompts: Vec<QueuedPrompt>,
    pub suggestions: Vec<String>,
    pub pending_question: Option<AskQuestionRequest>,
    pub usage_reports: Option<&'a HashMap<String, Option<UsageReport>>>,
    pub usage_loading: bool,
    pub context_snapshot: Option<ContextSnapshot>,
    pub session_has_messages: bool,
}

/// Gather one pane's chat state without mutating anything.
pub fn pane_chat_snapshot(input: ChatSnapshotInput<'_>) -> PaneChatSnapshot {
    let header = input
        .session_id
        .and_then(|id| input.sessions.iter().find(|session| session.id == id));
    let provider = input
        .session_provider
        .or_else(|| input.selected_model_provider.map(str::to_owned))
        .unwrap_or_else(|| input.fallback_provider.to_owned());
    let usage_report = input
        .usage_reports
        .and_then(|reports| reports.get(&provider))
        .and_then(|report| report.clone());
    let subagents_running = input.subagents.iter().any(|sub| sub.status == "running");

    PaneChatSnapshot {
        session_id: input.session_id.map(str::to_owned),
        launch_state: header.and_then(|session| session.launch_state.clone()),
        error: input.error,
        notice: input.notice,
        subagents: input.subagents,
        subagents_running,
        shells: input.shells,
        automations: input.automations,
        webhooks: input.webhooks,
        queued_prompts: input.queued_prompts,
        suggestions: input.suggestions,
        pending_question: input.pending_question,
        usage_report,
        usage_loading: input.usage_loading,
        context_snapshot: input.context_snapshot,
        session_has_messages: input.session_has_messages,
    }
}

/// Popovers that should be closed because their pill disappeared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaneMenuFlags {
    pub close_subagents: bool,
    pub close_shells: bool,
    pub close_automations: bool,
}

pub fn stale_menus(snapshot: &PaneChatSnapshot, open: PaneMenuFlags) -> PaneMenuFlags {
    PaneMenuFlags {
        close_subagents: open.close_subagents && snapshot.subagents.is_empty(),
        close_shells: open.close_shells && snapshot.shells.is_empty(),
        close_automations: open.close_automations
            && snapshot.automations.is_empty()
            && snapshot.webhooks.is_empty(),
    }
}
