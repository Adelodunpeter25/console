//! Time-related formatting helpers shared across the UI.

/// Normalize a Unix timestamp from seconds, milliseconds, microseconds, or
/// nanoseconds to seconds. The backend commonly uses milliseconds while local
/// optimistic messages use seconds.
pub fn normalize_unix_timestamp(timestamp: i64) -> Option<i64> {
    let magnitude = timestamp.unsigned_abs();
    if magnitude >= 1_000_000_000_000_000_000 {
        timestamp.checked_div(1_000_000_000)
    } else if magnitude >= 1_000_000_000_000_000 {
        timestamp.checked_div(1_000_000)
    } else if magnitude >= 1_000_000_000_000 {
        timestamp.checked_div(1_000)
    } else {
        Some(timestamp)
    }
}

/// Format a message timestamp for its hover footer in the user's local time.
/// Accepts the timestamp units used by both the backend and optimistic UI.
pub fn format_message_time(timestamp: Option<i64>) -> Option<String> {
    let timestamp = normalize_unix_timestamp(timestamp?)?;
    chrono::DateTime::from_timestamp(timestamp, 0).map(|date| {
        date.with_timezone(&chrono::Local)
            .format("%H:%M")
            .to_string()
    })
}

/// Compact live-elapsed label for the transcript's working indicator:
/// "37s", "1m 5s", "1h 2m" — prose-free so it can tick every second beside
/// the pulsing dots.
pub fn format_working_elapsed(seconds: u64) -> String {
    match seconds {
        0..=59 => format!("{}s", seconds),
        60..=3_599 => {
            let minutes = seconds / 60;
            match seconds % 60 {
                0 => format!("{}m", minutes),
                rest => format!("{}m {}s", minutes, rest),
            }
        }
        _ => {
            let hours = seconds / 3_600;
            match (seconds % 3_600) / 60 {
                0 => format!("{}h", hours),
                minutes => format!("{}h {}m", hours, minutes),
            }
        }
    }
}

/// Compact "how long ago" for a git commit, whose date is an RFC 3339 string
/// (`git log --date=iso-strict`) rather than a Unix timestamp. Falls back to the
/// string as sent when it cannot be parsed, so a server that changes format
/// shows something rather than nothing.
pub fn format_commit_time_ago(iso: &str) -> String {
    match chrono::DateTime::parse_from_rfc3339(iso) {
        Ok(dt) => format_time_ago(dt.timestamp()),
        // The date part, not the whole string: "2026-12-04" reads as a date,
        // "2026-12-04T23:04:30+01:00" does not. Matches the mobile formatter.
        Err(_) => iso
            .get(..10)
            .filter(|d| d.len() == 10)
            .unwrap_or(iso)
            .to_string(),
    }
}

/// The commit's own timestamp, in the reader's local time: "12 Aug 2026, 14:03".
/// The relative label answers "how long ago"; this answers "when".
pub fn format_commit_timestamp(iso: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(iso).ok().map(|dt| {
        dt.with_timezone(&chrono::Local)
            .format("%d %b %Y, %H:%M")
            .to_string()
    })
}

/// Compact "how long ago" for the sidebar and other history lists: "just now",
/// "5m ago", "3h ago", "2d ago", and a bare date like "Aug 12" for anything
/// older than a week. The result is a complete phrase — callers use it verbatim.
///
/// Accepts Unix timestamps in **seconds or milliseconds** (the backend sends
/// milliseconds), normalizing to seconds internally.
pub fn format_time_ago(timestamp: i64) -> String {
    let ts = normalize_unix_timestamp(timestamp).unwrap_or(timestamp);
    let now_ms = chrono::Utc::now().timestamp_millis();
    let timestamp_ms = ts.saturating_mul(1000);
    let seconds = (now_ms.saturating_sub(timestamp_ms)).max(0) / 1000;
    // The shared formatter receives the date as text so it needs no timezone
    // dependency; the fallback matches the old "Xd ago" for bad timestamps.
    let date_text = if let Some(dt) = chrono::DateTime::from_timestamp(ts, 0) {
        dt.format("%b %d").to_string()
    } else {
        format!("{}d ago", seconds / 86_400)
    };
    console_shared::time::format_time_ago(timestamp_ms, now_ms, &date_text)
}
