//! Dedicated output tab for a project script, ported from
//! `console-ui/src/run/script_log_tab.rs`.

use zgx::{
    compose::{View, component, prelude::*, scroll},
    theme::token,
};

/// Dedicated output tab for a project script.
#[must_use]
pub fn script_log_tab(label: String, command: String, output: String) -> View {
    component(move |cx| {
        let mut header = label;
        if !command.is_empty() {
            header = format!("{header} — {command}");
        }
        div()
            .h_full()
            .w_full()
            .flex()
            .flex_col()
            .bg(token("console.canvas"))
            .child(
                text(header)
                    .shrink_0()
                    .px(12.)
                    .pt(8.)
                    .text_size(11.)
                    .font_family(FontFamily::Monospace)
                    .text_color(token("console.text_tertiary")),
            )
            .child(
                scroll(cx.state(0.))
                    .grow()
                    .min_h(0.)
                    .scrollbar(true)
                    .px(12.)
                    .pb(10.)
                    .font_family(FontFamily::Monospace)
                    .text_size(11.)
                    .text_color(token("console.text_tertiary"))
                    .child(if output.is_empty() {
                        div().child("(no output yet)")
                    } else {
                        div().child(text(output.clone()).text_wrap(false))
                    }),
            )
    })
}
