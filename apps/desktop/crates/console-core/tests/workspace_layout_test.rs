use console_core::{WorkspaceNode, WorkspaceTabConfig};

fn leaf_tabs(root: &WorkspaceNode) -> Vec<String> {
    root.leaves()
        .into_iter()
        .flat_map(|leaf| leaf.tabs.iter().map(WorkspaceTabConfig::id))
        .collect()
}

#[test]
fn a_tab_type_this_build_does_not_know_is_skipped() {
    let json = r#"{"type":"leaf","id":"p1","tabs":[
        {"type":"chat","sessionId":"s1","title":"Chat"},
        {"type":"hologram","title":"From a newer build"},
        {"type":"fileTree","title":"Files"}
    ],"activeTabId":"chat:s1"}"#;
    let root: WorkspaceNode = serde_json::from_str(json).expect("layout still parses");
    assert_eq!(leaf_tabs(&root), vec!["chat:s1", "files"]);
}

#[test]
fn a_known_tab_that_is_malformed_still_fails() {
    // A chat tab with no session id is damage, not a newer build.
    let json = r#"{"type":"leaf","id":"p1","tabs":[{"type":"chat","title":"Chat"}],"activeTabId":null}"#;
    assert!(serde_json::from_str::<WorkspaceNode>(json).is_err());
}

#[test]
fn every_tab_type_round_trips_through_the_filter() {
    let tabs = vec![
        WorkspaceTabConfig::Computer {
            title: "Computer".into(),
            project_id: None,
            last_active_at_ms: None,
        },
        WorkspaceTabConfig::Device {
            title: "Devices".into(),
            project_id: None,
            last_active_at_ms: None,
        },
        WorkspaceTabConfig::FileTree {
            title: "Files".into(),
            project_id: None,
            last_active_at_ms: None,
        },
    ];
    let ids: Vec<String> = tabs.iter().map(WorkspaceTabConfig::id).collect();
    let mut root = WorkspaceNode::leaf("p1");
    root.leaf_mut("p1").expect("leaf exists").tabs = tabs;
    let again: WorkspaceNode =
        serde_json::from_str(&serde_json::to_string(&root).unwrap()).unwrap();
    assert_eq!(leaf_tabs(&again), ids);
}
