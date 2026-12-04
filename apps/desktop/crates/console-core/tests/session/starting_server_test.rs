use console_core::{ServerChoice, starting_server};

fn s(id: &str, online: bool, is_local: bool) -> ServerChoice<'_> {
    ServerChoice {
        id,
        online,
        is_local,
    }
}

#[test]
fn the_pick_wins_when_online() {
    let servers = [s("a", true, true), s("b", true, false)];
    assert_eq!(
        starting_server(&servers, Some("b"), Some("a"), Some("a")),
        Some("b")
    );
}

#[test]
fn filter_then_last_chat_then_local_then_first() {
    let servers = [s("a", true, false), s("b", true, true), s("c", true, false)];
    assert_eq!(
        starting_server(&servers, None, Some("c"), Some("a")),
        Some("c")
    );
    assert_eq!(starting_server(&servers, None, None, Some("a")), Some("a"));
    assert_eq!(starting_server(&servers, None, None, None), Some("b"));
    let no_local = [s("a", true, false), s("c", true, false)];
    assert_eq!(starting_server(&no_local, None, None, None), Some("a"));
}

#[test]
fn an_offline_or_unknown_pick_is_skipped() {
    let servers = [s("a", true, true), s("b", false, false)];
    assert_eq!(starting_server(&servers, Some("b"), None, None), Some("a"));
    assert_eq!(
        starting_server(&servers, Some("gone"), None, None),
        Some("a")
    );
}

#[test]
fn with_nothing_online_the_first_saved_server_is_returned() {
    let servers = [s("a", false, false), s("b", false, true)];
    assert_eq!(starting_server(&servers, None, None, None), Some("a"));
}

#[test]
fn no_servers_means_none() {
    assert_eq!(starting_server(&[], Some("a"), None, None), None);
}
