//! Ported from GPUI `console-ui/src/run/`: the run panel (project script list
//! with expandable output rows) and the dedicated script log tab. The pure
//! helpers (output cap, shortcut display, status labels) come along so the
//! app layer maps its state onto them the same way.
//!
//! API gaps versus the GPUI original: `LogsViewer` (virtualised, selectable
//! log list with app-owned `ListState`/scrollbar/selection) has no zgx
//! counterpart yet, so expanded output renders as monospace text in a scroll
//! viewport, and the copy affordance is omitted.

use std::rc::Rc;

use zgx::{
    compose::{View, component, prelude::*, scroll},
    scene::Color,
    theme::{Themed, token, tok},
};

use crate::icons::{IconName, app_icon};

/// Pin a token to a colour-typed style value, so `if` branches agree.
fn color_of(value: impl Into<Themed<Color>>) -> Themed<Color> {
    value.into()
}

/// Retained output cap per run, in bytes. The server keeps full logs; the
/// desktop renders a tail so a chatty dev server can't grow memory.
pub const MAX_RUN_OUTPUT_BYTES: usize = 200_000;

/// Drop the head of an overgrown buffer, keeping valid UTF-8 boundaries.
pub fn truncate_run_output_head(output: &mut String) {
    if output.len() > MAX_RUN_OUTPUT_BYTES {
        let mut cut = output.len() - MAX_RUN_OUTPUT_BYTES;
        while !output.is_char_boundary(cut) {
            cut += 1;
        }
        output.drain(..cut);
    }
}

/// Append live stream text, keeping the tail.
pub fn push_run_output(output: &mut String, text: &str) {
    output.push_str(text);
    truncate_run_output_head(output);
}

/// Format a `console.toml` shortcut (`cmd-r`, `cmd-shift-b`) for display
/// (`⌘R`, `⇧⌘B`). Display only — no binding happens in this slice.
#[must_use]
pub fn display_script_shortcut(shortcut: &str) -> String {
    let mut parts: Vec<&str> = shortcut.split('-').collect();
    let key = parts.pop().unwrap_or("").to_uppercase();
    let key = if key.trim().is_empty() {
        "Space".to_string()
    } else {
        key
    };
    let mut prefix = String::new();
    for modifier in ["ctrl", "alt", "opt", "shift", "cmd"] {
        if parts.iter().any(|part| part.eq_ignore_ascii_case(modifier)) {
            prefix.push_str(match modifier {
                "ctrl" => "⌃",
                "alt" | "opt" => "⌥",
                "shift" => "⇧",
                _ => "⌘",
            });
        }
    }
    format!("{prefix}{key}")
}

/// One-line status summary for a script row. Unknown statuses render as
/// "Unknown" rather than failing: the server owns the vocabulary.
#[must_use]
pub fn script_row_status_label(status: Option<&str>, starting: bool) -> &'static str {
    if starting {
        return "Starting…";
    }
    match status {
        None => "Not run yet",
        Some("running") => "Running…",
        Some("succeeded") => "Succeeded",
        Some("failed") => "Failed",
        Some("stopped") => "Stopped",
        Some(_) => "Unknown",
    }
}

fn status_dot_color(status: Option<&str>, starting: bool) -> Themed<Color> {
    if starting {
        return tok::SUCCESS.into();
    }
    match status {
        None => token("console.text_ghost").into(),
        Some("running") => tok::SUCCESS.into(),
        Some("succeeded") => token("console.text_tertiary").into(),
        Some("failed") => tok::DANGER.into(),
        Some("stopped") => tok::WARNING.into(),
        Some(_) => token("console.text_ghost").into(),
    }
}

/// One script row's render model, mapped from app state by the caller.
#[derive(Clone)]
pub struct RunScriptRow {
    pub script_id: String,
    pub label: String,
    pub command: String,
    pub shortcut: Option<String>,
    pub status: Option<String>,
    pub exit_code: Option<i32>,
    pub starting: bool,
    pub output: String,
    pub expanded: bool,
    /// `Some(shortcut)` when another script in the same project claims the
    /// same keystroke — both bindings are blocked at the app layer and the
    /// conflict surfaces here as a warning.
    pub shortcut_conflict: Option<String>,
}

/// Everything [`run_panel`] renders, mapped from app state by the caller.
#[derive(Clone)]
pub struct RunPanel {
    pub has_project: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub source_missing: bool,
    pub rows: Vec<RunScriptRow>,
    pub on_run: Rc<dyn Fn(String)>,
    pub on_stop: Rc<dyn Fn(String)>,
    pub on_open_log: Rc<dyn Fn(String)>,
}

fn empty_state(title: &str, hint: &str) -> View {
    div()
        .grow()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(8.)
        .p(16.)
        .child(app_icon(IconName::Play, 28.))
        .child(
            text(title.to_owned())
                .text_size(13.)
                .font_weight(500)
                .text_color(token("console.text_secondary")),
        )
        .child(
            text(hint.to_owned())
                .text_size(11.5)
                .text_color(token("console.text_tertiary")),
        )
}

/// The run tab panel: project script list with expandable output rows.
#[must_use]
pub fn run_panel(mut panel: RunPanel) -> View {
    component(move |cx| {
        let mut content = div().h_full().w_full().flex().flex_col().min_h(0.);

        if let Some(error) = panel.error.take() {
            content = content.child(
                text(error)
                    .shrink_0()
                    .mx(8.)
                    .mb(0.)
                    .px(10.)
                    .py(8.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(tok::DANGER)
                    .bg(token("console.raised"))
                    .text_size(11.5)
                    .text_color(tok::DANGER),
            );
        }

        if !panel.has_project {
            return content.child(empty_state(
                "No project selected",
                "Select a project to see its run scripts.",
            ));
        }
        if panel.loading && panel.rows.is_empty() {
            return content.child(empty_state(
                "Loading scripts…",
                "Reading console.toml from the project root.",
            ));
        }
        if panel.rows.is_empty() {
            let (title, hint) = if panel.source_missing {
                (
                    "No console.toml",
                    "Define [scripts] in console.toml at the project root to run them here.",
                )
            } else {
                ("No scripts defined", "Add a [scripts.*] table with a label and command.")
            };
            return content.child(empty_state(title, hint));
        }

        let rows_data = std::mem::take(&mut panel.rows);
        let rows = rows_data
            .into_iter()
            .map(|script| run_row(cx, script, &panel))
            .collect::<Vec<_>>();

        content.child(
            scroll(cx.state(0.))
                .grow()
                .min_h(0.)
                .w_full()
                .scrollbar(true)
                .p(8.)
                .flex()
                .flex_col()
                .gap(6.)
                .children_vec(rows)
                .child(div().h(16.).shrink_0()),
        )
    })
}

fn run_row(cx: &mut zgx::compose::Context, script: RunScriptRow, panel: &RunPanel) -> View {
    let script_id = script.script_id.clone();
    let is_running = script.status.as_deref() == Some("running");
    let dot = status_dot_color(script.status.as_deref(), script.starting);
    let mut status_text =
        script_row_status_label(script.status.as_deref(), script.starting).to_string();
    if script
        .status
        .as_ref()
        .is_some_and(|status| status != "running")
        && let Some(code) = script.exit_code
    {
        status_text = format!("{status_text} ({code})");
    }
    let busy = is_running || script.starting;

    let on_open_log = panel.on_open_log.clone();
    let on_toggle = if busy {
        panel.on_stop.clone()
    } else {
        panel.on_run.clone()
    };

    let mut card = div()
        .id(format!("run-row-{script_id}"))
        .shrink_0()
        .flex()
        .flex_col()
        .rounded(6.)
        .border(1.)
        .border_color(token("console.border"))
        .bg(token("console.raised"))
        .child(
            row()
                .h(34.)
                .shrink_0()
                .gap(6.)
                .items_center()
                .pl(4.)
                .pr(8.)
                .child(
                    div()
                        .id(format!("run-expand-{script_id}"))
                        .w(22.)
                        .h(22.)
                        .shrink_0()
                        .rounded(4.)
                        .items_center()
                        .justify_center()
                        .cursor(zgx::cursor::Cursor::Pointer)
                        .text_color(token("console.text_tertiary"))
                        .hover(|s| s.bg(token("console.overlay")))
                        .on_click({
                            let on_open_log = on_open_log.clone();
                            let script_id = script_id.clone();
                            move || (on_open_log)(script_id.clone())
                        })
                        .child(app_icon(IconName::Plus, 12.)),
                )
                .child(div().w(7.).h(7.).shrink_0().rounded(3.5).bg(dot))
                .child(
                    text(script.label.clone())
                        .grow()
                        .min_w(0.)
                        .text_size(12.5)
                        .font_weight(500)
                        .text_color(token("console.text"))
                        .truncate(),
                )
                .child(
                    text(status_text)
                        .shrink_0()
                        .text_size(10.5)
                        .text_color(token("console.text_tertiary")),
                )
                .when_some(script.shortcut.clone(), |el, shortcut| {
                    el.child(
                        text(display_script_shortcut(&shortcut))
                            .shrink_0()
                            .px(5.)
                            .py(1.)
                            .rounded(4.)
                            .border(1.)
                            .border_color(token("console.border"))
                            .bg(token("console.surface"))
                            .text_size(10.5)
                            .font_family(FontFamily::Monospace)
                            .text_color(token("console.text_secondary")),
                    )
                })
                .when_some(script.shortcut_conflict.clone(), |el, _| {
                    el.child(
                        text("⚠ shortcut conflict")
                            .shrink_0()
                            .px(5.)
                            .py(1.)
                            .rounded(4.)
                            .border(1.)
                            .border_color(tok::DANGER)
                            .text_size(10.)
                            .text_color(tok::DANGER),
                    )
                })
                .child(
                    row()
                        .id(format!("run-toggle-{script_id}"))
                        .w(24.)
                        .h(24.)
                        .shrink_0()
                        .rounded(5.)
                        .items_center()
                        .justify_center()
                        .cursor(zgx::cursor::Cursor::Pointer)
                        .tooltip(if busy { "Stop script" } else { "Run script" })
                        .hover(|s| s.bg(token("console.overlay")))
                        .on_click(move || (on_toggle)(script_id.clone()))
                        .text_color(if busy {
                            color_of(tok::DANGER)
                        } else {
                            color_of(token("console.text"))
                        })
                        .child(app_icon(
                            if busy {
                                IconName::StopFilled
                            } else {
                                IconName::Play
                            },
                            12.,
                        )),
                ),
        );

    if script.expanded {
        card = card.child(run_output(cx, script));
    }
    card
}

fn run_output(cx: &mut zgx::compose::Context, row: RunScriptRow) -> View {
    let body = if row.output.is_empty() {
        if row.status.is_none() && !row.starting {
            div()
                .flex()
                .flex_col()
                .gap(4.)
                .child(
                    text(row.command)
                        .text_size(11.)
                        .font_family(FontFamily::Monospace)
                        .text_color(token("console.text_tertiary")),
                )
                .child(
                    text("Not run yet — press play.")
                        .text_size(11.)
                        .text_color(token("console.text_ghost")),
                )
        } else {
            text("(no output yet)")
                .text_size(11.)
                .text_color(token("console.text_ghost"))
        }
    } else {
        scroll(cx.state(0.))
            .max_h(220.)
            .scrollbar(true)
            .text_size(11.)
            .font_family(FontFamily::Monospace)
            .text_color(token("console.text_secondary"))
            .child(row.output)
    };

    div()
        .id(format!("run-output-{}", row.script_id))
        .mx(8.)
        .mb(8.)
        .p(8.)
        .rounded(6.)
        .border(1.)
        .border_color(token("console.border"))
        .bg(token("console.surface"))
        .child(body)
}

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
