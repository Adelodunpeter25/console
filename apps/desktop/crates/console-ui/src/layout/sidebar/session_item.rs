use std::cell::Cell;
use std::rc::Rc;

use console_core::{ProjectInfo, ProjectInfoExt, SessionHeaderExt, SessionListItem};
use gpui::{
    App, AppContext, Bounds, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    Pixels, Point, RenderOnce, StatefulInteractiveElement, Styled, Window, actions, anchored,
    canvas, deferred, div, prelude::FluentBuilder, px,
};

use super::item_row::{
    ROW_GAP, STATUS_SLOT, SessionRowMeta, draft_badge, row_container, scheduled_badge, status_slot,
    title_label,
};
use super::session_card::{
    CardStatusMark, SidebarHoverManager, dismiss_card, on_card_hover, on_row_hover,
    render_session_card_content,
};
use crate::input::ComposerInput;
use crate::layout::sidebar_loading::{self as sidebar, SidebarLoadingState};
use crate::primitives::motion;
use crate::primitives::tooltip::Tooltip;
use crate::primitives::{IconName, app_icon, session_context_menu};
use crate::theme::Theme;
use crate::workspace::{WorkspaceDrag, WorkspaceDragPreview};

actions!(
    console_sidebar_rename,
    [CommitSessionRename, CancelSessionRename]
);

pub const SESSION_RENAME_PARENT_CONTEXT: &str = "ConsoleSessionRename";
pub const SESSION_RENAME_FIELD_CONTEXT: &str = "ConsoleSessionRename > ComposerInput";

/// Bind rename actions after the generic ComposerInput bindings so Enter here
/// commits the inline editor instead of submitting the composer action.
pub fn init_session_rename_keybindings(cx: &mut App) {
    use gpui::KeyBinding;
    cx.bind_keys([
        KeyBinding::new(
            "enter",
            CommitSessionRename,
            Some(SESSION_RENAME_FIELD_CONTEXT),
        ),
        KeyBinding::new(
            "escape",
            CancelSessionRename,
            Some(SESSION_RENAME_FIELD_CONTEXT),
        ),
    ]);
}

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

/// The row's second line: the server the chat lives on, always shown in full,
/// followed by the checkout (worktree branch or box name), which truncates.
fn server_line(host: Option<&str>, checkout: Option<(&str, IconName)>, theme: Theme) -> gpui::Div {
    div()
        .ml(px(STATUS_SLOT + ROW_GAP))
        .min_w_0()
        .flex()
        .items_center()
        .gap_x(px(4.0))
        .text_size(px(11.5))
        .text_color(theme.text_ghost)
        .when_some(host, |line, host| {
            line.child(
                div()
                    .flex_none()
                    .child(app_icon(IconName::Server, 11.0, theme.text_ghost)),
            )
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .child(host.to_string()),
            )
        })
        .when_some(checkout, |line, (label, icon)| {
            line.when(host.is_some(), |line| {
                line.child(div().flex_none().child("·"))
            })
            .child(
                div()
                    .flex_none()
                    .child(app_icon(icon, 11.0, theme.text_ghost)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label.to_string()),
            )
        })
}

#[derive(IntoElement)]
pub struct SidebarSessionItem {
    session: SessionListItem,
    is_active: bool,
    loading_state: Option<SidebarLoadingState>,
    has_draft: bool,
    has_automation: bool,
    has_webhook: bool,
    host_badge: Option<SessionRowMeta>,
    is_renaming: bool,
    rename_input: Option<Entity<ComposerInput>>,
    project_name: String,
    on_click: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_open_in_new_window: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_rename: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_commit_rename: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_cancel_rename: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_toggle_pin: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_settle: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_unsettle: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_snooze: Rc<dyn Fn(i64, &mut Window, &mut App) + 'static>,
    on_unsnooze: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_snooze_custom: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_toggle_read: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_move: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    on_delete: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

impl SidebarSessionItem {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        session: SessionListItem,
        is_active: bool,
        loading_state: Option<SidebarLoadingState>,
        has_draft: bool,
        is_renaming: bool,
        rename_input: Option<Entity<ComposerInput>>,
        project_name: String,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
        on_open_in_new_window: impl Fn(&mut Window, &mut App) + 'static,
        on_rename: impl Fn(&mut Window, &mut App) + 'static,
        on_commit_rename: impl Fn(&mut Window, &mut App) + 'static,
        on_cancel_rename: impl Fn(&mut Window, &mut App) + 'static,
        on_toggle_pin: impl Fn(&mut Window, &mut App) + 'static,
        on_settle: impl Fn(&mut Window, &mut App) + 'static,
        on_unsettle: impl Fn(&mut Window, &mut App) + 'static,
        on_snooze: impl Fn(i64, &mut Window, &mut App) + 'static,
        on_unsnooze: impl Fn(&mut Window, &mut App) + 'static,
        on_snooze_custom: impl Fn(&mut Window, &mut App) + 'static,
        on_toggle_read: impl Fn(&mut Window, &mut App) + 'static,
        on_delete: impl Fn(&mut Window, &mut App) + 'static,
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
            on_click: Rc::new(on_click),
            on_open_in_new_window: Rc::new(on_open_in_new_window),
            on_rename: Rc::new(on_rename),
            on_commit_rename: Rc::new(on_commit_rename),
            on_cancel_rename: Rc::new(on_cancel_rename),
            on_toggle_pin: Rc::new(on_toggle_pin),
            on_settle: Rc::new(on_settle),
            on_unsettle: Rc::new(on_unsettle),
            on_snooze: Rc::new(on_snooze),
            on_unsnooze: Rc::new(on_unsnooze),
            on_snooze_custom: Rc::new(on_snooze_custom),
            on_toggle_read: Rc::new(on_toggle_read),
            on_move: None,
            on_delete: Rc::new(on_delete),
        }
    }

    pub fn scheduled(mut self, has_automation: bool, has_webhook: bool) -> Self {
        self.has_automation = has_automation;
        self.has_webhook = has_webhook;
        self
    }

    pub fn on_move(mut self, on_move: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>) -> Self {
        self.on_move = on_move;
        self
    }

    pub fn host_badge(mut self, badge: Option<SessionRowMeta>) -> Self {
        self.host_badge = badge;
        self
    }
}

impl RenderOnce for SidebarSessionItem {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let session = &self.session;
        let is_active = self.is_active;
        let on_click = self.on_click;
        let on_open_in_new_window = self.on_open_in_new_window;
        let on_rename = self.on_rename;
        let on_commit_rename = self.on_commit_rename;
        let on_cancel_rename = self.on_cancel_rename;
        let on_toggle_pin = self.on_toggle_pin;
        let on_delete = self.on_delete;
        let on_toggle_read = self.on_toggle_read;
        let pinned = session.pinned_at.is_some();
        let settled = session.settled_at.is_some();
        let snoozed = console_core::is_snoozed(session);

        let loading_state = self.loading_state;
        let is_renaming = self.is_renaming;
        let rename_input = self.rename_input;

        let title_pending = sidebar::title_is_pending(session, loading_state);
        let display_title = if title_pending {
            "Generating title…".to_string()
        } else {
            session.display_title().to_string()
        };
        let drag = WorkspaceDrag::new(
            console_core::WorkspaceTabConfig::Chat {
                session_id: session.id.clone(),
                title: display_title.clone(),
                provider: None,
                project_id: session.project_id.clone(),
                last_active_at_ms: None,
            },
            None,
        );

        let group_name = format!("sidebar-session-{}", session.id);
        // Status colour is information, not decoration. Unread shares the
        // running accent so activity and new messages read as one warm family;
        // needs attention keeps the badge red to mean "this chat wants you".
        let status_id = || ElementId::Name(format!("status-{}", session.id).into());
        // Local run and prompt state outranks the cached server value, which
        // lags until the next list refresh.
        let row_status = sidebar::RowStatus::resolve(
            loading_state,
            &session.row_status,
            console_core::is_snoozed(session),
        );
        let status_indicator = match row_status {
            sidebar::RowStatus::Running => status_slot()
                .id(status_id())
                .tooltip(Tooltip::text("Running"))
                .child(motion::spin(IconName::LoadingDot, 19.0, theme.accent))
                .into_any_element(),
            sidebar::RowStatus::NeedsAttention => status_slot()
                .id(status_id())
                .tooltip(Tooltip::text("Needs attention"))
                .child(app_icon(IconName::Alert, 15.0, theme.badge))
                .into_any_element(),
            sidebar::RowStatus::Unread => status_slot()
                .id(status_id())
                .tooltip(Tooltip::text("Unread"))
                .child(app_icon(IconName::Unread, 15.0, theme.accent))
                .into_any_element(),
            sidebar::RowStatus::Done => status_slot()
                .id(status_id())
                .tooltip(Tooltip::text("Done"))
                .child(app_icon(IconName::Done, 19.0, theme.success))
                .into_any_element(),
            sidebar::RowStatus::Snoozed => status_slot()
                .id(status_id())
                .tooltip(Tooltip::text("Snoozed"))
                .child(app_icon(IconName::Clock, 15.0, theme.text_tertiary))
                .into_any_element(),
            sidebar::RowStatus::Quiet => status_slot()
                .id(status_id())
                .tooltip(Tooltip::text(if settled { "Settled" } else { "Idle" }))
                .child(div().size(px(8.0)).rounded_full().bg(theme.text_tertiary))
                .into_any_element(),
        };

        let title = if let Some(rename_input) = rename_input {
            let on_commit = on_commit_rename.clone();
            let on_cancel = on_cancel_rename.clone();
            div()
                .id(ElementId::Name(
                    format!("session-rename-{}", session.id).into(),
                ))
                .key_context(SESSION_RENAME_PARENT_CONTEXT)
                .h(px(22.0))
                .flex_1()
                .min_w_0()
                .px(px(4.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(theme.accent)
                .bg(theme.inset)
                .flex()
                .items_center()
                .on_action({
                    let on_commit = on_commit.clone();
                    move |_: &CommitSessionRename, window, cx| {
                        (on_commit)(window, cx);
                        cx.stop_propagation();
                    }
                })
                .on_action(move |_: &CancelSessionRename, window, cx| {
                    (on_cancel)(window, cx);
                    cx.stop_propagation();
                })
                .child(rename_input)
                .into_any_element()
        } else {
            title_label(is_active, theme)
                .when(title_pending, |s| {
                    s.italic().text_color(theme.text_tertiary)
                })
                .child(display_title.clone())
                .into_any_element()
        };

        let hover_mgr = window.use_keyed_state(
            ElementId::Name("sidebar-session-hover-mgr".into()),
            cx,
            |_, _| SidebarHoverManager::new(),
        );
        let is_card_active = hover_mgr.read(cx).active_id.as_deref() == Some(&session.id);

        let probe_bounds = window
            .use_keyed_state(
                ElementId::Name(format!("sidebar-row-probe-{}", session.id).into()),
                cx,
                |_, _| Rc::new(Cell::new(None::<Bounds<Pixels>>)),
            )
            .read(cx)
            .clone();

        let host_label = self.host_badge.as_ref().and_then(|m| m.host.as_deref());
        let checkout = session
            .worktree
            .as_ref()
            .filter(|wt| !wt.branch.is_empty())
            .map(|wt| (wt.branch.as_str(), IconName::GitBranch))
            .or_else(|| {
                session
                    .r#box
                    .as_ref()
                    .filter(|b| !b.name.is_empty())
                    .map(|b| (b.name.as_str(), IconName::Box))
            });

        let mut row = row_container(ElementId::Name(session.id.clone().into()), is_active, theme)
            .relative()
            .child(
                canvas(
                    {
                        let probe_bounds = probe_bounds.clone();
                        move |probe: Bounds<Pixels>, _, _| probe_bounds.set(Some(probe))
                    },
                    |_, _, _, _| (),
                )
                .absolute()
                .inset_0(),
            )
            .on_drag(drag, |drag, _, _, cx| {
                cx.new(|_| WorkspaceDragPreview::new(drag.tab.title()))
            })
            .group(group_name)
            // Settled and snoozed chats read as archived: slightly dimmed.
            .when(settled || snoozed, |s| s.opacity(0.7))
            .when(!is_renaming, |element| {
                let session_id = session.id.clone();
                let hover_mgr = hover_mgr.clone();
                let dismiss_mgr = hover_mgr.clone();
                element
                    .on_hover(move |hovered, _, cx| {
                        on_row_hover(&hover_mgr, &session_id, *hovered, cx);
                    })
                    // Capture phase: the context menu stops propagation on
                    // right-click, which would swallow a bubble-phase handler.
                    .capture_any_mouse_down(move |_, _, cx| dismiss_card(&dismiss_mgr, cx))
                    .on_click(move |_, w, cx| {
                        (on_click)(w, cx);
                    })
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_y(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_x(px(ROW_GAP))
                            .child(status_indicator)
                            .child(title)
                            .when(self.has_automation || self.has_webhook, |el| {
                                el.child(scheduled_badge(
                                    ElementId::Name(format!("scheduled-{}", session.id).into()),
                                    self.has_automation,
                                    self.has_webhook,
                                    theme,
                                ))
                            })
                            .when(self.has_draft, |el| {
                                el.child(draft_badge(
                                    ElementId::Name(format!("draft-{}", session.id).into()),
                                    theme,
                                ))
                            }),
                    )
                    .when(host_label.is_some() || checkout.is_some(), |col| {
                        col.child(server_line(host_label, checkout, theme))
                    }),
            );

        if is_card_active
            && !is_renaming
            && let Some(bounds) = probe_bounds.get()
        {
            let hover_mgr_card = hover_mgr;
            let model_name: Option<gpui::SharedString> = None;

            let branch = checkout.map(|(label, _)| label);
            let checkout_icon = checkout
                .as_ref()
                .map(|(_, icon)| *icon)
                .unwrap_or(IconName::GitBranch);
            let is_worktree = checkout.is_some_and(|(_, icon)| icon == IconName::GitBranch);
            let checkout_label = if is_worktree { "Branch" } else { "Box" };

            let (status_label, status_color, status_mark) = match row_status {
                sidebar::RowStatus::Running => ("Running", theme.accent, CardStatusMark::Spinner),
                sidebar::RowStatus::NeedsAttention => (
                    "Needs attention",
                    theme.badge,
                    CardStatusMark::Icon(IconName::Alert),
                ),
                sidebar::RowStatus::Unread => (
                    "Unread",
                    theme.accent,
                    CardStatusMark::Icon(IconName::Unread),
                ),
                sidebar::RowStatus::Snoozed => (
                    "Snoozed",
                    theme.text_tertiary,
                    CardStatusMark::Icon(IconName::Clock),
                ),
                sidebar::RowStatus::Done => {
                    ("Done", theme.success, CardStatusMark::Icon(IconName::Done))
                }
                sidebar::RowStatus::Quiet if settled => {
                    ("Settled", theme.text_tertiary, CardStatusMark::Dot)
                }
                sidebar::RowStatus::Quiet => ("Idle", theme.text_ghost, CardStatusMark::Dot),
            };

            let card = div()
                .id(ElementId::Name(
                    format!("session-card-{}", session.id).into(),
                ))
                .occlude()
                .on_hover(move |hovered, _, cx| {
                    on_card_hover(&hover_mgr_card, *hovered, cx);
                })
                .child(render_session_card_content(
                    &display_title,
                    session.created_at,
                    session.updated_at,
                    model_name.as_deref(),
                    &self.project_name,
                    self.host_badge.as_ref().and_then(|m| m.host.as_deref()),
                    branch,
                    checkout_icon,
                    is_worktree,
                    checkout_label,
                    status_label,
                    status_color,
                    status_mark,
                    &theme,
                ));

            row = row.child(
                deferred(
                    anchored()
                        .position(Point::new(bounds.right() + px(6.0), bounds.top()))
                        .snap_to_window_with_margin(px(8.0))
                        .child(card),
                )
                .with_priority(100),
            );
        }

        if is_renaming {
            let on_commit = on_commit_rename;
            div()
                .w_full()
                .child(row)
                .on_mouse_down_out(move |_, window, cx| {
                    (on_commit)(window, cx);
                })
                .into_any_element()
        } else {
            let on_toggle_pin = on_toggle_pin;
            let toggle_read = sidebar::read_action(session.read_action.as_deref()).map(|action| {
                (action, move |window: &mut Window, cx: &mut App| {
                    (on_toggle_read)(window, cx)
                })
            });
            let menu_id = format!("session-menu-{}", session.id);
            session_context_menu(
                row,
                menu_id,
                &session.id,
                window,
                cx,
                move |window, cx| (on_open_in_new_window)(window, cx),
                move |window, cx| (on_rename)(window, cx),
                move |window, cx| (on_toggle_pin)(window, cx),
                move |window, cx| (self.on_settle)(window, cx),
                move |window, cx| (self.on_unsettle)(window, cx),
                move |until_ms, window, cx| (self.on_snooze)(until_ms, window, cx),
                move |window, cx| (self.on_unsnooze)(window, cx),
                move |window, cx| (self.on_snooze_custom)(window, cx),
                self.on_move,
                move |window, cx| (on_delete)(window, cx),
                toggle_read,
                pinned,
                settled,
                console_core::is_snoozed(session),
            )
        }
    }
}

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
    on_select: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_open_in_new_window: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_rename: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_commit_rename: &Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_cancel_rename: &Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_toggle_pin: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_settle: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_unsettle: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_snooze: &Rc<dyn Fn(String, i64, &mut Window, &mut App) + 'static>,
    on_unsnooze: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_snooze_custom: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_toggle_read: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_move: Option<&Rc<dyn Fn(String, &mut Window, &mut App) + 'static>>,
    on_delete: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    renaming_session_id: Option<&str>,
    rename_input: Option<Entity<ComposerInput>>,
) -> gpui::AnyElement {
    let is_active = selected_id == Some(session.id.as_str());
    let loading_state = sidebar::session_loading_state(&session, running_started_at, is_waiting);
    let project_name = projects
        .iter()
        .find(|project| project.matches_session(&session))
        .map(|project| project.name.clone())
        .unwrap_or_else(|| {
            if session.project_id.is_none()
                || session.cwd.is_empty()
                || session.cwd.contains("/scratch/")
                || session.cwd.contains(r"\scratch\")
            {
                "No Project".to_string()
            } else {
                std::path::Path::new(&session.cwd)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.is_empty() && s.len() < 32)
                    .unwrap_or("No Project")
                    .to_string()
            }
        });
    let session_id = session.id.clone();
    let is_renaming = renaming_session_id == Some(session_id.as_str());
    let on_move = on_move.map(|on_move| {
        let session_id = session_id.clone();
        let on_move = on_move.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| (on_move)(session_id.clone(), window, cx))
            as Rc<dyn Fn(&mut Window, &mut App) + 'static>
    });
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
            move |window, cx| (on_select)(session_id.clone(), window, cx)
        },
        {
            let session_id = session_id.clone();
            let on_open = on_open_in_new_window.clone();
            move |window, cx| (on_open)(session_id.clone(), window, cx)
        },
        {
            let session_id = session_id.clone();
            let on_rename = on_rename.clone();
            move |window, cx| (on_rename)(session_id.clone(), window, cx)
        },
        {
            let on_commit_rename = on_commit_rename.clone();
            move |window, cx| (on_commit_rename)(window, cx)
        },
        {
            let on_cancel_rename = on_cancel_rename.clone();
            move |window, cx| (on_cancel_rename)(window, cx)
        },
        {
            let session_id = session_id.clone();
            let on_toggle_pin = on_toggle_pin.clone();
            move |window, cx| (on_toggle_pin)(session_id.clone(), window, cx)
        },
        {
            let session_id = session_id.clone();
            let on_settle = on_settle.clone();
            move |window, cx| (on_settle)(session_id.clone(), window, cx)
        },
        {
            let session_id = session_id.clone();
            let on_unsettle = on_unsettle.clone();
            move |window, cx| (on_unsettle)(session_id.clone(), window, cx)
        },
        {
            let session_id = session_id.clone();
            let on_snooze = on_snooze.clone();
            move |until_ms, window, cx| (on_snooze)(session_id.clone(), until_ms, window, cx)
        },
        {
            let session_id = session_id.clone();
            let on_unsnooze = on_unsnooze.clone();
            move |window, cx| (on_unsnooze)(session_id.clone(), window, cx)
        },
        {
            let session_id = session_id.clone();
            let on_snooze_custom = on_snooze_custom.clone();
            move |window, cx| (on_snooze_custom)(session_id.clone(), window, cx)
        },
        {
            let session_id = session_id.clone();
            let on_toggle_read = on_toggle_read.clone();
            move |window, cx| (on_toggle_read)(session_id.clone(), window, cx)
        },
        {
            let on_delete = on_delete.clone();
            move |window, cx| (on_delete)(session_id.clone(), window, cx)
        },
    )
    .scheduled(has_automation, has_webhook)
    .on_move(on_move)
    .host_badge(host_badge)
    .into_any_element()
}
