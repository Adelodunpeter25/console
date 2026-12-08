//! Panel displayed when a file preview is blocked or failed to load.

use std::rc::Rc;

use zgx::{compose::prelude::*, theme::token};

use super::{canvas, text_color_token};
use crate::icons::{IconName, app_icon};

/// Panel displayed when a file preview is blocked or failed to load. Handlers
/// take no window or app: compose callbacks are plain closures.
pub struct BlockedFilePanel {
    title: String,
    message: String,
    icon: IconName,
    on_retry: Option<Rc<dyn Fn()>>,
}

impl BlockedFilePanel {
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            icon: IconName::File,
            on_retry: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = icon;
        self
    }

    pub fn on_retry(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_retry = Some(Rc::new(handler));
        self
    }

    pub fn view(&self) -> View {
        let title = self.title.clone();
        let message = self.message.clone();
        let icon = self.icon;
        let on_retry = self.on_retry.clone();

        column()
            .id("blocked-file-panel")
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .p(24.)
            .bg(canvas())
            .child(
                column()
                    .max_w(460.)
                    .w_full()
                    .p(24.)
                    .rounded(8.)
                    .bg(token("console.surface"))
                    .items_center()
                    .gap(12.)
                    .child(
                        div()
                            .p(8.)
                            .rounded(999.)
                            .bg(canvas())
                            .child(app_icon(icon, 28.)),
                    )
                    .child(
                        text(title)
                            .text_size(14.)
                            .font_weight(600)
                            .text_color(text_color_token()),
                    )
                    .child(
                        text(message)
                            .text_size(12.)
                            .line_height(18.)
                            .text_wrap(true)
                            .text_color(token("console.text_secondary")),
                    )
                    .children(on_retry.map(|on_retry| {
                        row()
                            .id("blocked-file-retry-btn")
                            .mt(4.)
                            .px(14.)
                            .py(6.)
                            .rounded(6.)
                            .items_center()
                            .text_size(12.)
                            .font_weight(500)
                            .cursor(zgx::cursor::Cursor::Pointer)
                            .hover(|style| style.opacity(0.9))
                            .on_click(move || on_retry())
                            .child("Retry")
                    })),
            )
    }
}
