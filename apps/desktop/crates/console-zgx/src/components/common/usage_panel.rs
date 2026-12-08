use super::*;

/// The usage panel: a dropdown showing detailed quota limits for the active
/// provider — one meter bar per limit, with reset times and status colors.
/// `context_tone` / `limit_tone` map to the local [`UsageTone`] helpers.
pub struct UsagePanel {
    pub usage_report: Option<UsageReport>,
    pub context_snapshot: Option<ContextSnapshot>,
    pub is_loading: bool,
}

fn meter_bar(percent: f64, fill_color: Themed<Color>) -> View {
    let fraction = ((percent / 100.0).clamp(0.0, 1.0) as f32).max(0.015);
    row()
        .id("usage-meter-bar")
        .h(3.)
        .w_full()
        .shrink_0()
        .rounded(999.)
        .bg(token("console.overlay_strong"))
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(384. * fraction)
                .rounded(999.)
                .bg(fill_color),
        )
}

impl UsagePanel {
    pub fn new(
        usage_report: Option<UsageReport>,
        context_snapshot: Option<ContextSnapshot>,
        is_loading: bool,
    ) -> Self {
        Self {
            usage_report,
            context_snapshot,
            is_loading,
        }
    }

    pub fn view(&self) -> View {
        let mut panel = column()
            .id("usage-panel")
            .w(320.)
            .p(14.)
            .rounded(10.)
            .border_1()
            .border_color(token("console.border"))
            .bg(token("console.raised"))
            .gap(12.)
            .text_size(12.5);

        // Section 1: context occupancy.
        panel = panel.child(
            row()
                .items_center()
                .justify_between()
                .child(
                    text("Context")
                        .font_weight(600)
                        .text_color(token("console.text")),
                )
                .children(self.context_snapshot.as_ref().map(|snapshot| {
                    text(snapshot.used_vs_window())
                        .shrink_0()
                        .text_size(12.)
                        .text_color(token("console.text_secondary"))
                })),
        );
        if let Some(snapshot) = &self.context_snapshot {
            let percent = snapshot.percent_used.clamp(0.0, 100.0);
            panel = panel.child(meter_bar(
                percent,
                usage_tone_color(context_tone(percent, snapshot.threshold_ratio)),
            ));
        } else {
            panel = panel.child(
                text("Context usage unavailable.")
                    .text_size(12.)
                    .text_color(token("console.text_tertiary")),
            );
        }

        // Divider, then section 2: provider quota limits.
        panel = panel.child(
            column()
                .gap(10.)
                .pt(8.)
                .border_1()
                .border_color(token("console.border"))
                .child(
                    text("Usage Limits")
                        .font_weight(600)
                        .text_color(token("console.text")),
                )
                .children(self.quota_body()),
        );
        panel
    }

    /// Quota section body: loading / empty states or one row per limit.
    fn quota_body(&self) -> Vec<View> {
        if self.is_loading && self.usage_report.is_none() {
            return vec![
                row()
                    .py(12.)
                    .items_center()
                    .justify_center()
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(text("Loading usage data…")),
            ];
        }
        let Some(report) = &self.usage_report else {
            return vec![
                row()
                    .py(12.)
                    .items_center()
                    .justify_center()
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(text("No quota limits reported for this provider.")),
            ];
        };
        if report.limits.is_empty() {
            return vec![
                row()
                    .py(12.)
                    .items_center()
                    .justify_center()
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(text("No active rate limit windows.")),
            ];
        }
        report.limits.iter().map(render_limit_row).collect()
    }
}

fn render_limit_row(limit: &UsageLimit) -> View {
    let percent = resolve_used_percent(limit);
    let status_color = usage_tone_color(limit_tone(limit.status.as_deref().unwrap_or(""), percent));
    let reset_label = limit
        .window
        .as_ref()
        .and_then(|window| window.reset_label.as_ref())
        .cloned();
    let value_label = match limit.amount.as_ref() {
        Some(amount) => format_usage_value(amount.used, amount.limit, &amount.unit, percent),
        None => format!("{percent:.0}%"),
    };
    let mut header = row()
        .items_center()
        .justify_between()
        .gap(8.)
        .child(
            text(limit.label.clone())
                .grow()
                .min_w(0.)
                .truncate()
                .text_color(token("console.text")),
        )
        .child(
            text(value_label)
                .shrink_0()
                .text_size(12.)
                .text_color(token("console.text_secondary")),
        );
    if let Some(reset_label) = reset_label {
        header = header.child(
            text(reset_label)
                .shrink_0()
                .text_size(11.5)
                .text_color(token("console.text_tertiary")),
        );
    }
    column()
        .gap(7.)
        .child(header)
        .child(meter_bar(percent, status_color))
}
