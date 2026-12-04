use console_core::{ProjectInfo, ServerLists, SessionListItem, merge_server_lists};

fn chat(id: &str) -> SessionListItem {
    SessionListItem {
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
        ServerLists {
            id: "s1",
            name: "One",
            sessions: &a,
            projects: &[],
        },
        ServerLists {
            id: "s2",
            name: "Two",
            sessions: &b,
            projects: &[],
        },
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
        ServerLists {
            id: "s1",
            name: "One",
            sessions: &a,
            projects: &pa,
        },
        ServerLists {
            id: "s2",
            name: "Two",
            sessions: &b,
            projects: &pb,
        },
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
        ServerLists {
            id: "s1",
            name: "One",
            sessions: &a,
            projects: &[],
        },
        ServerLists {
            id: "s2",
            name: "Two",
            sessions: &b,
            projects: &[],
        },
    ];
    let merged = merge_server_lists(&servers, Some("s2"));
    assert_eq!(merged.sessions.len(), 1);
    assert_eq!(merged.sessions[0].id, "b1");
}

#[test]
fn one_server_names_no_host_and_ignores_the_filter() {
    let a = vec![chat("a1")];
    let servers = [ServerLists {
        id: "s1",
        name: "One",
        sessions: &a,
        projects: &[],
    }];
    let merged = merge_server_lists(&servers, Some("other"));
    assert_eq!(merged.sessions.len(), 1);
    assert!(merged.host_by_session.is_empty());
}

fn keyed(id: &str, key: &str, path: &str) -> ProjectInfo {
    ProjectInfo {
        id: id.into(),
        path: path.into(),
        project_key: key.into(),
        ..Default::default()
    }
}

fn chat_in(id: &str, project: &str) -> SessionListItem {
    SessionListItem {
        id: id.into(),
        project_id: Some(project.into()),
        ..Default::default()
    }
}

#[test]
fn the_same_repo_on_two_servers_is_one_project_with_every_chat_under_it() {
    let (pa, pb) = (
        vec![keyed("pa", "remote:github.com/o/r", "/a/r")],
        vec![keyed("pb", "remote:github.com/o/r", "/b/r")],
    );
    let (ca, cb) = (
        vec![chat_in("a1", "pa"), chat_in("a2", "pa")],
        vec![
            chat_in("b1", "pb"),
            chat_in("b2", "pb"),
            chat_in("b3", "pb"),
        ],
    );
    let servers = [
        ServerLists {
            id: "s1",
            name: "One",
            sessions: &ca,
            projects: &pa,
        },
        ServerLists {
            id: "s2",
            name: "Two",
            sessions: &cb,
            projects: &pb,
        },
    ];
    let merged = merge_server_lists(&servers, None);
    assert_eq!(merged.projects.len(), 1);
    assert_eq!(merged.projects[0].id, "pa");
    assert_eq!(merged.sessions.len(), 5);
    assert!(
        merged
            .sessions
            .iter()
            .all(|s| s.project_id.as_deref() == Some("pa"))
    );
    // Each chat still names the server it is on.
    assert_eq!(merged.host_by_session["b2"], "Two");
}

#[test]
fn only_the_displayed_copy_is_rewritten() {
    let (pa, pb) = (
        vec![keyed("pa", "remote:x/y", "/a")],
        vec![keyed("pb", "remote:x/y", "/b")],
    );
    let cb = vec![chat_in("b1", "pb")];
    let servers = [
        ServerLists {
            id: "s1",
            name: "One",
            sessions: &[],
            projects: &pa,
        },
        ServerLists {
            id: "s2",
            name: "Two",
            sessions: &cb,
            projects: &pb,
        },
    ];
    let merged = merge_server_lists(&servers, None);
    assert_eq!(merged.sessions[0].project_id.as_deref(), Some("pa"));
    assert_eq!(
        cb[0].project_id.as_deref(),
        Some("pb"),
        "the source header is untouched"
    );
}

#[test]
fn a_chat_found_by_folder_joins_too() {
    let (pa, pb) = (
        vec![keyed("pa", "remote:x/y", "/a")],
        vec![keyed("pb", "remote:x/y", "/b")],
    );
    let by_folder = SessionListItem {
        id: "b1".into(),
        cwd: "/b".into(),
        project_id: None,
        ..Default::default()
    };
    let cb = vec![by_folder];
    let servers = [
        ServerLists {
            id: "s1",
            name: "One",
            sessions: &[],
            projects: &pa,
        },
        ServerLists {
            id: "s2",
            name: "Two",
            sessions: &cb,
            projects: &pb,
        },
    ];
    let merged = merge_server_lists(&servers, None);
    assert_eq!(merged.sessions[0].project_id.as_deref(), Some("pa"));
}

#[test]
fn different_repos_stay_apart() {
    let (pa, pb) = (
        vec![keyed("pa", "remote:x/one", "/a")],
        vec![keyed("pb", "remote:x/two", "/b")],
    );
    let servers = [
        ServerLists {
            id: "s1",
            name: "One",
            sessions: &[],
            projects: &pa,
        },
        ServerLists {
            id: "s2",
            name: "Two",
            sessions: &[],
            projects: &pb,
        },
    ];
    assert_eq!(merge_server_lists(&servers, None).projects.len(), 2);
}

#[test]
fn a_server_with_no_key_joins_nothing() {
    let (pa, pb) = (
        vec![keyed("pa", "remote:x/y", "/a")],
        vec![keyed("pb", "", "/b")],
    );
    let servers = [
        ServerLists {
            id: "s1",
            name: "One",
            sessions: &[],
            projects: &pa,
        },
        ServerLists {
            id: "s2",
            name: "Two",
            sessions: &[],
            projects: &pb,
        },
    ];
    assert_eq!(merge_server_lists(&servers, None).projects.len(), 2);
}

#[test]
fn a_key_used_twice_on_one_server_is_not_merged() {
    let (pa, pb) = (
        vec![
            keyed("pa1", "remote:x/y", "/a1"),
            keyed("pa2", "remote:x/y", "/a2"),
        ],
        vec![keyed("pb", "remote:x/y", "/b")],
    );
    let servers = [
        ServerLists {
            id: "s1",
            name: "One",
            sessions: &[],
            projects: &pa,
        },
        ServerLists {
            id: "s2",
            name: "Two",
            sessions: &[],
            projects: &pb,
        },
    ];
    // Server one's two projects keep their own groups. Server two's single
    // project has nothing unambiguous to join, so it stays too.
    assert_eq!(merge_server_lists(&servers, None).projects.len(), 3);
}

#[test]
fn the_filter_keeps_one_server_and_its_own_groups() {
    let (pa, pb) = (
        vec![keyed("pa", "remote:x/y", "/a")],
        vec![keyed("pb", "remote:x/y", "/b")],
    );
    let cb = vec![chat_in("b1", "pb")];
    let servers = [
        ServerLists {
            id: "s1",
            name: "One",
            sessions: &[],
            projects: &pa,
        },
        ServerLists {
            id: "s2",
            name: "Two",
            sessions: &cb,
            projects: &pb,
        },
    ];
    let merged = merge_server_lists(&servers, Some("s2"));
    assert_eq!(merged.projects.len(), 1);
    assert_eq!(merged.projects[0].id, "pb");
    assert_eq!(merged.sessions[0].project_id.as_deref(), Some("pb"));
}
