//! The workspace's empty state: shown in a pane's content area when no chat
//! tab is open.

use std::rc::Rc;

use zgx::{
    compose::{View, prelude::*},
    cursor::Cursor,
    theme::token,
};

use crate::icons::{IconName, app_icon};

// ---------------------------------------------------------------------------
// Empty state (GPUI `workspace/empty_state.rs`)
// ---------------------------------------------------------------------------

/// Centered empty state for a pane with no open chat tab: a quiet welcome
/// with a single "New Chat" action to get started.
#[allow(dead_code)]
pub fn empty_chat_state(on_new_chat: impl Fn() + 'static) -> View {
    let on_new_chat = Rc::new(on_new_chat);
    column()
        .id("workspace-empty-state")
        .grow()
        .min_h(0.)
        .w_full()
        .bg(token("console.chat"))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_y(6.)
        .child(
            div()
                .w(44.)
                .h(44.)
                .rounded(12.)
                .bg(token("console.chat"))
                .border(1.)
                .border_color(token("console.border"))
                .flex()
                .items_center()
                .justify_center()
                .child(app_icon(IconName::ChatRoundLine, 24.)),
        )
        .child(
            text("No chat open")
                .mt(14.)
                .text_size(20.)
                .font_weight(500)
                .text_color(token("console.text")),
        )
        .child(
            text("Pick a task from the sidebar or start a new chat to begin.")
                .max_w(360.)
                .text_align(zgx::text_layout::TextAlign::Center)
                .text_size(12.5)
                .line_height(19.)
                .text_wrap(true)
                .text_color(token("console.text_tertiary")),
        )
        .child(
            row()
                .id("empty-state-new-chat")
                .mt(20.)
                .h(34.)
                .px(16.)
                .rounded(8.)
                .bg(token("console.chat"))
                .border(1.)
                .border_color(token("console.border"))
                .gap(8.)
                .items_center()
                .cursor(Cursor::Pointer)
                .hover(|s| s.border_color(token("console.accent")).opacity(0.9))
                .active(|s| s.opacity(0.8))
                .on_click({
                    let on_new_chat = on_new_chat.clone();
                    move || on_new_chat()
                })
                .child(app_icon(IconName::Compose, 14.))
                .child(
                    text("New Chat")
                        .text_size(13.)
                        .font_weight(500)
                        .text_color(token("console.text")),
                ),
        )
}
