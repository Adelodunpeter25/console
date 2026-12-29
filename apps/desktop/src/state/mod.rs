//! Application state and its domain handlers.
//!
//! `ConsoleDesktopApp` is a single gpui entity whose methods are split across
//! one file per concern — projects, image attachments, error surfacing,
//! session bookkeeping, layout persistence, and the run/SSE streaming loop —
//! so each domain stays reviewable without losing shared state.

mod account;
mod attachments;
mod auth;
mod autocomplete;
mod automations;
mod background_shells;
mod bootstrap;
mod browser_annotations;
mod browser_route;
pub mod chat_move;
mod chrome_import;
mod deleted_sessions;
mod draft_sync;
mod drafts;
mod editor_views;
mod environments;
mod errors;
mod event_bus;
mod execution;
mod file_comments;
mod file_saves;
mod floating_composer;
mod floating_uploads;
mod github;
mod global_actions;
mod integrations;
mod layout;
mod macos_notifications;
mod notifications;
mod pagination;
mod port_forward;
mod project_scripts;
mod projects;
mod prompts;
mod provider_credentials;
mod providers;
mod pull_requests;
mod repo_tasks;
mod run;
mod run_events;
mod run_queue;
mod server_auth;
mod server_lists;
mod session_actions;
mod session_messages;
mod session_read;
mod session_search;
mod session_titles;
mod session_workspace;
mod sessions;
mod settings;
mod sidebar_sections;
pub mod snooze_custom;
mod stt;
mod transcript_scroll;
mod transcript_wiring;
pub mod updates;
mod usage;
mod workspace_context;
mod workspace_panes;
mod workspace_snapshot;
mod workspace_tabs;

mod app;
pub mod types;

pub(crate) use account::AccountState;
pub(crate) use auth::ProviderAuthSettings;
pub(crate) use chat_move::{ChatMoves, MoveStep, move_progress};
pub(crate) use chrome_import::ChromeImportSettings;
pub(crate) use github::GithubSettings;
pub(crate) use integrations::IntegrationSettings;
pub(crate) use provider_credentials::ProviderCredentialSettings;
pub(crate) use sidebar_sections::SidebarSections;
pub(crate) use stt::SttSettings;
pub use types::{ConsoleDesktopApp, FileMediaDetails, ImageFileState};
pub(crate) use updates::UpdateSettings;
pub(crate) use workspace_snapshot::PaneChatSnapshot;
pub(crate) use workspace_tabs::new_tab_menu::new_tab_menu_items;
// Shared by the sibling handler modules (`layout`, `sessions`, `run`).
pub(crate) use app::{SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH, user_prompt_history};
