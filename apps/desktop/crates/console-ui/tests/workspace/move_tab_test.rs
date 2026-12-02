//! Moving the last tab out of a split must not leave an empty pane behind:
//! the move empties the source leaf, and closing it lets its sibling take the
//! whole space.

use console_core::{
    LeafPaneNode, SplitDirection, WorkspaceNode, WorkspaceTabConfig, split_node,
};
use console_ui::workspace::ops::{close_pane, move_tab_to_pane, move_tab_to_split};

fn chat(id: &str) -> WorkspaceTabConfig {
    WorkspaceTabConfig::Chat {
        session_id: id.to_string(),
        title: id.to_string(),
        provider: None,
        project_id: None,
        last_active_at_ms: None,
    }
}

fn leaf(id: &str, tabs: Vec<WorkspaceTabConfig>) -> WorkspaceNode {
    let active = tabs.first().map(|t| t.id());
    WorkspaceNode::Leaf(LeafPaneNode {
        id: id.to_string(),
        tabs,
        active_tab_id: active,
    })
}

fn two_panes() -> WorkspaceNode {
    split_node(
        "split-1",
        SplitDirection::Horizontal,
        leaf("left", vec![chat("a")]),
        leaf("right", vec![chat("b")]),
    )
}

fn tab_count(root: &WorkspaceNode, pane: &str) -> Option<usize> {
    root.leaves()
        .into_iter()
        .find(|l| l.id == pane)
        .map(|l| l.tabs.len())
}

#[test]
fn moving_the_only_tab_out_leaves_an_empty_source_pane() {
    let mut root = two_panes();
    move_tab_to_pane(&mut root, Some("right"), "left", chat("b")).expect("moved");
    assert_eq!(tab_count(&root, "right"), Some(0));
    assert_eq!(tab_count(&root, "left"), Some(2));
}

#[test]
fn closing_the_emptied_pane_collapses_the_split_into_its_sibling() {
    let mut root = two_panes();
    move_tab_to_pane(&mut root, Some("right"), "left", chat("b")).expect("moved");
    assert!(close_pane(&mut root, "right"));
    assert_eq!(root.leaves().len(), 1);
    assert_eq!(tab_count(&root, "left"), Some(2));
    assert!(matches!(root, WorkspaceNode::Leaf(_)), "no split is left");
}

#[test]
fn the_last_pane_is_never_removed() {
    let mut root = leaf("only", vec![]);
    assert!(!close_pane(&mut root, "only"));
    assert_eq!(root.leaves().len(), 1);
}

#[test]
fn a_split_move_that_empties_its_source_can_be_collapsed_too() {
    let mut root = split_node(
        "split-1",
        SplitDirection::Horizontal,
        leaf("left", vec![chat("a"), chat("c")]),
        leaf("right", vec![chat("b")]),
    );
    let new_pane = move_tab_to_split(
        &mut root,
        Some("right"),
        "left",
        chat("b"),
        SplitDirection::Horizontal,
        false,
    )
    .expect("split");
    assert_eq!(tab_count(&root, "right"), Some(0));
    assert!(close_pane(&mut root, "right"));
    assert_eq!(root.leaves().len(), 2);
    assert_eq!(tab_count(&root, &new_pane), Some(1));
    assert_eq!(tab_count(&root, "left"), Some(2));
}

#[test]
fn a_pane_that_still_has_tabs_is_left_alone() {
    let mut root = split_node(
        "split-1",
        SplitDirection::Horizontal,
        leaf("left", vec![chat("a")]),
        leaf("right", vec![chat("b"), chat("c")]),
    );
    move_tab_to_pane(&mut root, Some("right"), "left", chat("b")).expect("moved");
    assert_eq!(tab_count(&root, "right"), Some(1));
    assert_eq!(root.leaves().len(), 2);
}
