use console_core::{ProjectInfo, ServerLists, SessionHeader, merge_server_lists};

fn chat(id: &str) -> SessionHeader {
    SessionHeader {
        id: id.into(),
        ..Default::default()
    }
}

fn project(id: &str) -> ProjectInfo {
    ProjectInfo {
        id: id.into(),
        ..Default::default()
    }
}

#[test]
fn order_follows_the_server_list() {
    let (a, b) = (vec![chat("a1")], vec![chat("b1"), chat("b2")]);
    let servers = [
        ServerLists { id: "s1", name: "One", sessions: &a, projects: &[] },
        ServerLists { id: "s2", name: "Two", sessions: &b, projects: &[] },
    ];
    let ids: Vec<_> = merge_server_lists(&servers, None)
        .sessions
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids, ["a1", "b1", "b2"]);
}

#[test]
fn a_repeated_id_keeps_the_first_copy() {
    let (a, b) = (vec![chat("x")], vec![chat("x")]);
    let (pa, pb) = (vec![project("p")], vec![project("p")]);
    let servers = [
        ServerLists { id: "s1", name: "One", sessions: &a, projects: &pa },
        ServerLists { id: "s2", name: "Two", sessions: &b, projects: &pb },
    ];
    let merged = merge_server_lists(&servers, None);
    assert_eq!(merged.sessions.len(), 1);
    assert_eq!(merged.projects.len(), 1);
    assert_eq!(merged.host_by_session["x"], "One");
}

#[test]
fn the_filter_narrows_to_one_server() {
    let (a, b) = (vec![chat("a1")], vec![chat("b1")]);
    let servers = [
        ServerLists { id: "s1", name: "One", sessions: &a, projects: &[] },
        ServerLists { id: "s2", name: "Two", sessions: &b, projects: &[] },
    ];
    let merged = merge_server_lists(&servers, Some("s2"));
    assert_eq!(merged.sessions.len(), 1);
    assert_eq!(merged.sessions[0].id, "b1");
}

#[test]
fn one_server_names_no_host_and_ignores_the_filter() {
    let a = vec![chat("a1")];
    let servers = [ServerLists { id: "s1", name: "One", sessions: &a, projects: &[] }];
    let merged = merge_server_lists(&servers, Some("other"));
    assert_eq!(merged.sessions.len(), 1);
    assert!(merged.host_by_session.is_empty());
}
