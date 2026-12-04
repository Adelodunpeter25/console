use console_core::SessionHeader;
use console_ui::layout::sidebar_loading::{
    SidebarLoadingState, is_generic_title, title_is_pending,
};

fn header(title: &str, title_pending: bool) -> SessionHeader {
    console_core::SessionHeader {
        id: String::new(),
        title: title.to_string(),
        cwd: String::new(),
        project_id: None,
        model_id: String::new(),
        provider: String::new(),
        approval_mode: String::new(),
        thinking_level: None,
        created_at: 0,
        updated_at: 0,
        message_count: None,
        status: "done".to_string(),
        deleted_at: None,
        pinned_at: None,
        settled_at: None,
        unread: false,
        launch_state: None,
        launch_error: None,
        worktree: None,
        title_pending,
    }
}

#[test]
fn placeholder_remain_but_not_pending() {
    assert!(!title_is_pending(&header("New Session", false), None));
}

#[test]
fn placeholder_while_working_is_pending() {
    assert!(title_is_pending(
        &header("New Session", false),
        Some(SidebarLoadingState::Working { started_at: 100 })
    ));
}

#[test]
fn server_flag_alone_marks_pending() {
    assert!(title_is_pending(&header("New Session", true), None));
    assert!(title_is_pending(&header("New Chat", true), None));
}

#[test]
fn generated_titles_are_never_pending() {
    assert!(!title_is_pending(&header("Fix flaky spec", true), None));
    assert!(!title_is_pending(
        &header("Fix flaky spec", true),
        Some(SidebarLoadingState::Working { started_at: 100 })
    ));
    assert!(!is_generic_title("Rename all over"));
}

#[test]
fn generic_placeholder_list_matches_server() {
    assert!(is_generic_title(""));
    assert!(is_generic_title("  New Chat  "));
    assert!(is_generic_title("Untitled"));
    assert!(is_generic_title("New mobile session"));
    assert!(!is_generic_title("manual"));
}
