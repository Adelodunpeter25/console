//! Ported from GPUI `console-ui/src/chat/row.rs`: row assembly and turn
//! rendering for the transcript list. The GPUI version reads a
//! `TranscriptView` entity per row; compose rows take [`TranscriptRowState`]
//! instead, which carries the same disclosure state and handlers.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use console_core::{AgentMessage, AssistantContentPart, Turn};
use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::change_chips::{OpenChangeHandler, TurnChanges};
use super::message_bubble::{AssistantMessageBubble, CopyHandler, ForkHandler, UserMessageBubble};
use super::toolcalls::{OnToolCallsAction, ToolCalls, ToolCallsState};
use super::turn_changes::turn_changes_for_turn;
use super::working_indicator::WorkingIndicator;
use super::{TEXT_GHOST, TEXT_TERTIARY, annotation_label};

/// How far below its final spot a just-sent bubble starts before settling.
/// Compose has no `with_animation` yet, so the rise plays as none.
const SEND_RISE: f32 = 10.0;

/// Options for [`transcript_row`], standing in for the GPUI entity state the
/// original read per row.
pub struct TranscriptRowState<'a> {
    pub turn_changes: &'a HashMap<String, Rc<TurnChanges>>,
    pub expanded_user_messages: &'a HashSet<String>,
    pub thinking_expanded: Rc<RefCell<HashSet<String>>>,
    pub tool_calls_state: Rc<RefCell<ToolCallsState>>,
    pub changes_expanded: HashSet<String>,
    pub on_toggle_user_expand: Option<Rc<dyn Fn(String)>>,
    pub on_toggle_turn_changes: Option<Rc<dyn Fn(String)>>,
    pub on_open_change: Option<OpenChangeHandler>,
    pub on_thinking_toggle: Option<Rc<dyn Fn(String, bool)>>,
    pub on_tool_calls_action: Option<OnToolCallsAction>,
    pub on_fork: Option<ForkHandler>,
    pub on_copy: Option<CopyHandler>,
}

/// Builds one transcript row for the list. The live working indicator is
/// rendered by the caller as the trailing row while a run streams.
pub fn transcript_row(turns: &[Turn], index: usize, state: &TranscriptRowState<'_>) -> View {
    let Some(turn) = turns.get(index) else {
        return div();
    };

    let mut column_view = column().w_full().gap(6.);

    if let Some(AgentMessage::User {
        id,
        content,
        annotations,
        context_files,
        created_at,
        approval_mode,
        ..
    }) = turn.user.as_ref()
    {
        let expand_key = id.clone().unwrap_or_else(|| format!("turn-{index}"));
        let user_expanded = state.expanded_user_messages.contains(&expand_key);
        let on_toggle = state.on_toggle_user_expand.clone();
        let toggle_key = expand_key.clone();
        let bubble = UserMessageBubble::new(content.clone())
            .created_at(*created_at)
            .plan_mode(approval_mode.as_deref() == Some("plan"))
            .selection_row(format!("user-{index}"))
            .expanded(user_expanded)
            .on_toggle_expand(move || {
                if let Some(on_toggle) = &on_toggle {
                    on_toggle(toggle_key.clone());
                }
            })
            .context_files(context_files.clone().unwrap_or_default())
            .annotations(
                annotations
                    .as_ref()
                    .map(|list| {
                        list.iter()
                            .map(|annotation| annotation_label(annotation))
                            .collect()
                    })
                    .unwrap_or_default(),
            )
            .on_copy(state.on_copy.clone());
        column_view = column_view.child(bubble.view());
    }

    if let Some(run) = turn.run.as_ref() {
        let mut tc = ToolCalls::new(
            run.run_id.clone(),
            run.events.clone(),
            run.working,
            run.started_at,
            (run.elapsed_ms.max(0) / 1000) as u64,
            state.tool_calls_state.clone(),
        );
        if let Some(on_action) = state.on_tool_calls_action.clone() {
            tc = tc.on_action(move |action| on_action(action));
        }
        column_view = column_view.child(tc.view());
    }

    let turn_changes = turn_changes_for_turn(turns, state.turn_changes, index);
    let response_count = turn.responses.len();
    for (resp_idx, response) in turn.responses.iter().enumerate() {
        let AgentMessage::Assistant {
            content,
            created_at,
            id,
            tok_per_sec,
            stop_reason,
            ..
        } = response
        else {
            continue;
        };
        let changes = if resp_idx + 1 == response_count {
            turn_changes.clone()
        } else {
            None
        };
        column_view = column_view.child(render_assistant_bubble(
            state,
            index,
            resp_idx,
            content,
            *created_at,
            id.clone(),
            *tok_per_sec,
            changes,
            stop_reason.as_deref(),
            false,
        ));
    }

    column_view
}

#[allow(clippy::too_many_arguments)]
fn render_assistant_bubble(
    state: &TranscriptRowState<'_>,
    turn_index: usize,
    response_index: usize,
    content: &[AssistantContentPart],
    created_at: Option<i64>,
    id: Option<String>,
    tok_per_sec: Option<f64>,
    turn_changes: Option<Rc<TurnChanges>>,
    stop_reason: Option<&str>,
    streaming: bool,
) -> View {
    let turn_id = turn_changes
        .as_ref()
        .map(|turn| turn.user_message_id.clone())
        .unwrap_or_default();
    let changes_expanded = state.changes_expanded.contains(&turn_id);
    let thinking_state = state.thinking_expanded.clone();
    let on_thinking_toggle = state.on_thinking_toggle.clone();
    let on_toggle_changes = state.on_toggle_turn_changes.clone();
    AssistantMessageBubble::new(content.to_vec())
        .file_changes(turn_changes)
        .changes_expanded(changes_expanded)
        .on_toggle_changes(move || {
            if let Some(on_toggle) = &on_toggle_changes {
                on_toggle(turn_id.clone());
            }
        })
        .on_open_change(state.on_open_change.clone())
        .fork_message_id(id)
        .on_fork(state.on_fork.clone())
        .copy_content(
            content
                .iter()
                .filter_map(|part| match part {
                    AssistantContentPart::Text { text, .. }
                    | AssistantContentPart::Thinking { text } => Some(text.as_str()),
                    AssistantContentPart::ToolCall { .. } | AssistantContentPart::Image { .. } => {
                        None
                    }
                })
                .collect::<Vec<_>>()
                .join("\n\n"),
        )
        .thinking_expanded(thinking_state)
        .on_thinking_toggle(move |thinking_id, expanded| {
            if let Some(on_thinking_toggle) = &on_thinking_toggle {
                on_thinking_toggle(thinking_id, expanded);
            }
        })
        .created_at(created_at)
        .tok_per_sec(tok_per_sec)
        .selection_row(format!("turn-{turn_index}-resp-{response_index}"))
        .streaming(streaming)
        .is_error(stop_reason == Some("error"))
        .on_copy(state.on_copy.clone())
        .view()
}

/// A wake divider: the server's "background work continued" label between
/// turns.
pub fn render_wake_divider(label: impl Into<String>) -> View {
    text(label.into())
        .px(10.)
        .py(5.)
        .text_size(11.5)
        .text_color(token(TEXT_TERTIARY))
}

/// The transcript's empty state.
pub fn empty_state() -> View {
    column()
        .grow()
        .items_center()
        .justify_center()
        .gap(8.)
        .child(app_icon(IconName::Bot, 32.))
        .child(
            text("Start a conversation")
                .text_size(14.)
                .text_color(token(TEXT_GHOST)),
        )
}

/// Trailing row while a run streams: the live working indicator plus the
/// tool-call count, mirroring the GPUI tail row.
pub fn working_row(started_at: i64, tool_count: usize) -> View {
    let tool_count_label = (tool_count > 0).then(|| {
        format!(
            "· {tool_count} {}",
            if tool_count == 1 {
                "tool call"
            } else {
                "tool calls"
            }
        )
    });
    row().w_full().px(20.).py(4.).justify_center().child(
        row()
            .w_full()
            .max_w(768.)
            .px(2.)
            .gap(7.)
            .items_center()
            .child(WorkingIndicator::new(started_at).view())
            .child(
                tool_count_label
                    .map(|label| {
                        text(label)
                            .text_size(11.5)
                            .text_color(token(TEXT_GHOST))
                            .into()
                    })
                    .unwrap_or_else(div),
            ),
    )
}

/// One full-width transcript row wrapper: centred 768px column, matching the
/// GPUI list row geometry.
pub fn transcript_row_container(child: View) -> View {
    div()
        .w_full()
        .px(20.)
        .py(4.)
        .justify_center()
        .child(div().w_full().max_w(768.).child(child))
}

/// Unused in this build (compose has no send animation yet) but kept so the
/// ported constant documents the original geometry.
pub fn send_rise_offset(delta: f32) -> f32 {
    (1.0 - delta) * SEND_RISE
}
