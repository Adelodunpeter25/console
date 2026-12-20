//! Small, reusable, side-effect-free helpers (time formatting, grouping, …).

pub use console_shared::path;
pub mod compact_count;
pub mod file_preview;
pub use console_shared::session_groups;
pub use console_shared::throughput;
pub mod time;

pub use compact_count::format_compact_count;
pub use file_preview::FilePreviewKind;
pub use path::{
    ParentDirDisplay, format_folder_display_name, join_path_lexical, parent_dir, short_parent_dir,
    short_parent_dir_with,
};
pub use session_groups::{
    ProjectSectionKey, group_indices_by_project, partition_settled, partition_snoozed,
};
pub use throughput::format_tokens_per_second;
pub use time::{
    format_commit_time_ago, format_commit_timestamp, format_message_time, format_time_ago,
    format_working_elapsed,
};
