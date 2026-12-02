//! The workspace: the pane-tree layout (tabs, splits) that hosts the app's
//! views. Model types live in `console_core::types::workspace`; this module
//! owns the tree operations and the rendering.

pub mod drag;
pub mod empty_state;
pub mod ops;
pub mod pane;
pub mod tab_bar;

pub use drag::{
    WorkspaceDrag, WorkspaceDragPreview, WorkspaceDropAction, WorkspaceTabMenuAction,
    cancel_workspace_drags,
};
pub use empty_state::EmptyChatState;
pub use ops::{
    active_leaf, chat_pane_id, close_matching_tabs, close_pane, close_tab, find_split_sizes, find_tab,
    move_tab_to_horizontal_split, move_tab_to_split, open_file_paths, open_tab, rename_tabs,
    resize_split, retain_project_tabs, select_tab, set_tab_project, split_pane, take_tab,
};
pub use pane::{ContentRenderer, WorkspacePane};
pub use tab_bar::{
    NewTabMenuProvider, TabMenuHandler, TabStripFollow, WorkspaceTabBar, tab_menu_actions,
};
