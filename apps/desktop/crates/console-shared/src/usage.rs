//! Quota and context severity rules. The clients map the tone to their own
//! colours; the thresholds and labels live here.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UsageTone {
    #[default]
    Normal,
    Warning,
    Danger,
}

pub fn format_amount(value: f64, unit: &str) -> String {
    match unit {
        "minutes" => {
            let hours = value / 60.0;
            if hours >= 1.0 {
                format!("{hours:.1}h")
            } else {
                format!("{value:.0}m")
            }
        }
        "tokens" => {
            if value >= 1_000_000.0 {
                format!("{:.1}M", value / 1_000_000.0)
            } else if value >= 1_000.0 {
                format!("{:.1}K", value / 1_000.0)
            } else {
                format!("{value:.0}")
            }
        }
        "percent" => format!("{value:.0}%"),
        "requests" => format!("{value:.0}"),
        "usd" => format!("${value:.2}"),
        _ => format!("{value:.0}"),
    }
}

pub fn format_usage_value(
    used: Option<f64>,
    limit: Option<f64>,
    unit: &str,
    percent: f64,
) -> String {
    match (used, limit) {
        (Some(used), Some(limit)) if unit != "percent" => format!(
            "{}/{}",
            format_amount(used, unit),
            format_amount(limit, unit)
        ),
        (Some(used), None) if unit != "percent" => format!("{} used", format_amount(used, unit)),
        _ => format!("{percent:.0}%"),
    }
}

pub fn limit_tone(status: &str, percent: f64) -> UsageTone {
    if percent >= 95.0 || status == "exhausted" {
        UsageTone::Danger
    } else if percent >= 80.0 || status == "warning" {
        UsageTone::Warning
    } else {
        UsageTone::Normal
    }
}

pub fn context_tone(percent: f64, threshold_ratio: f64) -> UsageTone {
    let percent = percent.clamp(0.0, 100.0);
    // An unset threshold must not read as "always over".
    let threshold = if threshold_ratio > 0.0 {
        (threshold_ratio * 100.0).clamp(0.0, 100.0)
    } else {
        90.0
    };
    if percent >= threshold {
        UsageTone::Danger
    } else if percent >= 50.0 {
        UsageTone::Warning
    } else {
        UsageTone::Normal
    }
}

pub fn ring_tone(percent: f64) -> UsageTone {
    if percent >= 95.0 {
        UsageTone::Danger
    } else if percent >= 80.0 {
        UsageTone::Warning
    } else {
        UsageTone::Normal
    }
}
