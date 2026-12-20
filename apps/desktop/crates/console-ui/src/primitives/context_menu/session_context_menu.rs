//! Context-menu presentation for sidebar sessions and drafts.
//!
//! Built on the app's own [`context_menu`] surface rather than a component
//! library, so the sidebar menus share the composer menu's card, row metrics,
//! palette and keyboard handling.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClipboardItem, ElementId, InteractiveElement, IntoElement, ParentElement,
    Styled, Window,
};
use chrono::TimeZone as _;

use crate::layout::sidebar::session_item::{
    DELETE_SHORTCUT_LABEL, PIN_SHORTCUT_LABEL, SETTLE_SHORTCUT_LABEL,
};
use crate::primitives::IconName;
use crate::primitives::menu::{ContextMenuHandle, MenuItem, context_menu};

/// The menu's open/closed state, kept across frames for as long as the row it
/// belongs to keeps rendering.
fn menu_handle(id: &ElementId, window: &mut Window, cx: &mut App) -> ContextMenuHandle {
    window
        .use_keyed_state(id.clone(), cx, |_, cx| ContextMenuHandle::new(cx))
        .read(cx)
        .clone()
}

/// The read-state entry a session row offers, which depends on the chat.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadAction {
    /// The chat is unread: clear the dot.
    MarkRead,
    /// The chat is read and idle: bring the dot back.
    MarkUnread,
}

/// Attach the session context menu to a sidebar session row.
///
/// The row owns the session-specific callbacks; this component only owns the
/// presentation and action ordering, so it can remain independent of the app
/// state and backend client. `id` must be unique per row.
#[allow(clippy::too_many_arguments)]
pub fn session_context_menu<E>(
    element: E,
    id: impl Into<ElementId>,
    session_id: &str,
    window: &mut Window,
    cx: &mut App,
    on_open_in_new_window: impl Fn(&mut Window, &mut App) + 'static,
    on_rename: impl Fn(&mut Window, &mut App) + 'static,
    on_toggle_pin: impl Fn(&mut Window, &mut App) + 'static,
    on_settle: impl Fn(&mut Window, &mut App) + 'static,
    on_unsettle: impl Fn(&mut Window, &mut App) + 'static,
    on_snooze: impl Fn(i64, &mut Window, &mut App) + 'static,
    on_unsnooze: impl Fn(&mut Window, &mut App) + 'static,
    on_snooze_custom: impl Fn(&mut Window, &mut App) + 'static,
    on_delete: impl Fn(&mut Window, &mut App) + 'static,
    // None hides the entry; the action decides its label and icon.
    read_action: Option<(ReadAction, impl Fn(&mut Window, &mut App) + 'static)>,
    pinned: bool,
    settled: bool,
    snoozed: bool,
    running: bool,
) -> AnyElement
where
    E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
    let id: ElementId = id.into();
    let session_id = session_id.to_owned();
    let handle = menu_handle(&id, window, cx);
    let on_open_in_new_window = Rc::new(on_open_in_new_window);
    let on_rename = Rc::new(on_rename);
    let on_toggle_pin = Rc::new(on_toggle_pin);
    let on_settle = Rc::new(on_settle);
    let on_unsettle = Rc::new(on_unsettle);
    let on_snooze: Rc<dyn Fn(i64, &mut Window, &mut App) + 'static> = Rc::new(on_snooze);
    let on_unsnooze = Rc::new(on_unsnooze);
    let on_snooze_custom: Rc<dyn Fn(&mut Window, &mut App) + 'static> = Rc::new(on_snooze_custom);
    let on_delete = Rc::new(on_delete);
    let read_action = read_action.map(|(action, handler)| (action, Rc::new(handler)));

    context_menu(element, id, &handle, move |_| {
        let pin_label = if pinned { "Unpin" } else { "Pin" };
        let (settle_label, settle_icon) = if settled {
            ("Move to Active", IconName::ArrowUp)
        } else {
            ("Settle", IconName::Check)
        };
        let on_open_in_new_window = on_open_in_new_window.clone();
        let on_rename = on_rename.clone();
        let on_toggle_pin = on_toggle_pin.clone();
        let on_settle = on_settle.clone();
        let on_unsettle = on_unsettle.clone();
        let on_snooze = on_snooze.clone();
        let on_unsnooze = on_unsnooze.clone();
        let on_snooze_custom = on_snooze_custom.clone();
        let on_delete = on_delete.clone();
        let read_item = read_action.clone().map(|(action, handler)| {
            let (label, icon) = match action {
                ReadAction::MarkRead => ("Mark as read", IconName::Eye),
                ReadAction::MarkUnread => ("Mark as unread", IconName::MailUnread),
            };
            MenuItem::new(label, move |window, cx| handler(window, cx)).icon(icon.path())
        });
        let mut items = vec![
            MenuItem::new("Open in New Window", move |window, cx| {
                on_open_in_new_window(window, cx)
            })
            .icon(IconName::OpenInWindow.path()),
            MenuItem::Separator,
        ];
        items.extend(read_item);
        items.extend([
            MenuItem::new(pin_label, move |window, cx| on_toggle_pin(window, cx))
                .icon(IconName::Pin.path())
                .shortcut(PIN_SHORTCUT_LABEL),
            MenuItem::new("Rename", move |window, cx| on_rename(window, cx))
                .icon(IconName::Pencil.path()),
            {
                let id_for_copy = session_id.clone();
                MenuItem::new("Copy Session ID", move |_, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(id_for_copy.clone()))
                })
            }
            .icon(IconName::Copy.path()),
            MenuItem::new(settle_label, move |window, cx| {
                if settled {
                    on_unsettle(window, cx)
                } else {
                    on_settle(window, cx)
                }
            })
            .icon(settle_icon.path())
            .shortcut(SETTLE_SHORTCUT_LABEL),
            MenuItem::new("Delete", move |window, cx| on_delete(window, cx))
                .icon(IconName::TrashBinMinimalistic.path())
                .shortcut(DELETE_SHORTCUT_LABEL)
                .destructive(true),
        ]);
        if snoozed {
            let on_unsnooze = on_unsnooze.clone();
            items.push(
                MenuItem::new("Unsnooze", move |window, cx| on_unsnooze(window, cx))
                    .icon(IconName::Clock.path()),
            );
        } else if !settled {
            let on_snooze = on_snooze.clone();
            let on_snooze_custom = on_snooze_custom.clone();
            items.push(
                MenuItem::submenu("Snooze for", move |handle, window, cx| {
                    snooze_panel(handle, &on_snooze, &on_snooze_custom, running, window, cx)
                })
                .icon(IconName::Clock.path()),
            );
        }
        items.push(MenuItem::Separator);
        items
    })
}

/// Snooze presets as absolute epoch-millis deadlines. "Tomorrow" is 9am
/// local tomorrow (the usual snooze-app meaning), not now + 24h.
pub fn snooze_preset(label: &str) -> Option<i64> {
    use chrono::TimeZone as _;
    let now = chrono::Utc::now();
    match label {
        "30 minutes" => Some((now + chrono::Duration::minutes(30)).timestamp_millis()),
        "1 hour" => Some((now + chrono::Duration::hours(1)).timestamp_millis()),
        "3 hours" => Some((now + chrono::Duration::hours(3)).timestamp_millis()),
        "Tomorrow" => {
            let local = now.with_timezone(&chrono::Local);
            let tomorrow = local.date_naive().succ_opt()?;
            let naive = tomorrow.and_hms_opt(9, 0, 0)?;
            chrono::Local.from_local_datetime(&naive).single().map(|dt| dt.timestamp_millis())
        }
        _ => None,
    }
}

fn snooze_panel(
    handle: &ContextMenuHandle,
    on_snooze: &Rc<dyn Fn(i64, &mut Window, &mut App) + 'static>,
    on_snooze_custom: &Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    running: bool,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    use gpui::{InteractiveElement as _, MouseButton, ParentElement as _, Styled as _};
    use crate::theme::Theme;
    let theme = Theme::current(_cx);
    let mut card = gpui::div()
        .w(gpui::px(200.0))
        .py(gpui::px(4.0))
        .rounded(gpui::px(10.0))
        .bg(theme.menu)
        .border_1()
        .border_color(theme.border_strong)
        .shadow_lg()
        .flex()
        .flex_col();
    let mut row = |id: &'static str, label: &'static str, disabled: bool, pick: Rc<dyn Fn(&mut Window, &mut App) + 'static>| {
        let handle = handle.clone();
        let el = gpui::div()
            .id(id)
            .mx(gpui::px(4.0))
            .px(gpui::px(8.0))
            .min_h(gpui::px(30.0))
            .rounded(gpui::px(7.0))
            .flex()
            .items_center()
            .text_size(gpui::px(13.0))
            .text_color(if disabled { theme.text_ghost } else { theme.text })
            .child(label);
        if disabled {
            el.into_any_element()
        } else {
            el.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                handle.close(window, cx);
                pick(window, cx);
                window.refresh();
                cx.stop_propagation();
            })
            .into_any_element()
        }
    };
    for (i, label) in ["30 minutes", "1 hour", "3 hours", "Tomorrow"].iter().enumerate() {
        let label = *label;
        let on_snooze = on_snooze.clone();
        let pick: Rc<dyn Fn(&mut Window, &mut App) + 'static> = Rc::new(move |window, cx| {
            if let Some(until) = snooze_preset(label) { on_snooze(until, window, cx); }
        });
        card = card.child(row(Box::leak(format!("snooze-preset-{i}").into_boxed_str()) as &'static str, label, running, pick));
    }
    let custom: Rc<dyn Fn(&mut Window, &mut App) + 'static> = Rc::new({
        let on_snooze_custom = on_snooze_custom.clone();
        move |window, cx| on_snooze_custom(window, cx)
    });
    card = card.child(row("snooze-custom", "Custom…", running, custom));
    card.into_any_element()
}