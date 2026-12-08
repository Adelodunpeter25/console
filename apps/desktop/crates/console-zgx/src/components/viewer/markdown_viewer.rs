//! Markdown preview component for workspace tabs.

use std::rc::Rc;

use zgx::compose::prelude::*;

use super::canvas;
use crate::components::markdown::{Metrics as MarkdownMetrics, render_markdown};

/// Markdown preview for a workspace tab: the shared markdown renderer inside
/// a scroll, centred at reading width. The GPUI original virtualized blocks
/// through a measured list; the compose port renders the document whole (the
/// shared renderer is selectable at the scene level), which is fine for
/// document-sized previews and noted as a gap for huge ones.
pub struct MarkdownViewer {
    path: String,
    markdown: Rc<str>,
}

impl MarkdownViewer {
    pub fn new(path: impl Into<String>, markdown: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            markdown: markdown.into().into(),
        }
    }

    pub fn view(&self) -> View {
        let path = self.path.clone();
        let markdown = self.markdown.clone();

        component(move |cx| {
            let v_offset = cx.state(0.0_f32);
            column()
                .id(format!("md-viewer-{path}"))
                .w_full()
                .h_full()
                .min_h(0.)
                .min_w(0.)
                .bg(canvas())
                .child(
                    scroll(v_offset)
                        .w_full()
                        .h_full()
                        .grow()
                        .min_h(0.)
                        .scrollbar(true)
                        .child(
                            div()
                                .max_w(820.)
                                .w_full()
                                .mx_auto()
                                .px(32.)
                                .pt(24.)
                                .pb(24.)
                                .selectable(true)
                                .child(render_markdown(&markdown, MarkdownMetrics::BODY)),
                        ),
                )
        })
    }
}
