//! Revealing the selected chat in the sidebar: once per selection, only when
//! the chat has a row, and never again until the selection changes.

use console_ui::layout::sidebar::{SidebarRowKey, reveal_selected, selected_row_index};

fn keys() -> Vec<SidebarRowKey> {
    vec![
        SidebarRowKey::WorkspacesLabel,
        SidebarRowKey::ProjectHeader("p1".into()),
        SidebarRowKey::Session("a".into()),
        SidebarRowKey::Session("b".into()),
    ]
}

#[test]
fn the_selected_chat_is_found_by_its_row() {
    assert_eq!(selected_row_index(&keys(), "b"), Some(3));
    assert_eq!(selected_row_index(&keys(), "missing"), None);
}

#[test]
fn a_new_selection_is_revealed_once() {
    let mut revealed = None;
    assert_eq!(reveal_selected(&mut revealed, Some("b"), Some(3)), Some(3));
    assert_eq!(reveal_selected(&mut revealed, Some("b"), Some(3)), None);
}

#[test]
fn changing_the_selection_reveals_the_new_one() {
    let mut revealed = None;
    reveal_selected(&mut revealed, Some("a"), Some(2));
    assert_eq!(reveal_selected(&mut revealed, Some("b"), Some(3)), Some(3));
}

#[test]
fn a_chat_with_no_row_yet_is_revealed_when_its_row_appears() {
    let mut revealed = None;
    assert_eq!(reveal_selected(&mut revealed, Some("b"), None), None);
    assert_eq!(reveal_selected(&mut revealed, Some("b"), Some(3)), Some(3));
}

#[test]
fn selecting_the_same_chat_again_after_none_reveals_it_again() {
    let mut revealed = None;
    reveal_selected(&mut revealed, Some("a"), Some(2));
    assert_eq!(reveal_selected(&mut revealed, None, None), None);
    assert_eq!(reveal_selected(&mut revealed, Some("a"), Some(2)), Some(2));
}
