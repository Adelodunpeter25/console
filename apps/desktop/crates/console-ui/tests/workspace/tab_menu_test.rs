//! The tab right-click menu: which entries a tab gets, and which pane counts as
//! the center.

use console_core::{LeafPaneNode, SplitDirection, WorkspaceNode, WorkspaceTabConfig, split_node};
use console_ui::tab_menu_actions;
use console_ui::workspace::WorkspaceTabMenuAction as Action;
use console_ui::workspace::ops::{chat_pane_id, zoomed_leaf};
use std::collections::HashSet;

fn chat(id: &str, last_active: Option<i64>) -> WorkspaceTabConfig {
    WorkspaceTabConfig::Chat {
        session_id: id.to_string(),
        title: id.to_string(),
        provider: None,
        project_id: None,
        last_active_at_ms: last_active,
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

fn terminal() -> WorkspaceTabConfig {
    WorkspaceTabConfig::Terminal {
        terminal_id: "t1".to_string(),
        title: "zsh".to_string(),
        project_id: None,
        last_active_at_ms: None,
    }
}

#[test]
fn a_tab_alone_in_a_side_pane_can_only_move_to_center() {
    let actions = tab_menu_actions(&terminal(), "right", 1, Some("left"), false);
    assert_eq!(actions, vec![Action::MoveToCenter]);
}

#[test]
fn a_tab_with_siblings_can_split_both_ways() {
    let actions = tab_menu_actions(&chat("a", None), "left", 2, Some("left"), false);
    assert_eq!(actions, vec![Action::SplitRight, Action::SplitLeft]);
}

#[test]
fn a_tab_in_the_center_pane_is_not_offered_move_to_center() {
    let actions = tab_menu_actions(&chat("a", None), "left", 3, Some("left"), false);
    assert!(!actions.contains(&Action::MoveToCenter));
}

#[test]
fn only_terminals_can_split_up_and_down() {
    let term = tab_menu_actions(&terminal(), "right", 2, Some("left"), false);
    assert!(term.contains(&Action::SplitUp) && term.contains(&Action::SplitDown));
    let other = tab_menu_actions(&chat("a", None), "right", 2, Some("left"), false);
    assert!(!other.contains(&Action::SplitUp) && !other.contains(&Action::SplitDown));
}

#[test]
fn nothing_is_offered_when_there_is_nothing_to_do() {
    assert!(tab_menu_actions(&chat("a", None), "only", 1, Some("only"), false).is_empty());
    assert!(tab_menu_actions(&chat("a", None), "only", 1, None, false).is_empty());
}

#[test]
fn the_center_is_the_pane_with_the_most_recently_used_chat() {
    let root = split_node(
        "s",
        SplitDirection::Horizontal,
        leaf("left", vec![chat("a", Some(1))]),
        leaf("right", vec![chat("b", Some(9))]),
    );
    assert_eq!(chat_pane_id(&root).as_deref(), Some("right"));
}

#[test]
fn there_is_no_center_without_a_chat() {
    let root = leaf("only", vec![terminal()]);
    assert_eq!(chat_pane_id(&root), None);
}

#[test]
fn menu_choices_map_to_the_matching_drop_zones() {
    use console_ui::workspace::WorkspaceDropAction as Drop;
    assert_eq!(Action::SplitRight.drop_action(), Some(Drop::SplitRight));
    assert_eq!(Action::SplitLeft.drop_action(), Some(Drop::SplitLeft));
    assert_eq!(Action::MoveToCenter.drop_action(), Some(Drop::AddTab));
    assert_eq!(Action::SplitUp.drop_action(), Some(Drop::SplitTop));
    assert_eq!(Action::SplitDown.drop_action(), Some(Drop::SplitBottom));
    assert_eq!(Action::ToggleZoom.drop_action(), None, "zoom is not a move");
}

#[test]
fn zoom_is_offered_first_when_there_are_other_panes() {
    let actions = tab_menu_actions(&chat("a", None), "left", 2, Some("left"), true);
    assert_eq!(actions.first(), Some(&Action::ToggleZoom));
    let none = tab_menu_actions(&chat("a", None), "left", 2, Some("left"), false);
    assert!(!none.contains(&Action::ToggleZoom));
}

fn two_panes() -> WorkspaceNode {
    split_node(
        "s",
        SplitDirection::Horizontal,
        leaf("left", vec![chat("a", None)]),
        leaf("right", vec![chat("b", None)]),
    )
}

#[test]
fn a_zoomed_pane_is_the_one_that_fills_the_workspace() {
    let root = two_panes();
    let zoomed: HashSet<String> = ["right".to_string()].into();
    assert_eq!(
        zoomed_leaf(&root, &zoomed).map(|l| l.id.as_str()),
        Some("right")
    );
}

#[test]
fn nothing_is_zoomed_when_no_pane_is_marked() {
    assert!(zoomed_leaf(&two_panes(), &HashSet::new()).is_none());
}

#[test]
fn a_lone_pane_is_never_zoomed() {
    let root = leaf("only", vec![chat("a", None)]);
    let zoomed: HashSet<String> = ["only".to_string()].into();
    assert!(zoomed_leaf(&root, &zoomed).is_none());
}

#[test]
fn another_workspaces_zoomed_pane_does_not_zoom_this_one() {
    let zoomed: HashSet<String> = ["pane-of-another-workspace".to_string()].into();
    assert!(zoomed_leaf(&two_panes(), &zoomed).is_none());
}
