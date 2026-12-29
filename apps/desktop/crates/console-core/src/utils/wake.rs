//! Noticing that the computer slept.
//!
//! Sockets opened before a sleep are usually dead afterwards, and nothing says
//! so: the monotonic clock behind every timeout stands still during sleep on
//! macOS and Linux. The wall clock does not, so a short timer that took far
//! too long by the wall clock means the machine was away.

use std::sync::OnceLock;
use std::time::{Duration, SystemTime};
use tokio::sync::watch;

const TICK: Duration = Duration::from_secs(2);
/// Well past what a busy machine or a throttled background app adds to a tick.
const SLEPT: Duration = Duration::from_secs(20);

fn channel() -> &'static watch::Sender<u64> {
    static CHANNEL: OnceLock<watch::Sender<u64>> = OnceLock::new();
    CHANNEL.get_or_init(|| watch::channel(0).0)
}

/// Changes each time the computer wakes, once the old connections are gone.
pub fn subscribe() -> watch::Receiver<u64> {
    channel().subscribe()
}

/// Watch for sleep for the life of the process. Call inside the runtime.
pub fn start() {
    console_iroh::set_note_hook(|line| super::sync_log::note(line));
    tokio::spawn(async {
        loop {
            let before = SystemTime::now();
            tokio::time::sleep(TICK).await;
            if before.elapsed().is_ok_and(|took| took >= SLEPT) {
                log::info!("The computer was asleep; reconnecting");
                super::sync_log::note(format!("woke after {}s asleep; dropping old connections", before.elapsed().map(|d| d.as_secs()).unwrap_or(0)));
                super::http_transport::drop_connections().await;
                channel().send_modify(|wakes| *wakes += 1);
            }
        }
    });
}
