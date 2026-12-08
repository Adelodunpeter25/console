use console_core::{SessionHeaderExt, SessionListItem};
use zgx::compose::View;

use crate::icons::{IconName, app_icon};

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
    /// A run finished after the chat was last shown: the dot.
    Unread,
    /// Finished and already seen: the check.
    Done,
    /// Never run, or idle: the slot stays empty.
    Quiet,
}

impl RowStatus {
    /// The server names the visible state; an empty or unknown value is quiet.
    /// A local Waiting prompt overrides this until the next list refresh,
    /// because the server keeps the run active while a prompt is open.
    pub fn from_server(value: &str) -> Self {
        match normalized(value).as_str() {
            "running" | "working" => Self::Running,
            "needs_attention" | "attention" | "waiting" => Self::NeedsAttention,
            "unread" => Self::Unread,
            "done" | "completed" | "settled" => Self::Done,
            _ => Self::Quiet,
        }
    }
}

/// Which read-state entry a row's menu offers. The server also decides this:
/// it hides the entry while a run is active or the chat is settled, where the
/// read/unread write would be refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadAction {
    MarkRead,
    MarkUnread,
}

pub fn read_action(value: Option<&str>) -> Option<ReadAction> {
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
///
/// The elapsed Working-for label is sufficient for active runs; zgx has no
/// shared repaint clock to lease a spinner from, so Working draws nothing —
/// the same choice the GPUI port makes.
pub fn status_indicator(state: SidebarLoadingState) -> Option<View> {
    match state {
        SidebarLoadingState::Working { .. } => None,
        SidebarLoadingState::Waiting => Some(app_icon(IconName::Alert, 12.)),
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
/// already running or sent, so the server is generating a real one: show a
/// loading label instead of the placeholder text. The same update that
/// delivers the generated title clears the state, so no event link is needed.
pub fn title_is_pending(
    session: &SessionListItem,
    loading_state: Option<SidebarLoadingState>,
) -> bool {
    let is_active = loading_state.is_some();
    session.title_pending || (is_active && is_generic_title(&session.display_title()))
}

fn normalize_timestamp(timestamp: i64) -> i64 {
    if timestamp > 10_000_000_000 {
        timestamp / 1000
    } else {
        timestamp
    }
}

fn unix_time() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or(0)
}

/// "just now", "3m ago", "2h ago", then days — the shape the session hover
/// card shows. console-zgx has no chrono dependency, so the date-with-a-name
/// fallback the GPUI formatter uses is replaced by day counts.
pub fn format_time_ago(timestamp: i64) -> String {
    let timestamp = normalize_timestamp(timestamp);
    let seconds = unix_time().saturating_sub(timestamp).max(0);
    if seconds < 60 {
        return "just now".into();
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes}m ago");
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{hours}h ago");
    }
    format!("{}d ago", hours / 24)
}
