//! The shared settings modal shell, as GPUI `modal.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/modal.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use crate::icons::{IconName, app_icon};
use std::rc::Rc;
use zgx::{compose::View, reactive::Signal};

/// The settings modal shell: a centered card with a title bar, close button
/// and a footer slot for the action row. Every settings dialog (server
/// add/edit, pair-a-phone, account rename) renders inside this shell, so a
/// new dialog gets the same chrome instead of hand-rolling its own.
///
/// GPUI's version drew its own backdrop; here [`modal`] supplies the portal
/// and backdrop, so the shell only draws the card. `open` drives the portal;
/// `on_close` still runs so the caller can reset form state.
pub struct Modal {
    pub title: String,
    /// Card width in pixels. Most dialogs read best narrow (360); forms with
    /// several labelled fields go wider (520).
    pub width: f32,
    /// The body between the title bar and the footer.
    pub content: View,
    /// The action row at the card's bottom, built by the caller.
    pub footer: View,
    pub on_close: Rc<dyn Fn()>,
}

impl Modal {
    pub fn view(self, open: &Signal<bool>) -> View {
        let open = open.clone();
        let on_close = self.on_close.clone();
        let title = self.title.clone();
        let width = self.width;
        let content = self.content;
        let footer = self.footer;

        modal(title.clone(), open.clone())
            .w(width)
            .max_h(640.)
            .p(16.)
            .rounded(10.)
            .border(1.)
            .border_color(border_strong())
            .bg(t("console.surface"))
            .gap(12.)
            .items_stretch()
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .child(
                        text(title)
                            .text_size(14.)
                            .font_weight(600)
                            .text_color(t("console.text")),
                    )
                    .child(
                        button()
                            .w(20.)
                            .h(20.)
                            .rounded(5.)
                            .items_center()
                            .justify_center()
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(t("console.overlay")))
                            .on_click(move || {
                                open.set(false);
                                on_close();
                            })
                            .child(
                                row()
                                    .text_color(t("console.text_secondary"))
                                    .child(app_icon(IconName::Close, 14.)),
                            ),
                    ),
            )
            .child(content)
            .child(footer)
    }
}
