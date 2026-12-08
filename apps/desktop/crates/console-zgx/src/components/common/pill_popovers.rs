use super::*;

/// Shared chrome for the pill popovers: the card's width, radius, and header
/// row with an icon-labelled title on the left and a counter on the right.
pub fn pill_popover_card(
    id: &str,
    icon: IconName,
    title: &str,
    counter: String,
    rows: Vec<View>,
) -> View {
    column()
        .id(id)
        .w(300.)
        .max_h(340.)
        .rounded(12.)
        .bg(token("console.raised"))
        .border(1.)
        .border_color(token("console.border"))
        .overflow_hidden()
        .child(
            row()
                .items_center()
                .justify_between()
                .px(11.)
                .py(8.)
                .border(1.)
                .border_color(token("console.border"))
                .child(
                    row()
                        .items_center()
                        .gap(6.)
                        .child(app_icon(icon, 12.))
                        .child(
                            text(title)
                                .text_size(10.5)
                                .font_weight(700)
                                .text_color(token("console.text_secondary")),
                        ),
                )
                .child(
                    text(counter)
                        .text_size(10.5)
                        .font_weight(500)
                        .text_color(token("console.text_tertiary")),
                ),
        )
        .child(
            column()
                .id(format!("{id}-scroll"))
                .max_h(300.)
                .overflow_y_visible()
                .p(5.)
                .gap(1.)
                .children(rows),
        )
}

/// The subagents popover: one truncated human-readable title per subagent,
/// its icon lit while the subagent is still running.
pub fn subagents_popover(items: Vec<(String, bool)>) -> View {
    let rows = items
        .into_iter()
        .enumerate()
        .map(|(index, (label, running))| {
            row()
                .id(format!("composer-subagent-row-{index}"))
                .w_full()
                .min_w(0.)
                .items_center()
                .gap(8.)
                .rounded(6.)
                .px(6.)
                .py(6.)
                .hover(|style| style.bg(token("console.overlay")))
                .text_color(if running {
                    token("console.accent")
                } else {
                    token("console.text_tertiary")
                })
                .child(app_icon(IconName::Bot, 13.))
                .child(
                    text(label)
                        .grow()
                        .min_w(0.)
                        .truncate()
                        .text_size(12.5)
                        .text_color(token("console.text")),
                )
        })
        .collect();
    pill_popover_card(
        "composer-subagents-popover",
        IconName::Bot,
        "SUBAGENTS",
        String::new(),
        rows,
    )
}

/// The shells popover: one truncated command per running shell with a stop
/// button on the right.
pub fn shells_popover(shells: Vec<(String, String)>, on_stop: StringAction) -> View {
    let rows = shells
        .into_iter()
        .enumerate()
        .map(|(index, (id, command))| {
            let stop = on_stop.clone();
            row()
                .id(format!("composer-shell-row-{index}"))
                .w_full()
                .min_w(0.)
                .items_center()
                .gap(8.)
                .rounded(6.)
                .px(6.)
                .py(6.)
                .hover(|style| style.bg(token("console.overlay")))
                .child(app_icon(IconName::Terminal, 13.))
                .child(
                    text(command)
                        .grow()
                        .min_w(0.)
                        .truncate()
                        .text_size(12.5)
                        .text_color(token("console.text")),
                )
                .child(
                    row()
                        .id(format!("composer-shell-stop-{index}"))
                        .w(24.)
                        .h(24.)
                        .shrink_0()
                        .rounded(12.)
                        .items_center()
                        .justify_center()
                        .bg(tinted(danger_rgb(), 0.16))
                        .hover(|style| style.bg(tinted(danger_rgb(), 0.28)))
                        .on_click(move || stop(id.clone()))
                        .text_color(danger())
                        .child(app_icon(IconName::Stop, 11.)),
                )
        })
        .collect();
    pill_popover_card(
        "composer-shells-popover",
        IconName::Terminal,
        "SHELLS",
        String::new(),
        rows,
    )
}

/// The automations & webhooks popover: lists active/paused schedules and
/// webhook subscriptions for the session with pause/resume and delete actions.
/// Rows arrive pre-shaped: `(id, title, subtitle, paused, is_error)`.
pub fn automations_popover(
    rows_data: Vec<(String, String, String, bool, bool)>,
    on_toggle: StringAction,
    on_delete: StringAction,
) -> View {
    let rows = rows_data
        .into_iter()
        .enumerate()
        .map(|(index, (id, title, subtitle, paused, is_error))| {
            let toggle = on_toggle.clone();
            let delete = on_delete.clone();
            row()
                .id(format!("composer-automation-row-{index}"))
                .w_full()
                .min_w(0.)
                .items_center()
                .gap(8.)
                .rounded(6.)
                .px(6.)
                .py(6.)
                .hover(|style| style.bg(token("console.overlay")))
                .child(
                    row()
                        .text_color(if is_error {
                            danger()
                        } else if paused {
                            token("console.text_tertiary").into()
                        } else {
                            token("console.accent").into()
                        })
                        .child(app_icon(IconName::Calendar, 13.)),
                )
                .child(
                    column()
                        .grow()
                        .min_w(0.)
                        .child(
                            text(title)
                                .truncate()
                                .text_size(12.5)
                                .text_color(token("console.text")),
                        )
                        .child(
                            text(subtitle)
                                .truncate()
                                .text_size(10.5)
                                .text_color(token("console.text_tertiary")),
                        ),
                )
                .child(
                    row()
                        .id(format!("composer-automation-toggle-{index}"))
                        .w(24.)
                        .h(24.)
                        .shrink_0()
                        .rounded(12.)
                        .items_center()
                        .justify_center()
                        .bg(token("console.overlay"))
                        .hover(|style| style.bg(token("console.overlay_strong")))
                        .on_click({
                            let id = id.clone();
                            move || toggle(id.clone())
                        })
                        .text_color(token("console.text_secondary"))
                        .child(app_icon(
                            if paused {
                                IconName::Play
                            } else {
                                IconName::Pause
                            },
                            11.,
                        )),
                )
                .child(
                    row()
                        .id(format!("composer-automation-delete-{index}"))
                        .w(24.)
                        .h(24.)
                        .shrink_0()
                        .rounded(12.)
                        .items_center()
                        .justify_center()
                        .bg(tinted(danger_rgb(), 0.16))
                        .hover(|style| style.bg(tinted(danger_rgb(), 0.28)))
                        .on_click({
                            let id = id.clone();
                            move || delete(id.clone())
                        })
                        .text_color(danger())
                        .child(app_icon(IconName::Close, 11.)),
                )
        })
        .collect();
    pill_popover_card(
        "composer-automations-popover",
        IconName::Calendar,
        "AUTOMATIONS & WEBHOOKS",
        String::new(),
        rows,
    )
}
