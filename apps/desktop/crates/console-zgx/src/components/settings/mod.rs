//! Settings components, ported from GPUI `console-ui/src/settings/`.
//!
//! The component names, fields and layout follow the GPUI originals; the
//! grammar is zgx compose. Adaptations the port makes, in one place:
//!
//! - GPUI callbacks took `&mut Window, &mut App`; zgx handlers are plain
//!   closures, so every `Rc<dyn Fn(.., &mut Window, &mut App)>` became
//!   `Rc<dyn Fn(..)>` without the window arguments.
//! - GPUI `Entity<ComposerInput>` text fields became `Signal<String>` bound
//!   with [`text_input`]; the widget itself is built here, not passed in.
//! - Colors the theme module of the GPUI client carries but the zgx token
//!   set does not (`danger`, `warning`, `border_strong`, `on_inverse`,
//!   `inset`) are local helpers with the dark theme's values; the zgx theme
//!   has no per-name color slots for them yet.
//! - The QR image of the pair-a-phone modal needs a PNG decoder zgx 0.2.1
//!   does not expose, so that modal shows the pairing code without the QR.

use zgx::{
    compose::{View, prelude::*},
    reactive::Signal,
    scene::Color,
    theme::{Themed, token},
};

pub mod api_key_section;
pub mod browser_page;
pub mod deleted_chats_page;
pub mod github_section;
pub mod integrations_page;
pub mod keybindings_page;
pub mod mcp_modal;
pub mod mcp_page;
pub mod modal;
pub mod models_page;
pub mod projects_page;
pub mod providers_page;
pub mod server_modal;
pub mod servers_page;
pub mod settings_shell;
pub mod stt_section;
pub mod updates_page;
pub mod usage_page;

// Nothing wires the settings pages up yet, so these re-exports have no
// consumer in the binary; they keep the flat `components::settings::Type`
// paths the GPUI client's `settings/mod.rs` had.
#[allow(unused_imports)]
pub use {
    api_key_section::*, browser_page::*, deleted_chats_page::*, github_section::*,
    integrations_page::*, keybindings_page::*, mcp_modal::*, mcp_page::*, modal::*, models_page::*,
    projects_page::*, providers_page::*, server_modal::*, servers_page::*, settings_shell::*,
    stt_section::*, updates_page::*, usage_page::*,
};

/// Navigation tabs within the Settings Window.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SettingsTab {
    #[default]
    Providers,
    Servers,
    Usage,
    Projects,
    Models,
    Integrations,
    Mcp,
    DeletedChats,
    Keybindings,
    Browser,
    Updates,
}

impl SettingsTab {
    /// The name of the section, as the navigation shows it.
    pub fn title(&self) -> &'static str {
        match self {
            Self::Providers => "Providers",
            Self::Servers => "Servers",
            Self::Usage => "Usage",
            Self::Projects => "Projects",
            Self::Models => "Models",
            Self::Integrations => "Integrations",
            Self::Mcp => "MCP Servers",
            Self::DeletedChats => "Deleted Chats",
            Self::Keybindings => "Keyboard Shortcuts",
            Self::Browser => "Browser",
            Self::Updates => "Updates",
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Providers => "providers",
            Self::Servers => "servers",
            Self::Usage => "usage",
            Self::Projects => "projects",
            Self::Models => "models",
            Self::Integrations => "integrations",
            Self::Mcp => "mcp",
            Self::DeletedChats => "deleted-chats",
            Self::Keybindings => "keybindings",
            Self::Browser => "browser",
            Self::Updates => "updates",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "providers" => Some(Self::Providers),
            "servers" => Some(Self::Servers),
            "usage" => Some(Self::Usage),
            "projects" => Some(Self::Projects),
            "models" => Some(Self::Models),
            "integrations" => Some(Self::Integrations),
            "mcp" => Some(Self::Mcp),
            "deleted-chats" | "deletedChats" => Some(Self::DeletedChats),
            "keybindings" => Some(Self::Keybindings),
            "browser" => Some(Self::Browser),
            "updates" => Some(Self::Updates),
            _ => None,
        }
    }
}

/// Reachability probe state for an environment.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProbeState {
    #[default]
    Unknown,
    Probing,
    Ok,
    /// The connection dropped and is retrying; not a confirmed outage.
    Reconnecting,
    Failed,
}

/// A single environment item in the servers page.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnvironmentRow {
    pub id: String,
    pub name: String,
    pub url: String,
    pub probe_state: ProbeState,
}

// Theme colors the zgx token set does not carry; the GPUI dark theme's values.
fn danger() -> Themed<Color> {
    Themed::Value(rgb(0xE2726A))
}

fn warning() -> Themed<Color> {
    Themed::Value(rgb(0xE0B36A))
}

fn on_inverse() -> Themed<Color> {
    Themed::Value(rgb(0xF4EDE5))
}

fn border_strong() -> Themed<Color> {
    Themed::Value(rgba(0xFFFFFF24))
}

fn inset() -> Themed<Color> {
    Themed::Value(rgb(0x151515))
}

/// A wash of `color` at GPUI's `color.opacity(fraction)` strength.
fn wash(color: Color, fraction: f32) -> Themed<Color> {
    let Color(r, g, b, _) = color;
    Themed::Value(Color(r, g, b, (255.0 * fraction.clamp(0.0, 1.0)) as u8))
}

fn t(name: &str) -> Themed<Color> {
    token(name).into()
}

/// A page title with its one-line description, as every settings page opens.
fn page_header(title: &str, subtitle: &str) -> View {
    column()
        .gap(4.)
        .child(
            text(title)
                .text_size(16.)
                .font_weight(600)
                .text_color(t("console.text")),
        )
        .child(
            text(subtitle)
                .text_size(12.5)
                .text_wrap(true)
                .text_color(t("console.text_secondary")),
        )
}

/// The 8px status dot beside a connection label.
fn status_dot(color: Themed<Color>) -> View {
    div().w(8.).h(8.).shrink_0().rounded(4.).bg(color)
}

/// A bordered secondary button (`border_strong`, raised), GPUI's most common
/// settings action.
fn ghost_button(label: impl Into<String>, on_click: impl FnMut() + 'static) -> View {
    button()
        .px(10.)
        .py(5.)
        .rounded(6.)
        .border(1.)
        .border_color(border_strong())
        .bg(t("console.raised"))
        .items_center()
        .gap(6.)
        .cursor(Cursor::Pointer)
        .hover(|s| s.bg(t("console.overlay")))
        .on_click(on_click)
        .child(
            text(label.into())
                .text_size(12.)
                .font_weight(500)
                .text_color(t("console.text")),
        )
}

/// The solid accent button ("Add Server", "Save", "Connect").
fn accent_button(label: impl Into<String>, on_click: impl FnMut() + 'static) -> View {
    button()
        .px(12.)
        .py(6.)
        .rounded(6.)
        .bg(t("console.accent"))
        .items_center()
        .gap(6.)
        .cursor(Cursor::Pointer)
        .hover(|s| s.opacity(0.9))
        .on_click(on_click)
        .child(
            text(label.into())
                .text_size(12.)
                .font_weight(500)
                .text_color(on_inverse()),
        )
}

/// A plain text link ("Use", "Rename", "Copy sign-in link").
fn text_action(
    label: impl Into<String>,
    color: Themed<Color>,
    on_click: impl FnMut() + 'static,
) -> View {
    button()
        .px(2.)
        .py(2.)
        .rounded(4.)
        .bg(Color(0, 0, 0, 0))
        .cursor(Cursor::Pointer)
        .on_click(on_click)
        .child(
            text(label.into())
                .text_size(11.)
                .font_weight(500)
                .text_color(color),
        )
}

/// A label + editor field, the form row every modal uses.
fn labeled_field(label: &str, value: &Signal<String>) -> View {
    column()
        .gap(4.)
        .child(
            text(label)
                .text_size(11.5)
                .font_weight(500)
                .text_color(t("console.text_secondary")),
        )
        .child(
            text_input(label, value.clone())
                .w_full()
                .p(6.)
                .rounded(6.)
                .border(1.)
                .border_color(t("console.border"))
                .bg(t("console.canvas"))
                .text_size(12.)
                .text_color(t("console.text")),
        )
}

/// A small count label ("Connected (3 tools)") as a rounded pill.
fn pill(label: impl Into<String>, color: Themed<Color>, wash_of: Option<Color>) -> View {
    let mut badge = div().px(6.).py(2.).rounded(4.).shrink_0();
    if let Some(base) = wash_of {
        badge = badge.bg(wash(base, 0.15));
    } else {
        badge = badge.bg(t("console.overlay"));
    }
    badge.child(
        text(label.into())
            .text_size(10.5)
            .font_weight(500)
            .truncate()
            .text_color(color),
    )
}

/// The plain `danger` color, for calls that need a `Color` rather than a
/// `Themed<Color>` (washes).
fn danger_value() -> Color {
    rgb(0xE2726A)
}
