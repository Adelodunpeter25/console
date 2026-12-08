use std::rc::Rc;

use console_core::{ProjectInfo, ProjectInfoExt, SessionHeaderExt, SessionListItem};
use zgx::{
    compose::{View, prelude::*},
    input::{EventPhase, InputEvent, PointerButton},
    reactive::Signal,
    theme::token,
};

use crate::{
    components::primitives::motion::spin_slow,
    icons::{IconName, app_icon},
};

use super::{
    Action, Action1, ROW_GAP, RowStatus, STATUS_SLOT, SessionRowMeta, SidebarLoadingState,
    draft_badge, read_action, row_container, scheduled_badge, session_loading_state, status_slot,
    title_is_pending, title_label,
};

/// The settle shortcut as it reads on this platform.
pub const SETTLE_SHORTCUT_LABEL: &str = if cfg!(target_os = "macos") {
    "⇧⌘S"
} else {
    "Ctrl+Shift+S"
};

/// The pin shortcut as it reads on this platform.
pub const PIN_SHORTCUT_LABEL: &str = if cfg!(target_os = "macos") {
    "⇧⌘P"
} else {
    "Ctrl+Shift+P"
};

/// The delete shortcut as it reads on this platform.
pub const DELETE_SHORTCUT_LABEL: &str = if cfg!(target_os = "macos") {
    "⇧⌘D"
} else {
    "Ctrl+Shift+D"
};

/// Tooltip for the settle toggle: the action it performs, plus the shortcut
/// that does the same thing from the keyboard.
pub fn settle_tooltip_label(settled: bool) -> String {
    let action = if settled {
        "Move back to active"
    } else {
        "Settle chat"
    };
    format!("{action} ({SETTLE_SHORTCUT_LABEL})")
}

/// The row's second line: the server the chat lives on, always shown in full.
fn server_line(host: &str) -> View {
    row()
        .ml(STATUS_SLOT + ROW_GAP)
        .items_center()
        .gap_x(4.)
        .text_size(11.5)
        .text_color(token("console.text_ghost"))
        .child(row().shrink_0().child(app_icon(IconName::Server, 11.)))
        .child(text(host.to_string()))
}

/// One session row: status slot, title (or inline rename editor), scheduled
/// and draft badges, server line, and a right-click menu. The GPUI port's
/// hover card and drag preview have no zgx equivalents; the card content
/// renders through [`render_session_card_content`] for whichever anchoring the
/// caller builds.
#[allow(clippy::too_many_arguments)]
pub struct SidebarSessionItem {
    session: SessionListItem,
    is_active: bool,
    loading_state: Option<SidebarLoadingState>,
    has_draft: bool,
    has_automation: bool,
    has_webhook: bool,
    host_badge: Option<SessionRowMeta>,
    is_renaming: bool,
    rename_input: Option<Signal<String>>,
    project_name: String,
    on_click: Action,
    on_open_in_new_window: Action,
    on_rename: Action,
    on_commit_rename: Action,
    on_cancel_rename: Action,
    on_toggle_pin: Action,
    on_settle: Action,
    on_unsettle: Action,
    on_toggle_read: Action,
    on_delete: Action,
}

impl SidebarSessionItem {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        session: SessionListItem,
        is_active: bool,
        loading_state: Option<SidebarLoadingState>,
        has_draft: bool,
        is_renaming: bool,
        rename_input: Option<Signal<String>>,
        project_name: String,
        on_click: Action,
        on_open_in_new_window: Action,
        on_rename: Action,
        on_commit_rename: Action,
        on_cancel_rename: Action,
        on_toggle_pin: Action,
        on_settle: Action,
        on_unsettle: Action,
        on_toggle_read: Action,
        on_delete: Action,
    ) -> Self {
        Self {
            session,
            is_active,
            loading_state,
            has_draft,
            has_automation: false,
            has_webhook: false,
            host_badge: None,
            is_renaming,
            rename_input,
            project_name,
            on_click,
            on_open_in_new_window,
            on_rename,
            on_commit_rename,
            on_cancel_rename,
            on_toggle_pin,
            on_settle,
            on_unsettle,
            on_toggle_read,
            on_delete,
        }
    }

    pub fn scheduled(mut self, has_automation: bool, has_webhook: bool) -> Self {
        self.has_automation = has_automation;
        self.has_webhook = has_webhook;
        self
    }

    pub fn host_badge(mut self, badge: Option<SessionRowMeta>) -> Self {
        self.host_badge = badge;
        self
    }

    pub fn render(self) -> View {
        let session = self.session;
        let is_active = self.is_active;
        let session_id = session.id.clone();
        let pinned = session.pinned_at.is_some();
        let settled = session.settled_at.is_some();

        let title_pending = title_is_pending(&session, self.loading_state);
        let display_title = if title_pending {
            "Generating title…".to_string()
        } else {
            session.display_title().to_string()
        };

        // A pending question or permission prompt is local state the last
        // session list may not carry yet, and the server keeps the run active
        // while it waits. Let the prompt take the row off its spinner at once
        // instead of waiting for the next list refresh.
        let row_status = if matches!(self.loading_state, Some(SidebarLoadingState::Waiting)) {
            RowStatus::NeedsAttention
        } else {
            RowStatus::from_server(&session.row_status)
        };

        let status = |icon: IconName, tip: &'static str| {
            status_slot()
                .id(format!("status-{}", session_id))
                .tooltip(tip)
                .text_color(match row_status {
                    RowStatus::Running => token("console.accent"),
                    RowStatus::NeedsAttention | RowStatus::Unread => token("console.badge"),
                    _ => token("console.success"),
                })
                .child(app_icon(icon, 15.))
        };
        let status_indicator = match row_status {
            RowStatus::Running => status_slot()
                .id(format!("status-{}", session_id))
                .tooltip("Running")
                .text_color(token("console.accent"))
                .child(spin_slow(IconName::LoaderCircle, 15.)),
            RowStatus::NeedsAttention => status(IconName::Alert, "Needs attention"),
            RowStatus::Unread => status(IconName::Unread, "Unread"),
            RowStatus::Done => status(IconName::Done, "Done"),
            RowStatus::Quiet => status_slot(),
        };

        let title: View = if let Some(rename_input) = self.rename_input {
            // The GPUI port commits and cancels through bound actions; zgx has
            // no key-context action binding, so the editor carries explicit
            // confirm and dismiss buttons beside the field.
            let on_commit = self.on_commit_rename.clone();
            let on_cancel = self.on_cancel_rename.clone();
            row()
                .id(format!("session-rename-{}", session_id))
                .h(22.)
                .grow()
                .min_w(0.)
                .px(4.)
                .rounded(5.)
                .border(1.)
                .border_color(token("console.accent"))
                .bg(token("console.overlay"))
                .items_center()
                .gap(2.)
                .child(
                    text_input("Rename", rename_input)
                        .grow()
                        .min_w(0.)
                        .h_full()
                        .rounded(4.)
                        .bg(token("console.surface"))
                        .text_color(token("console.text")),
                )
                .child(
                    row()
                        .id(format!("session-rename-cancel-{}", session_id))
                        .w(18.)
                        .h(18.)
                        .shrink_0()
                        .items_center()
                        .justify_center()
                        .text_color(token("console.text_tertiary"))
                        .hover(|style| style.bg(token("console.overlay")))
                        .child(app_icon(IconName::X, 11.))
                        .on_click(move || on_cancel()),
                )
                .child(
                    row()
                        .id(format!("session-rename-commit-{}", session_id))
                        .w(18.)
                        .h(18.)
                        .shrink_0()
                        .items_center()
                        .justify_center()
                        .text_color(token("console.accent"))
                        .hover(|style| style.bg(token("console.overlay")))
                        .child(app_icon(IconName::Check, 11.))
                        .on_click(move || on_commit()),
                )
        } else {
            title_label(is_active)
                .when(title_pending, |style| {
                    style
                        .italic(true)
                        .text_color(token("console.text_tertiary"))
                })
                .child(text(display_title.clone()).when(title_pending, |style| style.italic(true)))
        };

        let host_label = self.host_badge.as_ref().and_then(|meta| meta.host.clone());
        let on_click = self.on_click.clone();
        let has_scheduled = self.has_automation || self.has_webhook;

        let mut row = row_container(session.id.clone(), is_active)
            // Settled chats read as archived: slightly dimmed everywhere.
            .when(settled, |style| style.opacity(0.7))
            .when(!self.is_renaming, |element| {
                element.on_click(move || on_click())
            })
            .child(
                column()
                    .grow()
                    .min_w(0.)
                    .gap_y(2.)
                    .child(
                        row()
                            .items_center()
                            .gap_x(ROW_GAP)
                            .child(status_indicator)
                            .child(title)
                            .when(has_scheduled, |el| {
                                el.child(scheduled_badge(
                                    format!("scheduled-{}", session_id),
                                    self.has_automation,
                                    self.has_webhook,
                                ))
                            })
                            .when(self.has_draft, |el| {
                                el.child(draft_badge(format!("draft-{}", session_id)))
                            }),
                    )
                    .when_some(host_label, |col, label| col.child(server_line(&label))),
            );

        if !self.is_renaming {
            let on_open_in_new_window = self.on_open_in_new_window.clone();
            let on_rename = self.on_rename.clone();
            let on_toggle_pin = self.on_toggle_pin.clone();
            let on_settle = self.on_settle.clone();
            let on_unsettle = self.on_unsettle.clone();
            let on_toggle_read = self.on_toggle_read.clone();
            let on_delete = self.on_delete.clone();
            let read_entry = read_action(session.read_action.as_deref()).is_some();
            row = component(move |cx| {
                let open = cx.state(false);
                let open_row = open.clone();
                let row_view = row.relative().on_event(move |cx| {
                    if cx.phase == EventPhase::Capture {
                        return;
                    }
                    if matches!(
                        cx.event,
                        InputEvent::PointerDown {
                            button: PointerButton::Secondary,
                            ..
                        }
                    ) {
                        cx.stop_propagation();
                        open_row.set(true);
                    }
                });

                let open_watch = open.clone();
                let close = open.clone();
                let menu_row = {
                    let close = close.clone();
                    move |label: String, destructive: bool, action: Action| {
                        let close = close.clone();
                        zgx::compose::row()
                            .h(30.)
                            .px(9.)
                            .rounded(6.)
                            .items_center()
                            .text_size(12.5)
                            .text_color(if destructive {
                                token("console.badge")
                            } else {
                                token("console.text")
                            })
                            .hover(|s| s.bg(token("console.overlay_strong")))
                            .child(text(label))
                            .on_click(move || {
                                close.set(false);
                                action();
                            })
                    }
                };

                row_view.child_when(
                    move || open_watch.get().then_some(()),
                    move |(), _| {
                        let mut items = Vec::new();
                        items.push(menu_row(
                            "Open in new window".into(),
                            false,
                            on_open_in_new_window.clone(),
                        ));
                        items.push(menu_row("Rename".into(), false, on_rename.clone()));
                        items.push(menu_row(
                            if pinned { "Unpin" } else { "Pin" }.into(),
                            false,
                            on_toggle_pin.clone(),
                        ));
                        items.push(menu_row(
                            if settled {
                                "Move back to active".into()
                            } else {
                                format!("Settle chat ({SETTLE_SHORTCUT_LABEL})")
                            },
                            false,
                            if settled {
                                on_unsettle.clone()
                            } else {
                                on_settle.clone()
                            },
                        ));
                        if read_entry {
                            items.push(menu_row(
                                if settled { "Mark unread" } else { "Mark read" }.into(),
                                false,
                                on_toggle_read.clone(),
                            ));
                        }
                        items.push(menu_row(
                            format!("Delete ({DELETE_SHORTCUT_LABEL})"),
                            true,
                            on_delete.clone(),
                        ));
                        column()
                            .w(220.)
                            .p(4.)
                            .absolute()
                            .top(36.)
                            .left(0.)
                            .rounded(9.)
                            .border(1.)
                            .border_color(token("console.border"))
                            .bg(token("console.raised"))
                            .text_color(token("console.text"))
                            .children(items)
                    },
                )
            });
        }

        row
    }
}

/// Build one sidebar session row, mirroring the GPUI
/// `render_sidebar_session_item` wiring: active state, loading state, project
/// name resolution and per-action closures.
#[allow(clippy::too_many_arguments)]
pub fn render_sidebar_session_item(
    session: SessionListItem,
    projects: &[ProjectInfo],
    selected_id: Option<&str>,
    running_started_at: Option<i64>,
    is_waiting: bool,
    has_draft: bool,
    has_automation: bool,
    has_webhook: bool,
    host_badge: Option<SessionRowMeta>,
    on_select: &Action1<String>,
    on_open_in_new_window: &Action1<String>,
    on_rename: &Action1<String>,
    on_commit_rename: &Action,
    on_cancel_rename: &Action,
    on_toggle_pin: &Action1<String>,
    on_settle: &Action1<String>,
    on_unsettle: &Action1<String>,
    on_toggle_read: &Action1<String>,
    on_delete: &Action1<String>,
    renaming_session_id: Option<&str>,
    rename_input: Option<Signal<String>>,
) -> View {
    let is_active = selected_id == Some(session.id.as_str());
    let loading_state = session_loading_state(&session, running_started_at, is_waiting);
    let project_name = projects
        .iter()
        .find(|project| project.matches_session(&session))
        .map(|project| project.name.clone())
        .unwrap_or_else(|| {
            if session.project_id.is_none()
                || session.cwd.is_empty()
                || session.cwd.contains("/scratch/")
                || session.cwd.contains("\\scratch\\")
            {
                "No Project".to_string()
            } else {
                std::path::Path::new(&session.cwd)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .filter(|name| !name.is_empty() && name.len() < 32)
                    .unwrap_or("No Project")
                    .to_string()
            }
        });
    let session_id = session.id.clone();
    let is_renaming = renaming_session_id == Some(session_id.as_str());
    SidebarSessionItem::new(
        session,
        is_active,
        loading_state,
        has_draft,
        is_renaming,
        is_renaming.then_some(rename_input).flatten(),
        project_name,
        {
            let session_id = session_id.clone();
            let on_select = on_select.clone();
            Rc::new(move || on_select(session_id.clone()))
        },
        {
            let session_id = session_id.clone();
            let on_open = on_open_in_new_window.clone();
            Rc::new(move || on_open(session_id.clone()))
        },
        {
            let session_id = session_id.clone();
            let on_rename = on_rename.clone();
            Rc::new(move || on_rename(session_id.clone()))
        },
        on_commit_rename.clone(),
        on_cancel_rename.clone(),
        {
            let session_id = session_id.clone();
            let on_toggle_pin = on_toggle_pin.clone();
            Rc::new(move || on_toggle_pin(session_id.clone()))
        },
        {
            let session_id = session_id.clone();
            let on_settle = on_settle.clone();
            Rc::new(move || on_settle(session_id.clone()))
        },
        {
            let session_id = session_id.clone();
            let on_unsettle = on_unsettle.clone();
            Rc::new(move || on_unsettle(session_id.clone()))
        },
        {
            let session_id = session_id.clone();
            let on_toggle_read = on_toggle_read.clone();
            Rc::new(move || on_toggle_read(session_id.clone()))
        },
        {
            let on_delete = on_delete.clone();
            Rc::new(move || on_delete(session_id.clone()))
        },
    )
    .scheduled(has_automation, has_webhook)
    .host_badge(host_badge)
    .render()
}
