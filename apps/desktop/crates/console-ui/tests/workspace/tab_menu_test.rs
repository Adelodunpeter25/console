//! The tab right-click menu: which entries a tab gets, and which pane counts as
//! the center.

use console_core::{
    LeafPaneNode, SplitDirection, WorkspaceNode, WorkspaceTabConfig, split_node,
};
use console_ui::workspace::WorkspaceTabMenuAction as Action;
use console_ui::workspace::{chat_pane_id, tab_menu_actions};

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
    let actions = tab_menu_actions(&terminal(), "right", 1, Some("left"));
    assert_eq!(actions, vec![Action::MoveToCenter]);
}

#[test]
fn a_tab_with_siblings_can_split_both_ways() {
    let actions = tab_menu_actions(&chat("a", None), "left", 2, Some("left"));
    assert_eq!(actions, vec![Action::SplitRight, Action::SplitLeft]);
}

#[test]
fn a_tab_in_the_center_pane_is_not_offered_move_to_center() {
    let actions = tab_menu_actions(&chat("a", None), "left", 3, Some("left"));
    assert!(!actions.contains(&Action::MoveToCenter));
}

#[test]
fn only_terminals_can_split_up_and_down() {
    let term = tab_menu_actions(&terminal(), "right", 2, Some("left"));
    assert!(term.contains(&Action::SplitUp) && term.contains(&Action::SplitDown));
    let other = tab_menu_actions(&chat("a", None), "right", 2, Some("left"));
    assert!(!other.contains(&Action::SplitUp) && !other.contains(&Action::SplitDown));
}

#[test]
fn nothing_is_offered_when_there_is_nothing_to_do() {
    assert!(tab_menu_actions(&chat("a", None), "only", 1, Some("only")).is_empty());
    assert!(tab_menu_actions(&chat("a", None), "only", 1, None).is_empty());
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
    assert_eq!(Action::SplitRight.drop_action(), Drop::SplitRight);
    assert_eq!(Action::SplitLeft.drop_action(), Drop::SplitLeft);
    assert_eq!(Action::MoveToCenter.drop_action(), Drop::AddTab);
    assert_eq!(Action::SplitUp.drop_action(), Drop::SplitTop);
    assert_eq!(Action::SplitDown.drop_action(), Drop::SplitBottom);
}
