//! Ported from GPUI `console-ui/src/chat/thinking_block.rs`: the collapsible
//! reasoning section. The caller owns the disclosure state so it survives
//! transcript virtualization.

use std::rc::Rc;

use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::markdown_helpers::render_markdown_text;
use super::{OVERLAY, TEXT_GHOST, TEXT_SECONDARY};

fn thinking_preview(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        if out.len() >= 160 {
            break;
        }
    }
    out
}

/// A collapsible assistant reasoning section. The caller owns the disclosure
/// state so it survives transcript virtualization; this component renders the
/// stable header/content pair and reports the requested expanded state.
pub struct ThinkingBlock {
    id: String,
    text: String,
    collapsed: bool,
    is_streaming: bool,
    on_toggle: Option<Rc<dyn Fn(bool)>>,
}

impl ThinkingBlock {
    pub fn new(id: impl Into<String>, text: impl Into<String>, collapsed: bool) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            collapsed,
            is_streaming: false,
            on_toggle: None,
        }
    }

    pub fn streaming(mut self, streaming: bool) -> Self {
        self.is_streaming = streaming;
        self
    }

    pub fn on_toggle(mut self, handler: impl Fn(bool) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    pub fn view(self) -> View {
        let collapsed = self.collapsed;
        let on_toggle = self.on_toggle.clone();
        let chevron = if collapsed {
            IconName::ChevronRight
        } else {
            IconName::ChevronUp
        };

        let mut header = row()
            .id(format!("thinking-header-{}", self.id))
            .w_full()
            .min_h(18.)
            .gap(6.)
            .px(2.)
            .py(3.)
            .hover(|style| style.bg(token(OVERLAY)))
            .on_click(move || {
                if let Some(on_toggle) = &on_toggle {
                    on_toggle(collapsed);
                }
            })
            .child(app_icon(chevron, 12.))
            .child(
                text(if self.is_streaming {
                    "Thinking"
                } else {
                    "Thought"
                })
                .shrink_0()
                .text_size(12.)
                .font_weight(500)
                .text_color(token(TEXT_SECONDARY)),
            );

        if collapsed {
            let preview = thinking_preview(&self.text);
            if !preview.is_empty() {
                header = header.child(
                    text(preview)
                        .grow()
                        .min_w(0.)
                        .truncate()
                        .text_size(12.)
                        .text_color(token(TEXT_GHOST)),
                );
            }
        }

        let mut block = column()
            .id(format!("thinking-{}", self.id))
            .w_full()
            .gap(4.)
            .child(header);
        if !collapsed {
            block = block.child(
                div()
                    .pl(18.)
                    .w_full()
                    .min_w(0.)
                    .child(render_markdown_text(&self.text, self.is_streaming)),
            );
        }
        block
    }
}
