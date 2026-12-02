//! Which parked servers have been away long enough to unload their pages.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use console_ui::workspace::ops::expired_parked;

const TTL: Duration = Duration::from_secs(2 * 60 * 60);

#[test]
fn a_server_parked_past_the_limit_is_expired() {
    let now = Instant::now();
    let mut parked = HashMap::new();
    parked.insert("old".to_string(), now - Duration::from_secs(3 * 60 * 60));
    parked.insert("new".to_string(), now - Duration::from_secs(60));
    assert_eq!(expired_parked(&parked, now, TTL), vec!["old".to_string()]);
}

#[test]
fn a_server_parked_exactly_at_the_limit_is_expired() {
    let now = Instant::now();
    let mut parked = HashMap::new();
    parked.insert("edge".to_string(), now - TTL);
    assert_eq!(expired_parked(&parked, now, TTL), vec!["edge".to_string()]);
}

#[test]
fn nothing_is_expired_when_nothing_is_parked() {
    assert!(expired_parked(&HashMap::new(), Instant::now(), TTL).is_empty());
}
