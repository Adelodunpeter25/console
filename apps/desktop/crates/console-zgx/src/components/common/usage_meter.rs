use super::*;

/// One usage tone; the shared `UsageTone` enum is not a dependency of this
/// crate, so the three tones map to the local color helpers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageTone {
    Normal,
    Warning,
    Danger,
}

pub(crate) fn usage_tone_color(tone: UsageTone) -> Themed<Color> {
    match tone {
        UsageTone::Normal => gauge(),
        UsageTone::Warning => warning(),
        UsageTone::Danger => danger(),
    }
}

pub(crate) fn context_tone(percent: f64, threshold_ratio: f64) -> UsageTone {
    if percent >= threshold_ratio * 100.0 {
        UsageTone::Danger
    } else if percent >= threshold_ratio * 60.0 {
        UsageTone::Warning
    } else {
        UsageTone::Normal
    }
}

pub(crate) fn limit_tone(status: &str, percent: f64) -> UsageTone {
    match status {
        "exhausted" => UsageTone::Danger,
        "warning" => UsageTone::Warning,
        _ => {
            if percent >= 90.0 {
                UsageTone::Danger
            } else if percent >= 70.0 {
                UsageTone::Warning
            } else {
                UsageTone::Normal
            }
        }
    }
}

pub(crate) fn ring_tone(percent: f64) -> UsageTone {
    if percent >= 90.0 {
        UsageTone::Danger
    } else if percent >= 70.0 {
        UsageTone::Warning
    } else {
        UsageTone::Normal
    }
}

pub(crate) fn resolve_used_percent(limit: &UsageLimit) -> f64 {
    let Some(amount) = limit.amount.as_ref() else {
        return 0.0;
    };
    if let Some(percent) = amount.used_percent {
        return percent.clamp(0.0, 100.0);
    }
    if let Some(fraction) = amount.used_fraction {
        return (fraction * 100.0).clamp(0.0, 100.0);
    }
    if let (Some(used), Some(limit_val)) = (amount.used, amount.limit)
        && limit_val > 0.0
    {
        return (used * 100.0 / limit_val).clamp(0.0, 100.0);
    }
    if amount.unit == "percent"
        && let Some(used) = amount.used
    {
        return used.clamp(0.0, 100.0);
    }
    if let Some(remaining_frac) = amount.remaining_fraction {
        return ((1.0 - remaining_frac) * 100.0).clamp(0.0, 100.0);
    }
    0.0
}

/// `format_usage_value` local copy: used/limit with a unit suffix, falling
/// back to a plain percentage.
pub(crate) fn format_usage_value(
    used: Option<f64>,
    limit: Option<f64>,
    unit: &str,
    percent: f64,
) -> String {
    fn number(value: f64, unit: &str) -> String {
        match unit {
            "tokens" if value >= 1_000_000.0 => format!("{:.1}M", value / 1_000_000.0),
            "tokens" if value >= 1_000.0 => format!("{:.0}k", value / 1_000.0),
            "usd" => format!("${value:.2}"),
            "percent" => format!("{value:.0}%"),
            _ => {
                if value.fract() == 0.0 {
                    format!("{value}")
                } else {
                    format!("{value:.1}")
                }
            }
        }
    }
    match (used, limit) {
        (Some(used), Some(limit)) if limit > 0.0 => {
            format!("{} / {}", number(used, unit), number(limit, unit))
        }
        (Some(used), _) => format!("{} used", number(used, unit)),
        _ => format!("{percent:.0}%"),
    }
}

/// The usage meter: a small gauge in the workspace footer showing the active
/// provider's rate-limit occupancy, opening a [`UsagePanel`] popover. The
/// GPUI `ring_chart` primitive has no zgx counterpart, so the gauge renders
/// the occupancy percent as text tinted by the ring tone.
pub struct UsageMeter {
    pub usage_report: Option<UsageReport>,
    pub context_snapshot: Option<ContextSnapshot>,
    pub open: Signal<bool>,
    pub is_loading: bool,
}

impl UsageMeter {
    pub fn new(
        usage_report: Option<UsageReport>,
        context_snapshot: Option<ContextSnapshot>,
        open: Signal<bool>,
        is_loading: bool,
    ) -> Self {
        Self {
            usage_report,
            context_snapshot,
            open,
            is_loading,
        }
    }

    /// The percent the gauge shows: context-window occupancy when known,
    /// falling back to the primary quota limit otherwise.
    pub fn percent(&self) -> Option<f64> {
        self.context_snapshot
            .as_ref()
            .map(|snapshot| snapshot.percent_used.clamp(0.0, 100.0))
            .or_else(|| {
                self.usage_report
                    .as_ref()
                    .and_then(|report| report.limits.first())
                    .map(resolve_used_percent)
            })
    }

    pub fn view(&self) -> View {
        let percent = self.percent();
        let fill_color = percent.map_or_else(
            || token("console.border").into(),
            |p| usage_tone_color(ring_tone(p)),
        );
        let trigger = row()
            .id("usage-meter-button")
            .h(22.)
            .px(6.)
            .rounded(5.)
            .items_center()
            .justify_center()
            .when(self.open.get(), |v| v.bg(token("console.overlay_strong")))
            .hover(|v| v.bg(token("console.overlay")))
            .child(
                text(match percent {
                    Some(percent) => format!("{percent:.0}%"),
                    None => "–".to_string(),
                })
                .text_size(10.)
                .font_weight(600)
                .text_color(fill_color),
            );
        popover("usage-meter", self.open.clone(), trigger).child(
            UsagePanel {
                usage_report: self.usage_report.clone(),
                context_snapshot: self.context_snapshot.clone(),
                is_loading: self.is_loading,
            }
            .view(),
        )
    }
}
