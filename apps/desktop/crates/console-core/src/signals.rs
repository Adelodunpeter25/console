//! How often each server-side thing changed, as the event bus reports it, so
//! code waiting on one can refetch when it moves instead of asking on a timer.
//!
//! Read [`count`] before the fetch and pass it to [`wait_for_change`] after it:
//! a change that lands in between is then never missed. Ids are not scoped to
//! a server, so a shared id costs at most one extra refetch.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::watch;

fn counts() -> &'static watch::Sender<HashMap<String, u64>> {
    static COUNTS: OnceLock<watch::Sender<HashMap<String, u64>>> = OnceLock::new();
    COUNTS.get_or_init(|| watch::Sender::new(HashMap::new()))
}

pub fn job(id: &str) -> String {
    format!("job:{id}")
}

pub fn session(id: &str) -> String {
    format!("session:{id}")
}

pub fn mcp_server(id: &str) -> String {
    format!("mcp:{id}")
}

pub fn changed(key: String) {
    counts().send_modify(|counts| *counts.entry(key).or_default() += 1);
}

pub fn count(key: &str) -> u64 {
    counts().borrow().get(key).copied().unwrap_or_default()
}

/// Returns once `key` changes again. The timeout covers a dropped event
/// stream and servers that do not report this change.
pub async fn wait_for_change(key: &str, seen: u64, timeout: Duration) {
    let mut receiver = counts().subscribe();
    let _ = tokio::time::timeout(
        timeout,
        receiver.wait_for(|counts| counts.get(key).copied().unwrap_or_default() != seen),
    )
    .await;
}
