//! Selectable log viewer: one mono row per log line, vertical scroll only.

use std::rc::Rc;

use zgx::{compose::prelude::*, theme::token};

use super::canvas;

/// Estimated row height for the fixed-height list. Rows wrap in the GPUI
/// original; the compose port keeps one line per row and its horizontal
/// scroll to the container, so the estimate is exact here.
pub const ESTIMATED_LOG_ROW_HEIGHT: f32 = 17.0;

/// Selectable log viewer: one mono row per log line, vertical scroll only.
/// The GPUI original reused the transcript's geometry-based selection; the
/// compose port leans on the scene's own selection instead (the rows are
/// selectable text), so long lines are carried over verbatim.
pub struct LogsViewer {
    id: String,
    lines: Rc<[String]>,
}

impl LogsViewer {
    pub fn new(id: impl Into<String>, lines: Rc<[String]>) -> Self {
        Self {
            id: id.into(),
            lines,
        }
    }

    pub fn view(&self) -> View {
        let id = self.id.clone();
        let lines = self.lines.clone();

        component(move |cx| {
            let v_offset = cx.state(0.0_f32);
            let row_lines = lines.clone();
            let row_id = id.clone();
            let list = virtual_list(
                v_offset.clone(),
                ESTIMATED_LOG_ROW_HEIGHT,
                8,
                {
                    let lines = lines.clone();
                    move || lines.len()
                },
                |index| index,
                move |_, index, _| {
                    let line = row_lines.get(index).map(String::as_str).unwrap_or("");
                    let shown = if line.is_empty() { " " } else { line };
                    div()
                        .id(format!("{row_id}-line-{index}"))
                        .w_full()
                        .px(8.)
                        .child(
                            rich_text()
                                .text_wrap(false)
                                .text_size(11.)
                                .line_height(ESTIMATED_LOG_ROW_HEIGHT)
                                .font_family(FontFamily::Monospace)
                                .child(
                                    text_span(shown).text_color(token("console.text_secondary")),
                                ),
                        )
                },
            )
            .w_full();

            column()
                .id(format!("logs-viewer-{id}"))
                .w_full()
                .h_full()
                .min_h(0.)
                .min_w(0.)
                .bg(canvas())
                .selectable(true)
                .child(
                    scroll(v_offset)
                        .w_full()
                        .h_full()
                        .grow()
                        .min_h(0.)
                        .scrollbar(true)
                        .child(list),
                )
        })
    }
}
