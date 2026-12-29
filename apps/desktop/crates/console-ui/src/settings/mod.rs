//! Shared settings view-models and UI components.

pub mod account_page;
pub mod api_key_section;
pub mod browser_page;
pub mod deleted_chats_page;
pub mod experimental_page;
pub mod github_section;
pub mod integrations_page;
pub mod keybindings_page;
pub mod kit;
pub mod mcp_modal;
pub mod mcp_page;
pub mod modal;
pub mod models_page;
pub mod projects_page;
pub mod prompts_page;
pub mod providers_page;
pub mod settings_shell;
pub mod stt_section;
pub mod toggle;
pub mod updates_page;
pub mod usage_page;
pub mod usage_stats_view;

pub use account_page::*;
pub use api_key_section::*;
pub use browser_page::*;
pub use deleted_chats_page::*;
pub use experimental_page::*;
pub use github_section::*;
pub use integrations_page::*;
pub use keybindings_page::*;
pub use mcp_modal::*;
pub use mcp_page::*;
pub use modal::*;
pub use models_page::*;
pub use projects_page::*;
pub use prompts_page::*;
pub use providers_page::*;
pub use settings_shell::*;
pub use stt_section::*;
pub use toggle::*;
pub use updates_page::*;
pub use usage_page::*;

use serde::{Deserialize, Serialize};

/// Navigation tabs within the Settings Window.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum SettingsTab {
    #[default]
    Providers,
    Account,
    Usage,
    Projects,
    Models,
    Integrations,
    Mcp,
    Prompts,
    Experimental,
    DeletedChats,
    Keybindings,
    Browser,
    Updates,
}

impl SettingsTab {
    /// The name of the section, as the navigation shows it.
    ///
    /// The same names the phone app uses, so a setting is called the same
    /// thing in both clients.
    pub fn title(&self) -> &'static str {
        match self {
            Self::Providers => "Providers",
            Self::Account => "Account",
            Self::Usage => "Usage",
            Self::Projects => "Projects",
            Self::Models => "Models",
            Self::Integrations => "Integrations",
            Self::Mcp => "MCP Servers",
            Self::Prompts => "Prompts",
            Self::Experimental => "Experimental",
            Self::DeletedChats => "Deleted Chats",
            Self::Keybindings => "Keyboard Shortcuts",
            Self::Browser => "Browser",
            Self::Updates => "Updates",
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Providers => "providers",
            Self::Account => "account",
            Self::Usage => "usage",
            Self::Projects => "projects",
            Self::Models => "models",
            Self::Integrations => "integrations",
            Self::Mcp => "mcp",
            Self::Prompts => "prompts",
            Self::Experimental => "experimental",
            Self::DeletedChats => "deleted-chats",
            Self::Keybindings => "keybindings",
            Self::Browser => "browser",
            Self::Updates => "updates",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "providers" => Some(Self::Providers),
            "account" => Some(Self::Account),
            "usage" => Some(Self::Usage),
            "projects" => Some(Self::Projects),
            "models" => Some(Self::Models),
            "integrations" => Some(Self::Integrations),
            "mcp" => Some(Self::Mcp),
            "prompts" => Some(Self::Prompts),
            "experimental" => Some(Self::Experimental),
            "deleted-chats" | "deletedChats" => Some(Self::DeletedChats),
            "keybindings" => Some(Self::Keybindings),
            "browser" => Some(Self::Browser),
            "updates" => Some(Self::Updates),
            _ => None,
        }
    }
}

/// Reachability probe state for an environment.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum ProbeState {
    #[default]
    Unknown,
    Probing,
    Ok,
    /// The connection dropped and is retrying; not a confirmed outage.
    Reconnecting,
    /// The server answered but has not paired this device.
    NotPaired,
    Failed,
}

/// A single environment item in the servers page.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentRow {
    pub id: String,
    pub name: String,
    pub url: String,
    pub probe_state: ProbeState,
}
