//! Inline "comment for the AI" card and its composer chip.

use std::{path::Path, rc::Rc};

use zgx::{
    compose::prelude::*,
    reactive::Signal,
    theme::{ColorToken, token},
};

use super::{canvas, text_color_token};
use crate::icons::{IconName, app_icon};

/// Which controls the card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileCommentCardState {
    /// A new range; typing has not been committed yet.
    Draft,
    /// The comment is staged and included in the next message.
    Added,
    /// An already staged comment being changed.
    Editing,
}

/// A compact card anchored under a commented line range. The GPUI card held a
/// `ComposerInput` entity; the compose card takes a `TextValue` signal the
/// host creates, plus plain closures for the actions.
pub struct FileCommentCard {
    id: u64,
    path: String,
    start_line: u32,
    end_line: u32,
    state: FileCommentCardState,
    /// Committed text, shown in the `Added` state.
    text: String,
    input: Signal<zgx::text::TextValue>,
    on_commit: Rc<dyn Fn()>,
    on_cancel: Rc<dyn Fn()>,
    on_edit: Rc<dyn Fn()>,
    on_remove: Rc<dyn Fn()>,
    on_send: Rc<dyn Fn()>,
    /// Attached to the next message; the action then reads "Remove from chat".
    staged: bool,
}

impl FileCommentCard {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u64,
        path: impl Into<String>,
        start_line: u32,
        end_line: u32,
        state: FileCommentCardState,
        text: impl Into<String>,
        input: Signal<zgx::text::TextValue>,
        on_commit: impl Fn() + 'static,
        on_cancel: impl Fn() + 'static,
        on_edit: impl Fn() + 'static,
        on_remove: impl Fn() + 'static,
        on_send: impl Fn() + 'static,
        staged: bool,
    ) -> Self {
        Self {
            id,
            path: path.into(),
            start_line,
            end_line,
            state,
            text: text.into(),
            input,
            on_commit: Rc::new(on_commit),
            on_cancel: Rc::new(on_cancel),
            on_edit: Rc::new(on_edit),
            on_remove: Rc::new(on_remove),
            on_send: Rc::new(on_send),
            staged,
        }
    }

    /// `12-31` for a range, `12` for a single line.
    fn line_label(&self) -> String {
        if self.start_line == self.end_line {
            format!("{}", self.start_line)
        } else {
            format!("{}-{}", self.start_line, self.end_line)
        }
    }

    pub fn view(&self) -> View {
        let basename = Path::new(&self.path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&self.path)
            .to_string();
        let line_label = self.line_label();
        let can_commit = self
            .input
            .with_untracked(|value| !value.to_string().trim().is_empty());

        let header = row()
            .px(11.)
            .pt(8.)
            .pb(6.)
            .items_center()
            .gap(5.)
            .child(app_icon(IconName::File, 12.))
            .child(
                text(basename)
                    .min_w(0.)
                    .truncate()
                    .text_size(12.)
                    .font_weight(500)
                    .text_color(text_color_token()),
            )
            .child(
                text(line_label)
                    .shrink_0()
                    .text_size(11.)
                    .text_color(token("console.text_tertiary")),
            )
            .child(div().grow());

        let body = match self.state {
            FileCommentCardState::Draft | FileCommentCardState::Editing => div()
                .w_full()
                .min_h(50.)
                .max_h(150.)
                .px(11.)
                .pb(6.)
                .child(text_area_value("file comment", self.input.clone())),
            FileCommentCardState::Added => div()
                .px(11.)
                .pb(8.)
                .text_size(12.5)
                .line_height(18.)
                .text_color(token("console.text_secondary"))
                .child(self.text.clone()),
        };

        let footer = match self.state {
            FileCommentCardState::Draft | FileCommentCardState::Editing => {
                let on_cancel = self.on_cancel.clone();
                let on_commit = self.on_commit.clone();
                let editing = self.state == FileCommentCardState::Editing;
                row()
                    .px(9.)
                    .pb(8.)
                    .items_center()
                    .justify_end()
                    .gap(4.)
                    .child(
                        div()
                            .id(format!("file-comment-cancel-{}", self.id))
                            .h(26.)
                            .px(9.)
                            .rounded(6.)
                            .items_center()
                            .hover(|style| style.bg(token("console.overlay")))
                            .on_click({
                                let on_cancel = on_cancel.clone();
                                move || on_cancel()
                            })
                            .child(
                                text("Cancel")
                                    .text_size(12.)
                                    .text_color(token("console.text_secondary")),
                            ),
                    )
                    .child(
                        div()
                            .id(format!("file-comment-commit-{}", self.id))
                            .h(26.)
                            .px(11.)
                            .rounded(6.)
                            .items_center()
                            .when(can_commit, |style| style.bg(text_color_token()))
                            .when(!can_commit, |style| style.opacity(0.4))
                            .on_click(move || {
                                if can_commit {
                                    on_commit()
                                }
                            })
                            .child(
                                text(if editing { "Save" } else { "Add" })
                                    .text_size(12.)
                                    .font_weight(500)
                                    .text_color(if can_commit {
                                        canvas()
                                    } else {
                                        ColorToken(token("console.text_tertiary")).into()
                                    }),
                            ),
                    )
            }
            FileCommentCardState::Added => {
                let on_edit = self.on_edit.clone();
                let on_remove = self.on_remove.clone();
                let on_send = self.on_send.clone();
                let staged = self.staged;
                row()
                    .px(7.)
                    .pb(6.)
                    .items_center()
                    .gap(2.)
                    .child(
                        div()
                            .id(format!("file-comment-edit-{}", self.id))
                            .h(24.)
                            .px(8.)
                            .rounded(6.)
                            .items_center()
                            .hover(|style| style.bg(token("console.overlay")))
                            .on_click(move || on_edit())
                            .child(
                                text("Edit")
                                    .text_size(11.5)
                                    .text_color(token("console.text_secondary")),
                            ),
                    )
                    .child(
                        div()
                            .id(format!("file-comment-remove-{}", self.id))
                            .h(24.)
                            .px(8.)
                            .rounded(6.)
                            .items_center()
                            .hover(|style| style.bg(token("console.overlay")))
                            .on_click(move || on_remove())
                            .child(
                                text("Delete")
                                    .text_size(11.5)
                                    .text_color(token("console.text_tertiary")),
                            ),
                    )
                    .child(div().grow())
                    .child(
                        div()
                            .id(format!("file-comment-send-{}", self.id))
                            .h(24.)
                            .px(8.)
                            .rounded(6.)
                            .items_center()
                            .hover(|style| style.bg(token("console.overlay")))
                            .on_click(move || on_send())
                            .child(
                                text(if staged {
                                    "Remove from chat"
                                } else {
                                    "Send to chat"
                                })
                                .text_size(11.5)
                                .font_weight(500)
                                .text_color(if staged {
                                    ColorToken(token("console.text_secondary")).into()
                                } else {
                                    text_color_token()
                                }),
                            ),
                    )
            }
        };

        column()
            .id(format!("file-comment-card-{}", self.id))
            .w_full()
            .rounded(10.)
            .bg(token("console.raised"))
            .border_1()
            .border_color(token("console.border"))
            .overflow_hidden()
            .child(header)
            .child(body)
            .child(footer)
    }
}
