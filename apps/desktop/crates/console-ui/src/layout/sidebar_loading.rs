//! Loading-state presentation for sidebar session rows.
//!
//! The sidebar receives session headers from the backend, while the active
//! desktop run and its permission/question prompts live in app state. Keeping
//! the merge here gives rows one source of truth for Working/Waiting display
//! without coupling the sidebar layout to run orchestration.

use console_core::{SessionHeaderExt, SessionListItem};
use gpui::{AnyElement, IntoElement};

use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SidebarLoadingState {
    Working { started_at: i64 },
    Waiting,
}

/// Resolve the visible loading state for one session.
///
/// The backend status covers sessions restored from an existing server run.
/// The explicit per-session inputs cover the local optimistic window while a
/// newly submitted run is connecting, and while a run is waiting for a
/// permission or question response. Each row is resolved independently so
/// multiple panes can each show their own running/waiting chat.
pub fn session_loading_state(
    session: &SessionListItem,
    running_started_at: Option<i64>,
    is_waiting: bool,
) -> Option<SidebarLoadingState> {
    if is_waiting || session.status == "needs_attention" {
        return Some(SidebarLoadingState::Waiting);
    }

    if let Some(started_at) = running_started_at {
        let started_at = if started_at > 0 {
            normalize_timestamp(started_at)
        } else {
            unix_time()
        };
        return Some(SidebarLoadingState::Working { started_at });
    }

    if session.status == "working" {
        return Some(SidebarLoadingState::Working {
            started_at: normalize_timestamp(session.updated_at),
        });
    }

    None
}

/// What the status slot at the left of a sidebar row shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RowStatus {
    Running,
    NeedsAttention,
    /// Parked until its snooze deadline: the clock.
    Snoozed,
    /// A run finished after the chat was last shown: the dot.
    Unread,
    /// Finished and already seen: the check.
    Done,
    /// Never run, or idle: the slot stays empty.
    Quiet,
}

impl RowStatus {
    /// Local run and prompt state outranks the server's value, which lags until
    /// the next list refresh. The server keeps a run active while a prompt is
    /// open, so Waiting must win over Working.
    pub fn resolve(
        loading_state: Option<SidebarLoadingState>,
        server_value: &str,
        snoozed: bool,
    ) -> Self {
        if snoozed {
            return Self::Snoozed;
        }
        match loading_state {
            Some(SidebarLoadingState::Waiting) => Self::NeedsAttention,
            Some(SidebarLoadingState::Working { .. }) => Self::Running,
            None => Self::from_server(server_value),
        }
    }

    /// The server names the visible state; an empty or unknown value is quiet.
    pub fn from_server(value: &str) -> Self {
        match normalized(value).as_str() {
            "running" | "working" => Self::Running,
            "needs_attention" | "attention" | "waiting" => Self::NeedsAttention,
            "snoozed" => Self::Snoozed,
            "unread" => Self::Unread,
            "done" | "completed" | "settled" => Self::Done,
            _ => Self::Quiet,
        }
    }
}

/// Which read-state entry a row's menu offers. The server also decides this:
/// it hides the entry while a run is active or the chat is settled, where the
/// read/unread write would be refused.
pub fn read_action(value: Option<&str>) -> Option<crate::primitives::ReadAction> {
    use crate::primitives::ReadAction;
    match value.map(normalized)?.as_str() {
        "mark_read" => Some(ReadAction::MarkRead),
        "mark_unread" => Some(ReadAction::MarkUnread),
        _ => None,
    }
}

fn normalized(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_owned()
}

/// Render the compact status icon used beside a session title.
pub fn status_indicator(state: SidebarLoadingState, theme: Theme) -> Option<AnyElement> {
    match state {
        // The elapsed Working-for label is sufficient for active runs; avoid
        // leasing a repainting spinner for every working sidebar row.
        SidebarLoadingState::Working { .. } => None,
        SidebarLoadingState::Waiting => {
            Some(app_icon(IconName::Alert, 12.0, theme.warning).into_any_element())
        }
    }
}

/// Placeholder titles the server's autotitle treats as unset. Kept for
/// display fallbacks; pending state itself comes from the server.
pub fn is_generic_title(title: &str) -> bool {
    matches!(
        title.trim(),
        "" | "New Session" | "New mobile session" | "New Chat" | "New chat" | "Untitled"
    )
}

/// The session's title is still the placeholder but the first prompt is
/// already running or sent, so the server is generating a real one: show a loading
/// label instead of the placeholder text. The same update that delivers the
/// generated title clears the state, so no event link is needed.
pub fn title_is_pending(
    session: &SessionListItem,
    loading_state: Option<SidebarLoadingState>,
) -> bool {
    let is_active = loading_state.is_some();
    session.title_pending || (is_active && is_generic_title(session.display_title()))
}

fn normalize_timestamp(timestamp: i64) -> i64 {
    if timestamp > 10_000_000_000 {
        timestamp / 1000
    } else {
        timestamp
    }
}

fn unix_time() -> i64 {
    chrono::Utc::now().timestamp()
}
