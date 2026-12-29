use super::kit::{
    button, card, danger_button, empty, error_note, icon_action, icon_button_labelled, note, page,
    row, row_text, section,
};
use crate::primitives::icons::IconName;
use crate::theme::Theme;
use console_core::types::SessionListItem;
use gpui::prelude::FluentBuilder;
use gpui::{App, ElementId, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(IntoElement)]
pub struct DeletedChatsPage {
    pub deleted_sessions: Vec<SessionListItem>,
    pub on_restore: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    /// Where the chats that moved went, by id.
    pub moved_to: HashMap<String, String>,
    pub on_open_moved: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    pub on_permanent_delete: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    /// The server is working through the whole list.
    pub busy: bool,
    pub error: Option<String>,
    pub on_restore_all: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_delete_all: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

impl RenderOnce for DeletedChatsPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let on_restore = self.on_restore.clone();
        let on_open_moved = self.on_open_moved.clone();
        let moved_to = self.moved_to;
        let on_permanent_delete = self.on_permanent_delete.clone();
        let show_actions = !self.deleted_sessions.is_empty() && !self.busy;

        let actions = show_actions.then(|| {
            let restore_all = self.on_restore_all.clone();
            let delete_all = self.on_delete_all.clone();
            div()
                .flex()
                .gap(px(8.0))
                .child(button(
                    &theme,
                    "btn-restore-all",
                    "Restore all",
                    false,
                    move |window, cx| (restore_all)(window, cx),
                ))
                .child(danger_button(
                    &theme,
                    "btn-delete-all",
                    "Delete all",
                    move |window, cx| (delete_all)(window, cx),
                ))
                .into_any_element()
        });
        let count = self.deleted_sessions.len();

        let body = if count == 0 {
            empty(&theme, IconName::TrashBinMinimalistic, "Trash is empty.")
        } else {
            let rows = self
                .deleted_sessions
                .into_iter()
                .enumerate()
                .map(|(index, session)| {
                    let restore_id = session.id.clone();
                    let delete_id = session.id.clone();
                    let on_rest = on_restore.clone();
                    let on_perm = on_permanent_delete.clone();

                    // A chat that never got a generated title keeps the whole
                    // first prompt as its title, so only its first line shows.
                    let title = session
                        .title
                        .lines()
                        .map(str::trim)
                        .find(|line| !line.is_empty())
                        .unwrap_or("Untitled")
                        .to_string();
                    let date = chrono::DateTime::from_timestamp_millis(session.updated_at)
                        .map(|dt| dt.format("%b %d, %Y · %H:%M").to_string())
                        .unwrap_or_default();

                    let open_moved = moved_to.get(&session.id).map(|server| {
                        let open_id = session.id.clone();
                        let on_open = on_open_moved.clone();
                        let open = button(
                            &theme,
                            ElementId::from(format!("btn-open-moved-{}", session.id)),
                            "Open",
                            false,
                            move |window, cx| (on_open)(open_id.clone(), window, cx),
                        );
                        (format!("Moved to {server} · {date}"), open)
                    });
                    let (line, open_moved) =
                        open_moved.map_or((date, None), |(line, open)| (line, Some(open)));

                    row(&theme, index)
                        .child(row_text(&theme, title, line, theme.text_secondary))
                        .children(open_moved)
                        .child(icon_button_labelled(
                            &theme,
                            ElementId::from(format!("btn-restore-{}", session.id)),
                            IconName::Restart,
                            "Restore",
                            false,
                            move |window, cx| (on_rest)(restore_id.clone(), window, cx),
                        ))
                        .child(icon_action(
                            &theme,
                            ElementId::from(format!("btn-perm-delete-{}", session.id)),
                            IconName::TrashBinMinimalistic,
                            theme.danger,
                            move |window, cx| (on_perm)(delete_id.clone(), window, cx),
                        ))
                });
            section(
                &theme,
                if count == 1 {
                    "1 chat".to_string()
                } else {
                    format!("{count} chats")
                },
                None::<gpui::Div>,
                card(&theme).children(rows),
            )
        };

        page(
            &theme,
            "Deleted Chats",
            "Restoring a chat returns it to your sidebar.",
            actions,
        )
        .when(self.busy, |el| {
            el.child(note(
                &theme,
                "The server is working through these chats. You can close this window.",
            ))
        })
        .when_some(self.error, |el, message| {
            el.child(error_note(&theme, message))
        })
        .child(body)
    }
}
