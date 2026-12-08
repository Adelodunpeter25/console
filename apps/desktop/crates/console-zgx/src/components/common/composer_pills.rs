use super::*;

/// Every pill in the row, status and suggestion alike, is this tall so they
/// read as one set and match the 31px scroll controls.
const PILL_HEIGHT: f32 = 31.0;
/// A suggestion chip truncates at this width; hovering it floats an identical
/// chip over it that extends to the right in the GPUI original. The zgx port
/// has no per-node bounds observation to anchor that overlay, so the chip
/// keeps its collapsed width and a `title` tooltip carries the full text.
const SUGGESTION_COLLAPSED_WIDTH: f32 = 260.0;

/// Change totals the changed-files pill summarises.
#[derive(Clone, Copy, Debug, Default)]
pub struct ChangesSummary {
    pub files: usize,
    pub additions: usize,
    pub deletions: usize,
}

/// Follow-up prompts that fill the rest of the row and scroll sideways.
pub struct SuggestionsPill {
    pub items: Vec<String>,
    pub on_pick: StringAction,
    pub on_edit: StringAction,
}

/// The session's subagents.
pub struct SubagentsPill {
    pub running: bool,
    pub items: Vec<(String, bool)>,
}

/// One running detached shell in the shells popover.
pub struct ShellEntry {
    pub id: String,
    pub command: String,
}

/// The session's running shells and the stop action.
pub struct ShellsPill {
    pub shells: Vec<ShellEntry>,
    pub on_stop: StringAction,
}

/// The session's active automations and webhook subscriptions, shaped for the
/// popover: `(id, title, subtitle, paused, is_error)`.
pub struct AutomationsPill {
    pub automations: Vec<(String, String, String, bool, bool)>,
    pub on_toggle: StringAction,
    pub on_delete: StringAction,
}

/// The pills row, or `None` when the session has nothing to summarise. One
/// sideways scroller holds every pill, so a narrow pane scrolls instead of
/// cutting anything off. The GPUI version opened popovers through handles;
/// here each pill row gets an `on_click` the caller wires to its own overlay.
pub fn composer_pills(
    key: &str,
    subagents: Option<SubagentsPill>,
    shells: Option<ShellsPill>,
    automations: Option<AutomationsPill>,
    changes: Option<(ChangesSummary, Action)>,
    suggestions: Option<SuggestionsPill>,
) -> Option<View> {
    if subagents.is_none()
        && shells.is_none()
        && automations.is_none()
        && changes.is_none()
        && suggestions.is_none()
    {
        return None;
    }

    let mut pills = row()
        .id(format!("{key}-scroll"))
        .w_full()
        .items_center()
        .gap(8.)
        .overflow_x_visible();

    if let Some((summary, on_changes)) = changes {
        pills = pills.child(changes_pill(
            format!("{key}-changes"),
            summary,
            Some(on_changes),
        ));
    }

    if let Some(subagents) = subagents {
        pills = pills.child(pill(
            format!("{key}-subagents"),
            IconName::Bot,
            format!(
                "{} {}",
                subagents.items.len(),
                if subagents.items.len() == 1 {
                    "subagent"
                } else {
                    "subagents"
                }
            ),
            subagents.running,
            None,
        ));
    }
    if let Some(shells) = shells {
        let count = shells.shells.len();
        pills = pills.child(pill(
            format!("{key}-shells"),
            IconName::Terminal,
            format!("{count} {}", if count == 1 { "shell" } else { "shells" }),
            true,
            None,
        ));
    }

    if let Some(automations) = automations {
        let auto_count = automations.automations.len();
        let label = match auto_count {
            0 => "0 schedules".to_string(),
            1 => "1 schedule".to_string(),
            n => format!("{n} schedules"),
        };
        let active = automations
            .automations
            .iter()
            .any(|(_, _, _, paused, _)| !paused);
        pills = pills.child(pill(
            format!("{key}-automations"),
            IconName::Calendar,
            label,
            active,
            None,
        ));
    }

    if let Some(suggestions) = suggestions {
        let on_pick = suggestions.on_pick;
        pills = pills.children(
            suggestions
                .items
                .into_iter()
                .enumerate()
                .map(|(index, text)| {
                    suggestion_pill(format!("{key}-suggestion-{index}"), text, on_pick.clone())
                }),
        );
    }

    // Same vertical alignment as the transcript's jump / scroll-to-bottom
    // pill (31px tall, 10px up), centred on the transcript column; the
    // transcript's own pill floats bottom right, so pills keep a 96px
    // right inset to stay clear of it.
    Some(
        row()
            .id(format!("{key}-row"))
            .left(0.)
            .bottom(10.)
            .h(31.)
            .w_full()
            .px(20.)
            .items_center()
            .justify_center()
            .child(
                row()
                    .grow()
                    .max_w(768.)
                    .h(31.)
                    .items_center()
                    .pr(96.)
                    .overflow_hidden()
                    .child(pills),
            ),
    )
}

/// The changed-files pill: the compact `+N -N` totals. The file count is in
/// the tooltip. Clicking opens the changes review for the session. The GPUI
/// version painted a ring chart; the shared icon set has no ring primitive,
/// so the pill keeps the numeric totals.
fn changes_pill(id: String, summary: ChangesSummary, on_click: Option<Action>) -> View {
    let tooltip = format!(
        "{} file{} changed, +{} -{}",
        summary.files,
        if summary.files == 1 { "" } else { "s" },
        summary.additions,
        summary.deletions
    );
    let mut pill = row()
        .id(id)
        .shrink_0()
        .items_center()
        .gap(7.)
        .h(PILL_HEIGHT)
        .pl(9.)
        .pr(11.)
        .rounded(15.)
        .bg(token("console.raised"))
        .tooltip(tooltip);
    if let Some(on_click) = on_click {
        pill = pill
            .hover(|style| style.bg(token("console.overlay_strong")))
            .on_click(move || on_click());
    }
    if summary.additions > 0 {
        pill = pill.child(
            text(format!("+{}", summary.additions))
                .text_size(12.5)
                .font_weight(600)
                .text_color(token("console.success")),
        );
    }
    if summary.deletions > 0 {
        pill = pill.child(
            text(format!("-{}", summary.deletions))
                .text_size(12.5)
                .font_weight(600)
                .text_color(danger()),
        );
    }
    pill
}

fn pill(
    id: String,
    icon: IconName,
    label: String,
    running: bool,
    on_click: Option<Action>,
) -> View {
    let mut pill = row()
        .id(id)
        .shrink_0()
        .items_center()
        .gap(6.)
        .h(PILL_HEIGHT)
        .px(10.)
        .rounded(15.)
        .bg(token("console.raised"))
        .text_color(if running {
            token("console.accent")
        } else {
            token("console.text_tertiary")
        });
    if let Some(on_click) = on_click {
        pill = pill
            .hover(|style| style.bg(token("console.overlay_strong")))
            .on_click(move || on_click());
    }
    pill.child(app_icon(icon, 13.)).child(
        text(label)
            .text_size(12.)
            .font_weight(500)
            .text_color(token("console.text_secondary")),
    )
}

/// One follow-up chip: the pill shape of the status row, with an accent send
/// button so it reads as clickable rather than informational.
fn suggestion_pill(id: String, text_value: String, on_pick: StringAction) -> View {
    let picked = text_value.clone();
    row()
        .id(id)
        .shrink_0()
        .max_w(SUGGESTION_COLLAPSED_WIDTH)
        .items_center()
        .gap(7.)
        .h(PILL_HEIGHT)
        .pl(4.)
        .pr(10.)
        .rounded(15.)
        .bg(token("console.raised"))
        .hover(|style| style.bg(token("console.overlay_strong")))
        .on_click(move || on_pick(picked.clone()))
        .tooltip(text_value.clone())
        .child(
            row()
                .shrink_0()
                .w(20.)
                .h(20.)
                .rounded(10.)
                .bg(gauge())
                .items_center()
                .justify_center()
                .text_color(on_inverse())
                .child(app_icon(IconName::ArrowUp, 12.)),
        )
        .child(
            text(text_value)
                .min_w(0.)
                .text_size(12.)
                .font_weight(500)
                .truncate()
                .text_color(token("console.text_secondary")),
        )
}
