//! Event-bus policy both clients must agree on.
//!
//! Transport, timers, lifecycle and UI stay per platform; only the decisions
//! that would otherwise drift live here. Nothing takes a clock — callers pass
//! elapsed time — so this stays pure and is callable over JNI.

/// How long a server may stay unreachable, with repeated failures, before it
/// is reported offline. A single timeout is not proof the server is down.
pub const RECONNECT_GRACE_MS: u64 = 50_000;

/// Failed attempts needed before the grace window can confirm an outage.
pub const RECONNECT_MIN_FAILURES: u32 = 2;

/// Ceiling for the reconnect delay, so a long outage does not back off forever.
pub const RECONNECT_BACKOFF_MAX_MS: u64 = 30_000;

/// The server pings every 15 s; three missed pings mean the stream is dead
/// even though the socket still looks open.
pub const BUS_IDLE_TIMEOUT_MS: u64 = 45_000;

/// Whether a server has been down long enough to call it offline.
///
/// `failures` counts transport failures in the current window and
/// `window_ms` is the time since that window began: the last success, or the
/// first failure. A server that answers with an HTTP error is reachable and
/// must not be counted here at all.
pub fn confirmed_offline(failures: u32, window_ms: u64) -> bool {
    failures >= RECONNECT_MIN_FAILURES && window_ms >= RECONNECT_GRACE_MS
}

/// The delay before the next attempt, given the delay just used. Doubles and
/// never exceeds [`RECONNECT_BACKOFF_MAX_MS`]. Each caller picks its own first
/// delay: the desktop waits longer than the phone before its first retry.
pub fn next_retry_delay_ms(current_ms: u64) -> u64 {
    current_ms.saturating_mul(2).min(RECONNECT_BACKOFF_MAX_MS)
}

/// Apply an event only when its version is newer than the one already applied
/// for that entity. `held` is the last accepted version, if any.
pub fn accept_version(held: Option<i64>, incoming: i64) -> bool {
    match held {
        Some(held) => incoming > held,
        None => true,
    }
}

/// Whether this device wrote the event, so applying it would echo a change
/// already on screen. An unknown device id never counts as a match.
pub fn is_own_origin(origin: Option<&str>, device_id: Option<&str>) -> bool {
    match (origin, device_id) {
        (Some(origin), Some(device)) => !origin.is_empty() && origin == device,
        _ => false,
    }
}

/// The chat a message event belongs to. The event id names the message; the
/// chat rides in the payload as `sessionId`.
pub fn message_session_id(data: &str) -> Option<String> {
    let payload = serde_json::from_str::<serde_json::Value>(data).ok()?;
    payload
        .get("sessionId")
        .and_then(|session| session.as_str())
        .map(str::to_string)
}
