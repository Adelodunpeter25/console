//! Compact "how long ago" labels. `date_text` is supplied by the caller so
//! this stays free of timezone/runtime dependencies.

pub fn format_time_ago(timestamp_ms: i64, now_ms: i64, date_text: &str) -> String {
    let seconds = (now_ms.saturating_sub(timestamp_ms)).max(0) as u64 / 1000;
    match seconds {
        0..=59 => "just now".into(),
        60..=3_599 => format!("{}m ago", seconds / 60),
        3_600..=86_399 => format!("{}h ago", seconds / 3_600),
        86_400..=604_799 => format!("{}d ago", seconds / 86_400),
        _ => date_text.to_owned(),
    }
}
