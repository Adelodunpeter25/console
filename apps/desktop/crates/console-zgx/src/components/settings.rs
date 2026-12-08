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

use std::{collections::HashMap, rc::Rc};

use console_core::{
    AuthStatusResponse, GitHubAuthStatus, IntegrationStatus, Model, ProviderAccount,
    ProviderCatalogEntry, ProviderCredentialStatus, ProjectInfo, SessionListItem,
    SttStatus, UsageLimit, UsageReport, auth_status_for,
    services::{PairingGrantData, ServerDevice},
    types::mcp::{McpAuthType, McpConnectionStatus, McpServerConfig, McpTransportType},
};
use zgx::{
    compose::{View, prelude::*},
    reactive::Signal,
    scene::Color,
    theme::{Themed, token},
};

use crate::icons::{IconName, app_icon};

// ---------------------------------------------------------------------------
// Shared pieces
// ---------------------------------------------------------------------------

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
fn text_action(label: impl Into<String>, color: Themed<Color>, on_click: impl FnMut() + 'static) -> View {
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
    let mut badge = div()
        .px(6.)
        .py(2.)
        .rounded(4.)
        .shrink_0();
    if let Some(base) = wash_of {
        badge = badge.bg(wash(base, 0.15));
    } else {
        badge = badge.bg(t("console.overlay"));
    }
    badge
        .child(
            text(label.into())
                .text_size(10.5)
                .font_weight(500)
                .truncate()
                .text_color(color),
        )
}

// ---------------------------------------------------------------------------
// Settings shell
// ---------------------------------------------------------------------------

struct SettingsGroup {
    title: &'static str,
    tabs: &'static [(SettingsTab, IconName, &'static str)],
}

/// The settings are grouped the same way the phone app groups them, so the
/// two clients read as one product: the same names, in the same places.
const SETTINGS_GROUPS: &[SettingsGroup] = &[
    SettingsGroup {
        title: "Connections",
        tabs: &[
            (SettingsTab::Servers, IconName::Server, "Servers"),
            (SettingsTab::Providers, IconName::CircleUser, "Providers"),
            (SettingsTab::Usage, IconName::ChartColumn, "Usage"),
        ],
    },
    SettingsGroup {
        title: "AI & tools",
        tabs: &[
            (SettingsTab::Models, IconName::Brain, "Models"),
            (SettingsTab::Integrations, IconName::Package, "Integrations"),
            (SettingsTab::Mcp, IconName::Cpu, "MCP Servers"),
        ],
    },
    SettingsGroup {
        title: "Projects & chats",
        tabs: &[
            (SettingsTab::Projects, IconName::Folder, "Projects"),
            (
                SettingsTab::DeletedChats,
                IconName::TrashBinMinimalistic,
                "Deleted Chats",
            ),
        ],
    },
    SettingsGroup {
        title: "Preferences",
        tabs: &[
            (SettingsTab::Browser, IconName::Globe, "Browser"),
            (SettingsTab::Keybindings, IconName::Keyboard, "Shortcuts"),
            (SettingsTab::Updates, IconName::Download, "Updates"),
        ],
    },
];

/// The width of the settings navigation column.
pub const SETTINGS_NAV_WIDTH: f32 = 220.0;

/// The settings window chrome: navigation on the left, the active page in a
/// scrolling column on the right.
pub struct SettingsShell {
    pub active_tab: SettingsTab,
    pub on_select_tab: Rc<dyn Fn(SettingsTab)>,
    /// The page for `active_tab`, built by the caller.
    pub content: View,
    /// The server the pages show, as a chip under the title. Absent with one server.
    pub server_selector: Option<View>,
    /// The right column's scroll offset; the caller owns the signal.
    pub scroll_offset: Signal<f32>,
}

impl SettingsShell {
    pub fn view(self) -> View {
        let on_select = self.on_select_tab.clone();
        let active = self.active_tab;

        let mut nav = column().gap(16.).child(
            row()
                .gap(8.)
                .px(8.)
                .py(4.)
                .items_center()
                .child(row().text_color(t("console.text")).child(app_icon(
                    IconName::Settings,
                    16.,
                )))
                .child(
                    text("Settings")
                        .text_size(14.)
                        .font_weight(600)
                        .text_color(t("console.text")),
                ),
        );
        if let Some(selector) = self.server_selector {
            nav = nav.child(div().px(8.).child(selector));
        }
        nav = nav.child(column().gap(12.).children(SETTINGS_GROUPS.iter().map(
            |group| {
                column()
                    .gap(2.)
                    .child(
                        text(group.title)
                            .px(8.)
                            .pt(4.)
                            .pb(2.)
                            .text_size(10.5)
                            .font_weight(600)
                            .text_color(t("console.text_ghost")),
                    )
                    .children(group.tabs.iter().map(|(tab, icon_name, label)| {
                        let is_active = active == *tab;
                        let on_tab_click = on_select.clone();
                        let tab_val = *tab;
                        let mut tab_view = button()
                            .w_full()
                            .px(8.)
                            .py(6.)
                            .rounded(6.)
                            .justify_between()
                            .items_center()
                            .cursor(Cursor::Pointer)
                            .bg(if is_active {
                                t("console.surface")
                            } else {
                                Themed::Value(Color(0, 0, 0, 0))
                            })
                            .text_color(if is_active {
                                t("console.text")
                            } else {
                                t("console.text_secondary")
                            })
                            .on_click(move || on_tab_click(tab_val))
                            .child(
                                row()
                                    .gap(8.)
                                    .items_center()
                                    .child(
                                        row()
                                            .text_color(if is_active {
                                                t("console.accent")
                                            } else {
                                                t("console.text_secondary")
                                            })
                                            .child(app_icon(*icon_name, 13.5)),
                                    )
                                    .child(
                                        text(*label)
                                            .text_size(12.5)
                                            .font_weight(if is_active { 500 } else { 400 }),
                                    ),
                            );
                        if is_active {
                            tab_view = tab_view.child(
                                div().w(2.5).h(12.).rounded(1.5).bg(t("console.accent")),
                            );
                        }
                        tab_view
                    }))
            },
        )));

        row()
            .w_full()
            .h_full()
            .bg(t("console.canvas"))
            .text_color(t("console.text"))
            .child(
                column()
                    .w(SETTINGS_NAV_WIDTH)
                    .shrink_0()
                    .h_full()
                    .justify_between()
                    .pt(16.)
                    .pb(16.)
                    .px(12.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.sidebar"))
                    .child(nav),
            )
            .child(
                scroll(self.scroll_offset)
                    .grow()
                    .min_w(0.)
                    .h_full()
                    .child(
                        column()
                            .w_full()
                            .max_w(860.)
                            .mx_auto()
                            .pt(24.)
                            .pb(40.)
                            .px(32.)
                            .child(self.content),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// Modal shell
// ---------------------------------------------------------------------------

/// The settings modal shell: a centered card with a title bar, close button
/// and a footer slot for the action row. Every settings dialog (server
/// add/edit, pair-a-phone, account rename) renders inside this shell, so a
/// new dialog gets the same chrome instead of hand-rolling its own.
///
/// GPUI's version drew its own backdrop; here [`modal`] supplies the portal
/// and backdrop, so the shell only draws the card. `open` drives the portal;
/// `on_close` still runs so the caller can reset form state.
pub struct Modal {
    pub title: String,
    /// Card width in pixels. Most dialogs read best narrow (360); forms with
    /// several labelled fields go wider (520).
    pub width: f32,
    /// The body between the title bar and the footer.
    pub content: View,
    /// The action row at the card's bottom, built by the caller.
    pub footer: View,
    pub on_close: Rc<dyn Fn()>,
}

impl Modal {
    pub fn view(self, open: &Signal<bool>) -> View {
        let open = open.clone();
        let on_close = self.on_close.clone();
        let title = self.title.clone();
        let width = self.width;
        let content = self.content;
        let footer = self.footer;

        modal(title.clone(), open.clone())
            .w(width)
            .max_h(640.)
            .p(16.)
            .rounded(10.)
            .border(1.)
            .border_color(border_strong())
            .bg(t("console.surface"))
            .gap(12.)
            .items_stretch()
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .child(
                        text(title)
                            .text_size(14.)
                            .font_weight(600)
                            .text_color(t("console.text")),
                    )
                    .child(
                        button()
                            .w(20.)
                            .h(20.)
                            .rounded(5.)
                            .items_center()
                            .justify_center()
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(t("console.overlay")))
                            .on_click(move || {
                                open.set(false);
                                on_close();
                            })
                            .child(
                                row()
                                    .text_color(t("console.text_secondary"))
                                    .child(app_icon(IconName::Close, 14.)),
                            ),
                    ),
            )
            .child(content)
            .child(footer)
    }
}

// ---------------------------------------------------------------------------
// Servers page
// ---------------------------------------------------------------------------

/// The servers settings page: the environment list, with test/edit/remove
/// actions and the two buttons that open the modals.
pub struct ServersPage {
    pub environments: Vec<EnvironmentRow>,
    /// Open the add/edit modal.
    pub on_toggle_add: Rc<dyn Fn(bool)>,
    /// Open the "pair a phone" modal, which shows a QR code to scan.
    pub on_pair_device: Rc<dyn Fn()>,
    pub on_probe: Rc<dyn Fn(String)>,
    pub on_edit: Rc<dyn Fn(String)>,
    pub on_remove: Rc<dyn Fn(String)>,
}

impl ServersPage {
    pub fn view(&self) -> View {
        let on_probe = self.on_probe.clone();
        let on_edit = self.on_edit.clone();
        let on_remove = self.on_remove.clone();

        column()
            .gap(16.)
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .child(page_header(
                        "Server Environments",
                        "Configure backend servers, local daemons, and endpoints.",
                    ))
                    .child(
                        row()
                            .gap(8.)
                            .items_center()
                            // Pair a phone: a QR code the phone scans.
                            .child(ghost_button("Pair a phone", { let f = self.on_pair_device.clone(); move || f() }).child(
                                row()
                                    .text_color(t("console.text"))
                                    .child(app_icon(IconName::Smartphone, 13.)),
                            ))
                            .child(
                                accent_button("Add Server", {
                                    let on_toggle_add = self.on_toggle_add.clone();
                                    move || on_toggle_add(true)
                                })
                                .child(
                                    row()
                                        .text_color(on_inverse())
                                        .child(app_icon(IconName::Plus, 13.)),
                                ),
                            ),
                    ),
            )
            // Existing environments list
            .child(column().gap(10.).children(self.environments.iter().map(
                |env| {
                    let env_id = env.id.clone();
                    let (probe_text, probe_color) = match env.probe_state {
                        ProbeState::Ok => ("Reachable", t("console.accent")),
                        ProbeState::Reconnecting => ("Reconnecting", warning()),
                        ProbeState::Failed => ("Unreachable", danger()),
                        ProbeState::Probing => ("Checking...", t("console.accent")),
                        ProbeState::Unknown => ("Not tested", t("console.text_ghost")),
                    };

                    row()
                        .p(12.)
                        .rounded(8.)
                        .border(1.)
                        .border_color(t("console.border"))
                        .bg(t("console.surface"))
                        .items_center()
                        .justify_between()
                        .gap(10.)
                        .child(
                            row()
                                .gap(10.)
                                .items_center()
                                .child(status_dot(probe_color))
                                .child(
                                    column()
                                        .gap(2.)
                                        .child(
                                            text(env.name.clone())
                                                .text_size(13.5)
                                                .font_weight(500)
                                                .text_color(t("console.text")),
                                        )
                                        .child(
                                            row()
                                                .gap(8.)
                                                .items_center()
                                                .child(
                                                    text(env.url.clone())
                                                        .text_size(11.5)
                                                        .text_color(t("console.text_tertiary")),
                                                )
                                                .child(
                                                    text(format!("· {probe_text}"))
                                                        .text_size(11.5)
                                                        .text_color(probe_color),
                                                ),
                                        ),
                                ),
                        )
                        .child(
                            row()
                                .gap(6.)
                                .items_center()
                                .shrink_0()
                                .child(
                                    button()
                                        .px(8.)
                                        .py(4.)
                                        .rounded(5.)
                                        .border(1.)
                                        .border_color(border_strong())
                                        .bg(t("console.raised"))
                                        .cursor(Cursor::Pointer)
                                        .hover(|s| s.bg(t("console.overlay")))
                                        .on_click({
                                            let on_probe = on_probe.clone();
                                            let env_id = env_id.clone();
                                            move || on_probe(env_id.clone())
                                        })
                                        .child(
                                            text("Test")
                                                .text_size(11.5)
                                                .text_color(t("console.text_secondary")),
                                        ),
                                )
                                .child(
                                    button()
                                        .px(8.)
                                        .py(4.)
                                        .rounded(5.)
                                        .border(1.)
                                        .border_color(border_strong())
                                        .bg(t("console.raised"))
                                        .cursor(Cursor::Pointer)
                                        .hover(|s| s.bg(t("console.overlay")))
                                        .on_click({
                                            let on_edit = on_edit.clone();
                                            let env_id = env_id.clone();
                                            move || on_edit(env_id.clone())
                                        })
                                        .child(
                                            text("Edit")
                                                .text_size(11.5)
                                                .text_color(t("console.text_secondary")),
                                        ),
                                )
                                .child(
                                    button()
                                        .px(6.)
                                        .py(4.)
                                        .rounded(5.)
                                        .cursor(Cursor::Pointer)
                                        .hover(|s| s.bg(t("console.overlay_strong")))
                                        .on_click({
                                            let on_remove = on_remove.clone();
                                            let env_id = env_id.clone();
                                            move || on_remove(env_id.clone())
                                        })
                                        .child(
                                            row()
                                                .text_color(t("console.text_ghost"))
                                                .child(app_icon(
                                                    IconName::TrashBinMinimalistic,
                                                    13.,
                                                )),
                                        ),
                                ),
                        )
                },
            )))
    }
}

// ---------------------------------------------------------------------------
// Server modals
// ---------------------------------------------------------------------------

/// The add/edit server modal.
pub struct ServerModal {
    /// True when an existing server is being edited.
    pub is_edit: bool,
    pub name_input: Signal<String>,
    pub host_input: Signal<String>,
    /// The pairing code, redeemed for this device's own credential.
    pub code_input: Signal<String>,
    pub probe_state: ProbeState,
    /// The server's failure text, shown verbatim.
    pub error: Option<String>,
    pub on_close: Rc<dyn Fn()>,
    pub on_probe: Rc<dyn Fn()>,
    pub on_save: Rc<dyn Fn()>,
}

impl ServerModal {
    pub fn modal(&self) -> Modal {
        let (probe_text, probe_color) = match self.probe_state {
            ProbeState::Ok => ("Connected successfully", t("console.accent")),
            ProbeState::Reconnecting => ("Reconnecting...", warning()),
            ProbeState::Failed => ("Could not reach server", danger()),
            ProbeState::Probing => ("Testing connection...", t("console.accent")),
            ProbeState::Unknown => (
                "Click Test to verify connection",
                t("console.text_ghost"),
            ),
        };

        // The fields scroll inside the card: on a short window the
        // buttons below have to stay reachable.
        let mut body = column().gap(12.);
        // The name is only editable for a server that already exists:
        // a new one is named after the server it pairs with.
        if self.is_edit {
            body = body.child(labeled_field("Environment Name", &self.name_input));
        }
        body = body
            .child(labeled_field(
                "Host (e.g. 192.168.1.50:3000)",
                &self.host_input,
            ))
            .child(labeled_field(
                "Pairing code (from 'console pair' on the server)",
                &self.code_input,
            ));
        if let Some(error) = &self.error {
            body = body.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(danger()),
            );
        }

        // The action row: probe status on the left, Cancel/Test/Save on the
        // right. The shell draws the title bar and backdrop; only the body
        // and footer are this modal's own.
        let footer = row()
            .items_center()
            .justify_between()
            .child(
                row()
                    .gap(6.)
                    .items_center()
                    .child(status_dot(probe_color))
                    .child(text(probe_text).text_size(11.5).text_color(probe_color)),
            )
            .child(
                row()
                    .gap(8.)
                    .items_center()
                    .child(
                        button()
                            .px(8.)
                            .py(4.)
                            .rounded(5.)
                            .border(1.)
                            .border_color(border_strong())
                            .bg(t("console.raised"))
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(t("console.overlay")))
                            .on_click({ let f = self.on_probe.clone(); move || f() })
                            .child(
                                text("Test connection")
                                    .text_size(11.5)
                                    .text_color(t("console.text")),
                            ),
                    )
                    .child(
                        button()
                            .px(8.)
                            .py(4.)
                            .rounded(5.)
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(t("console.overlay")))
                            .on_click({ let f = self.on_close.clone(); move || f() })
                            .child(
                                text("Cancel")
                                    .text_size(11.5)
                                    .text_color(t("console.text_secondary")),
                            ),
                    )
                    .child(
                        button()
                            .px(10.)
                            .py(4.)
                            .rounded(5.)
                            .bg(t("console.accent"))
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.opacity(0.9))
                            .on_click({ let f = self.on_save.clone(); move || f() })
                            .child(
                                text(if self.is_edit { "Save" } else { "Add" })
                                    .text_size(11.5)
                                    .font_weight(500)
                                    .text_color(on_inverse()),
                            ),
                    ),
            );

        Modal {
            title: if self.is_edit {
                "Edit Server".to_string()
            } else {
                "Add Server".to_string()
            },
            width: 520.0,
            content: body,
            footer,
            on_close: self.on_close.clone(),
        }
    }
}

/// The "pair a phone" modal: a pairing code the phone app accepts. The GPUI
/// original also drew the grant's QR code; zgx 0.2.1 exposes no PNG decoder,
/// so the code itself is what the phone can type.
pub struct PairDeviceModal {
    /// The grant waiting to be redeemed.
    pub grant: Option<PairingGrantData>,
    /// This device's record on the server, when it is paired.
    pub this_device: Option<ServerDevice>,
    /// The server's failure text, shown verbatim.
    pub error: Option<String>,
    pub on_close: Rc<dyn Fn()>,
    pub on_refresh: Rc<dyn Fn()>,
    /// Forget this device's own credential.
    pub on_unpair: Rc<dyn Fn()>,
}

impl PairDeviceModal {
    pub fn modal(&self) -> Modal {
        let mut body = column()
            .gap(12.)
            .child(
                text("Scan this with the Console app. It works once.")
                    .text_size(12.)
                    .text_wrap(true)
                    .text_color(t("console.text_secondary")),
            )
            .child(
                row()
                    .justify_center()
                    .child(
                        div()
                            .p(10.)
                            .rounded(8.)
                            .bg(Themed::Value(rgb(0xFFFFFF)))
                            .items_center()
                            .justify_center()
                            .child(
                                text("QR code unavailable in this port")
                                    .text_size(11.)
                                    .text_color(rgb(0x242424)),
                            ),
                    ),
            );

        if let Some(grant) = &self.grant {
            body = body.child(
                column()
                    .gap(4.)
                    .child(
                        text("Or type this code")
                            .text_size(11.5)
                            .font_weight(500)
                            .text_color(t("console.text_secondary")),
                    )
                    .child(
                        text(grant.grant.clone())
                            .text_size(16.)
                            .font_weight(600)
                            .text_color(t("console.text")),
                    ),
            );
        } else {
            body = body.child(
                text("Making a code...")
                    .text_size(12.)
                    .text_color(t("console.text_secondary")),
            );
        }

        if let Some(error) = &self.error {
            body = body.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(danger()),
            );
        }

        // "Unpair this device" belongs to this modal's own state, so it sits
        // above the action row; the shell's footer slot holds both.
        let mut footer_wrapper = column().gap(12.);
        if self.this_device.is_some() {
            footer_wrapper = footer_wrapper.child(
                button()
                    .px(8.)
                    .py(4.)
                    .rounded(5.)
                    .border(1.)
                    .border_color(border_strong())
                    .bg(t("console.raised"))
                    .cursor(Cursor::Pointer)
                    .hover(|s| s.bg(t("console.overlay")))
                    .on_click({ let f = self.on_unpair.clone(); move || f() })
                    .child(
                        text("Unpair this device")
                            .text_size(11.5)
                            .text_color(t("console.text_secondary")),
                    ),
            );
        }

        footer_wrapper = footer_wrapper.child(
            row()
                .items_center()
                .justify_end()
                .gap(8.)
                .child(
                    button()
                        .px(8.)
                        .py(4.)
                        .rounded(5.)
                        .border(1.)
                        .border_color(border_strong())
                        .bg(t("console.raised"))
                        .cursor(Cursor::Pointer)
                        .hover(|s| s.bg(t("console.overlay")))
                        .on_click({ let f = self.on_refresh.clone(); move || f() })
                        .child(
                            text("Make a new code")
                                .text_size(11.5)
                                .text_color(t("console.text")),
                        ),
                )
                .child(
                    button()
                        .px(10.)
                        .py(4.)
                        .rounded(5.)
                        .bg(t("console.accent"))
                        .cursor(Cursor::Pointer)
                        .hover(|s| s.opacity(0.9))
                        .on_click({ let f = self.on_close.clone(); move || f() })
                        .child(
                            text("Done")
                                .text_size(11.5)
                                .font_weight(500)
                                .text_color(on_inverse()),
                        ),
                ),
        );

        Modal {
            title: "Pair a Phone".to_string(),
            width: 360.0,
            content: body,
            footer: footer_wrapper,
            on_close: self.on_close.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// API-key provider section
// ---------------------------------------------------------------------------

/// A provider whose credential is a key the user pastes once, rather than an
/// OAuth session the server renews. Rendered in place of the login button when
/// the catalog reports `auth_method == "api-key"`.
///
/// Three states, because the third one matters:
///  - no key: the provider still works on its free tier, so the row says so
///    rather than implying something is broken;
///  - key stored: "Using your API key";
///  - key from the server's environment: removing it here cannot take effect,
///    so no remove button is offered — one that appeared to work and changed
///    nothing would be worse than none.
///
/// The key is read out of the input at submit time and handed to the caller,
/// which drops it; nothing on this side keeps a copy.
pub struct ApiKeyProviderSection {
    pub provider_id: String,
    pub display_name: String,
    pub description: String,
    pub status: Option<ProviderCredentialStatus>,
    /// True while the key is being saved or removed.
    pub busy: bool,
    /// Whether the key input is showing.
    pub form_open: bool,
    /// Server-authored failure text, displayed verbatim.
    pub error: Option<String>,
    /// The typed key, read at submit time.
    pub key_input: Signal<String>,
    pub on_toggle_form: Rc<dyn Fn()>,
    pub on_submit: Rc<dyn Fn(String)>,
    pub on_remove: Rc<dyn Fn()>,
}

/// What a key row should say and offer, derived from the server's status.
///
/// Split out of the render fn because the interesting part is not drawing it:
/// it is that "a key is configured" and "a key is configured *here*" are
/// different claims. A key from the server's environment survives a remove, so
/// `can_remove` is false even though `configured` is true — a disconnect button
/// that appeared to work and changed nothing would be worse than none.
#[derive(Debug, PartialEq, Eq)]
pub struct KeyRowState {
    pub configured: bool,
    pub from_env: bool,
    /// True only when this client can actually take the key away.
    pub can_remove: bool,
    pub status_text: &'static str,
}

impl KeyRowState {
    pub fn from_status(status: Option<&ProviderCredentialStatus>, busy: bool) -> Self {
        // Both fields are explicit-presence on the wire. The server always
        // sends `configured`, but an absent key must read as "not configured"
        // rather than being treated as true.
        let configured = status.and_then(|s| s.configured) == Some(true);
        let from_env = status.and_then(|s| s.source.as_deref()) == Some("env");

        let status_text = if busy {
            "Saving..."
        } else if from_env {
            "Using API key from server environment"
        } else if configured {
            "Using your API key"
        } else {
            "Using the free tier"
        };

        Self {
            configured,
            from_env,
            can_remove: configured && !from_env,
            status_text,
        }
    }
}

impl ApiKeyProviderSection {
    pub fn view(&self) -> View {
        let state = KeyRowState::from_status(self.status.as_ref(), self.busy);
        let configured = state.configured;
        let status_color = if configured {
            t("console.accent")
        } else {
            t("console.text_ghost")
        };

        let mut row = column()
            .p(12.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .gap(10.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .gap(10.)
                            .items_center()
                            .child(status_dot(status_color))
                            .child(
                                column()
                                    .gap(2.)
                                    .child(
                                        text(self.display_name.clone())
                                            .text_size(13.5)
                                            .font_weight(500)
                                            .text_color(t("console.text")),
                                    )
                                    .child(
                                        text(state.status_text)
                                            .text_size(11.5)
                                            .text_color(t("console.text_tertiary")),
                                    ),
                            ),
                    )
                    .child(
                        row()
                            .gap(8.)
                            .items_center()
                            // An env-supplied key is not ours to remove.
                            .children(state.can_remove.then(|| {
                                ghost_button("Remove", { let f = self.on_remove.clone(); move || f() })
                            }))
                            .child(ghost_button(
                                if configured { "Replace" } else { "Add key" },
                                { let f = self.on_toggle_form.clone(); move || f() },
                            )),
                    ),
            );

        if !self.description.is_empty() {
            row = row.child(
                text(self.description.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(t("console.text_tertiary")),
            );
        }

        // A failed credentials fetch renders as "Add key" — indistinguishable
        // from "no key stored" unless the failure is shown even with the
        // form closed.
        if let Some(error) = &self.error {
            row = row.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(t("console.text_secondary")),
            );
        }

        if self.form_open {
            row = row
                .child(
                    text_input("API key", self.key_input.clone())
                        .w_full()
                        .p(6.)
                        .rounded(6.)
                        .border(1.)
                        .border_color(t("console.border"))
                        .bg(t("console.canvas"))
                        .text_size(12.)
                        .text_color(t("console.text")),
                )
                .child(
                    accent_button("Save", {
                        let on_submit = self.on_submit.clone();
                        let key_input = self.key_input.clone();
                        move || {
                            // Read the key out of the input at click time and
                            // hand ownership to the caller, which drops it once
                            // the request completes.
                            let key = key_input.get().trim().to_string();
                            if !key.is_empty() {
                                on_submit(key);
                            }
                        }
                    }),
                );
        }

        row
    }
}

// ---------------------------------------------------------------------------
// GitHub section
// ---------------------------------------------------------------------------

/// GitHub account row for the Providers settings page.
///
/// Deliberately separate from the LLM provider rows above it. Those
/// authenticate through a browser OAuth flow; GitHub uses a pasted personal
/// access token, because its token exists for the git CLI on the server host
/// (private repos) rather than for chat. The two flows have nothing else in
/// common, and merging them would imply a browser round-trip that a PAT does
/// not need.
///
/// The token is held only in the input signal while it is being submitted,
/// then cleared. Nothing here retains it.
pub struct GitHubSection {
    pub status: Option<GitHubAuthStatus>,
    /// True while a PAT is being validated or a disconnect is in flight.
    pub busy: bool,
    /// Whether the token input is showing.
    pub form_open: bool,
    /// Server-authored failure text, displayed verbatim.
    pub error: Option<String>,
    /// The typed token, read at submit time.
    pub token_input: Signal<String>,
    pub on_toggle_form: Rc<dyn Fn()>,
    pub on_submit: Rc<dyn Fn(String)>,
    pub on_disconnect: Rc<dyn Fn()>,
}

impl GitHubSection {
    pub fn view(&self) -> View {
        // `connected` is an optional bool on the wire: the server always sends
        // it, but an absent key must read as "not connected" rather than
        // panicking on an unwrap.
        let connected = self.status.as_ref().and_then(|s| s.connected) == Some(true);
        let username = self
            .status
            .as_ref()
            .and_then(|s| s.username.clone())
            .filter(|u| !u.trim().is_empty());
        let scopes = self
            .status
            .as_ref()
            .map(|s| s.scopes.clone())
            .unwrap_or_default();

        let busy = self.busy;
        let form_open = self.form_open;

        let status_text = if busy {
            "Working...".to_string()
        } else if connected {
            match &username {
                Some(name) => format!("Connected as @{name}"),
                None => "Connected".to_string(),
            }
        } else {
            "Not connected".to_string()
        };

        // Scopes are only worth a second line when there are any; a
        // fine-grained token legitimately returns none.
        let detail_text = if connected && !scopes.is_empty() {
            format!("Scopes: {}", scopes.join(", "))
        } else if connected {
            "Used by git to clone private repositories.".to_string()
        } else {
            "Add a personal access token so git can clone private repositories.".to_string()
        };

        let status_color = if busy || connected {
            t("console.accent")
        } else {
            t("console.text_ghost")
        };

        let mut action = ghost_button(
            if busy {
                "Working..."
            } else if connected {
                "Disconnect"
            } else if form_open {
                "Cancel"
            } else {
                "Connect"
            },
            {
                let busy = busy;
                let connected = connected;
                let on_disconnect = self.on_disconnect.clone();
                let on_toggle_form = self.on_toggle_form.clone();
                move || {
                    if busy {
                        return;
                    }
                    if connected {
                        on_disconnect();
                    } else {
                        on_toggle_form();
                    }
                }
            },
        );
        if !busy {
            // No pointer and no hover while a request is in flight: a
            // live-looking button that ignores clicks reads as a dropped click.
            action = action.hover(|s| s.bg(t("console.overlay")));
        }
        if busy {
            action = action.opacity(0.5);
        }

        let mut section = column()
            .gap(16.)
            // Section heading, matching the "AI Providers" block above so the
            // two read as siblings rather than one being nested inside the
            // other.
            .child(page_header(
                "GitHub",
                "Lets this backend clone private repositories over HTTPS or SSH.",
            ))
            .child(
                column()
                    .p(12.)
                    .rounded(8.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.surface"))
                    .gap(10.)
                    .child(
                        row()
                            .items_center()
                            .justify_between()
                            .child(
                                row()
                                    .gap(10.)
                                    .items_center()
                                    .child(status_dot(status_color))
                                    .child(
                                        column()
                                            .gap(2.)
                                            .child(
                                                text(status_text)
                                                    .text_size(13.5)
                                                    .font_weight(500)
                                                    .text_color(t("console.text")),
                                            )
                                            .child(
                                                text(detail_text)
                                                    .text_size(11.5)
                                                    .text_wrap(true)
                                                    .text_color(t("console.text_tertiary")),
                                            ),
                                    ),
                            )
                            // Connected shows Disconnect; otherwise Connect
                            // toggles the token form. Never both.
                            .child(action),
                    ),
            );

        section = section.child(self.form_area());
        // Outside the form, errors still surface (e.g. a failed
        // disconnect) — otherwise the failure would be silent.
        if !form_open
            && let Some(error) = &self.error
        {
            section = section.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(t("console.text_secondary")),
            );
        }

        section
    }

    /// Token input + submit button, shown only while the form is open.
    fn form_area(&self) -> View {
        if !(self.form_open && {
            let connected = self.status.as_ref().and_then(|s| s.connected) == Some(true);
            !connected
        }) {
            return div();
        }

        let mut body = column().gap(8.).child(
            text_input("Personal access token", self.token_input.clone())
                .w_full()
                .p(6.)
                .rounded(6.)
                .border(1.)
                .border_color(t("console.border"))
                .bg(t("console.canvas"))
                .text_size(12.)
                .text_color(t("console.text")),
        );

        body = body.child(accent_button("Connect", {
            let on_submit = self.on_submit.clone();
            let token_input = self.token_input.clone();
            move || {
                // Read the token out of the input at click time and hand
                // ownership to the caller, which drops it once the request
                // completes. Nothing here keeps a copy.
                on_submit(token_input.get());
            }
        }));

        if let Some(error) = &self.error {
            body = body.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(t("console.text_secondary")),
            );
        }
        body
    }
}

// ---------------------------------------------------------------------------
// Speech-to-text section
// ---------------------------------------------------------------------------

/// Speech-to-text account rows for the Providers settings page.
///
/// Deliberately separate from the LLM provider rows above it. Those
/// authenticate through a browser OAuth flow; speech-to-text stores a
/// Cloudflare or Groq key on the server for transcription. The two flows have
/// nothing else in common, and merging them would imply a browser round-trip
/// that a pasted key does not need.
///
/// The key is entered in [`SttConfigModal`] — a modal, not an inline form —
/// because the provider choice and labelled fields read better as a dialog.
/// Neither input is held anywhere after submission: both are cleared as soon
/// as Connect is clicked, and the status payload never carries a key.
///
/// An environment-supplied account is not ours to remove; its row hides the
/// replace action, like the API-key rows do.
pub fn stt_provider_name(provider: &str) -> &'static str {
    if provider == "groq" {
        "Groq"
    } else {
        "Cloudflare"
    }
}

pub struct SttSection {
    pub status: Option<SttStatus>,
    /// True while a credential is being saved, switched or removed.
    pub busy: bool,
    /// Server-authored failure text for a disconnect, shown verbatim.
    /// Submit errors render inside the modal instead.
    pub error: Option<String>,
    /// Opens the connect sheet with the chosen provider preselected.
    pub on_connect: Rc<dyn Fn(String)>,
    /// Removes every stored STT credential; environment credentials survive.
    pub on_disconnect: Rc<dyn Fn()>,
    /// Switches the active provider without resending its key.
    pub on_use: Rc<dyn Fn(String)>,
}

impl SttSection {
    pub fn view(&self) -> View {
        // `configured` is an optional bool on the wire: the server always
        // sends it, but an absent key must read as "not connected" rather
        // than panicking on an unwrap.
        let configured = self.status.as_ref().and_then(|s| s.configured) == Some(true);
        let accounts = self
            .status
            .as_ref()
            .map(|s| s.accounts.clone())
            .unwrap_or_default();
        let model = self
            .status
            .as_ref()
            .map(|s| s.model.clone())
            .unwrap_or_default();
        let active = accounts.iter().find(|account| account.active);
        let active_provider = active.map(|account| account.provider.clone());
        let from_env = active.and_then(|account| account.source.as_deref()) == Some("env");

        let busy = self.busy;
        let on_connect = self.on_connect.clone();
        let on_use = self.on_use.clone();

        let status_text = if busy {
            "Working...".to_string()
        } else if configured {
            "Connected".to_string()
        } else {
            "Not connected".to_string()
        };

        let detail_text = if configured && from_env {
            "Configured through the server environment.".to_string()
        } else if configured {
            let name = active_provider
                .as_deref()
                .map(stt_provider_name)
                .unwrap_or("a provider");
            format!("Active: {name} — transcribes recordings with {model}.")
        } else {
            "Add a Cloudflare or Groq credential to dictate recordings into text.".to_string()
        };

        let status_color = if busy || configured {
            t("console.accent")
        } else {
            t("console.text_ghost")
        };

        let card = column()
            .p(12.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .gap(10.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .gap(10.)
                            .items_center()
                            .child(status_dot(status_color))
                            .child(
                                column()
                                    .gap(2.)
                                    .child(
                                        text(status_text)
                                            .text_size(13.5)
                                            .font_weight(500)
                                            .text_color(t("console.text")),
                                    )
                                    .child(
                                        text(detail_text)
                                            .text_size(11.5)
                                            .text_wrap(true)
                                            .text_color(t("console.text_tertiary")),
                                    ),
                            ),
                    )
                    .child(if busy || (configured && from_env) {
                        div()
                    } else if configured {
                        ghost_button("Disconnect all", { let f = self.on_disconnect.clone(); move || f() })
                    } else {
                        ghost_button("Connect", {
                            let on_connect = on_connect.clone();
                            move || on_connect("cloudflare".to_string())
                        })
                    }),
            )
            .children(accounts.iter().enumerate().map(|(index, account)| {
                let provider = account.provider.clone();
                let name = stt_provider_name(&provider);
                let is_env = account.source.as_deref() == Some("env");
                let is_active = account.active;

                let account_row = row()
                    .items_center()
                    .justify_between()
                    .gap(8.)
                    .pt(if index == 0 { 2. } else { 8. })
                    .child(
                        row()
                            .gap(8.)
                            .items_center()
                            .child(text(name).text_size(12.5).text_color(t("console.text")))
                            .children(is_env.then(|| {
                                text("Environment")
                                    .text_size(10.)
                                    .text_color(t("console.text_tertiary"))
                            }))
                            .children(is_active.then(|| {
                                text("ACTIVE")
                                    .text_size(10.)
                                    .font_weight(600)
                                    .px(5.)
                                    .py(1.)
                                    .rounded(4.)
                                    .bg(t("console.overlay_strong"))
                                    .text_color(t("console.accent"))
                            })),
                    )
                    .child(
                        row()
                            .gap(10.)
                            .items_center()
                            .children((!is_active).then(|| {
                                text_action(
                                    if busy { "Using..." } else { "Use" },
                                    if busy {
                                        t("console.text_ghost")
                                    } else {
                                        t("console.text_secondary")
                                    },
                                    {
                                        let on_use = on_use.clone();
                                        let provider = provider.clone();
                                        move || {
                                            if !busy {
                                                on_use(provider.clone());
                                            }
                                        }
                                    },
                                )
                            }))
                            .children((!is_env && !busy).then(|| {
                                text_action("Replace", t("console.text_secondary"), {
                                    let on_connect = on_connect.clone();
                                    let provider = provider.clone();
                                    move || on_connect(provider.clone())
                                })
                            })),
                    );
                account_row
            }));

        let mut section = column()
            .gap(16.)
            .child(page_header(
                "Speech to Text",
                "Transcribes recordings with a server-side Whisper model from Cloudflare or Groq.",
            ))
            .child(card);
        if let Some(error) = &self.error {
            section = section.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(t("console.text_secondary")),
            );
        }
        section
    }
}

/// The Connect dialog, rendered in the shared settings modal shell above the
/// whole window. Both inputs arrive empty each time it opens; on Connect the
/// caller reads them, hands them to the server, and clears them.
pub struct SttConfigModal {
    pub provider: String,
    pub on_provider: Rc<dyn Fn(String)>,
    pub account_input: Signal<String>,
    pub key_input: Signal<String>,
    pub busy: bool,
    pub error: Option<String>,
    pub on_close: Rc<dyn Fn()>,
    pub on_save: Rc<dyn Fn()>,
}

impl SttConfigModal {
    pub fn modal(&self) -> Modal {
        let provider = self.provider.clone();
        let is_cloudflare = provider == "cloudflare";

        let tab = |id: &'static str, label: &'static str, selected: bool| {
            let value = id.to_string();
            let on_provider = self.on_provider.clone();
            button()
                .px(10.)
                .py(4.)
                .rounded(5.)
                .bg(if selected {
                    t("console.overlay_strong")
                } else {
                    t("console.raised")
                })
                .cursor(Cursor::Pointer)
                .hover(|s| s.bg(t("console.overlay")))
                .on_click(move || on_provider(value.clone()))
                .child(
                    text(label)
                        .text_size(11.5)
                        .font_weight(500)
                        .text_color(if selected {
                            t("console.accent")
                        } else {
                            t("console.text_secondary")
                        }),
                )
        };

        let mut content = column()
            .gap(10.)
            .child(
                row().gap(8.).child(tab(
                    "cloudflare",
                    "Cloudflare",
                    is_cloudflare,
                ))
                .child(tab("groq", "Groq", !is_cloudflare)),
            );
        if is_cloudflare {
            content = content.child(labeled_field(
                "Cloudflare account ID",
                &self.account_input,
            ));
            content = content.child(labeled_field("Cloudflare API token", &self.key_input));
        } else {
            content = content.child(labeled_field("Groq API key", &self.key_input));
        }
        content = content.child(
            text(
                "Stored on this server only. The key is never shown again — to replace it, connect again with the same provider.",
            )
            .text_size(11.)
            .text_wrap(true)
            .text_color(t("console.text_tertiary")),
        );
        if let Some(error) = &self.error {
            content = content.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(danger()),
            );
        }

        let footer = row()
            .items_center()
            .justify_end()
            .gap(8.)
            .child(
                button()
                    .px(10.)
                    .py(4.)
                    .rounded(5.)
                    .border(1.)
                    .border_color(border_strong())
                    .bg(t("console.raised"))
                    .cursor(Cursor::Pointer)
                    .hover(|s| s.bg(t("console.overlay")))
                    .on_click({ let f = self.on_close.clone(); move || f() })
                    .child(
                        text("Cancel")
                            .text_size(11.5)
                            .text_color(t("console.text_secondary")),
                    ),
            )
            .child(
                button()
                    .px(10.)
                    .py(4.)
                    .rounded(5.)
                    .cursor(Cursor::Pointer)
                    .bg(if self.busy {
                        Themed::Value(Color(0, 0, 0, 0))
                    } else {
                        t("console.accent")
                    })
                    .hover(|s| {
                        if self.busy {
                            s
                        } else {
                            s.opacity(0.9)
                        }
                    })
                    .on_click({
                        let busy = self.busy;
                        let on_save = self.on_save.clone();
                        move || {
                            if !busy {
                                on_save();
                            }
                        }
                    })
                    .child(
                        text(if self.busy { "Connecting..." } else { "Connect" })
                            .text_size(11.5)
                            .font_weight(500)
                            .text_color(on_inverse()),
                    ),
            );

        Modal {
            title: "Connect Speech to Text".to_string(),
            width: 420.0,
            content,
            footer,
            on_close: self.on_close.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Providers page
// ---------------------------------------------------------------------------

pub struct ProvidersPage {
    pub providers: Rc<[ProviderCatalogEntry]>,
    pub auth_status: Option<AuthStatusResponse>,
    pub logging_in: Rc<std::collections::HashSet<String>>,
    pub on_login: Rc<dyn Fn(String)>,
    /// (provider, account id) a Use or Remove click is mutating right now, so
    /// that row's buttons read in-flight instead of firing duplicates.
    pub account_busy: Option<(String, String)>,
    /// The account the most recent OAuth callback landed in, as
    /// (provider, id). Highlighted so a re-login that lands in a NEW account
    /// is visible immediately. Cleared when the next login starts.
    pub recent_login_account: Option<(String, String)>,
    pub on_account_use: Rc<dyn Fn(String, String)>,
    pub on_account_remove: Rc<dyn Fn(String, String)>,
    /// (provider, account id, current display name): opens the rename
    /// dialog. The dialog itself renders above the whole window (built by
    /// the settings window), like the server modals.
    pub on_account_rename: Rc<dyn Fn(String, String, String)>,
    /// (provider, server-authored failure text) for the last account
    /// mutation failure, shown verbatim on that provider's card.
    pub account_error: Option<(String, String)>,
    /// (provider, text) for the last OAuth sign-in failure, shown verbatim on
    /// that provider's card.
    pub login_error: Option<(String, String)>,
    /// (provider, authorize URL) for the in-flight sign-in. Rendered as a
    /// "Copy sign-in link" action so a misbehaving system browser opener can
    /// be worked around by pasting the link manually.
    pub login_url: Option<(String, String)>,
    pub on_copy_login_url: Rc<dyn Fn(String)>,
    /// GitHub git-credential state. Rendered below the LLM providers as a
    /// sibling section — GitHub is not a chat provider and authenticates by
    /// token, not OAuth.
    pub github: Option<GitHubSection>,
    /// Speech-to-text credential state. Rendered below GitHub as a sibling
    /// section — it is a server-side Whisper credential, not a chat provider.
    pub stt: Option<SttSection>,
    /// Providers that authenticate by a pasted API key, in catalog order.
    /// Each carries its own form state and callbacks, keyed by provider id.
    pub api_keys: Vec<ApiKeyProviderSection>,
}

/// What an account row shows instead of the raw email: its label when the
/// user named it, else the local part of the email — readable, and the full
/// address never renders unless the user typed it as a name themselves.
fn account_display(account: &ProviderAccount) -> String {
    if let Some(label) = account.label.clone().filter(|l| !l.is_empty()) {
        return label;
    }
    if let Some(local) = account
        .email
        .clone()
        .filter(|e| !e.is_empty())
        .and_then(|email| email.split('@').next().map(str::to_string))
        .filter(|local| !local.is_empty())
    {
        return local;
    }
    account.id.clone()
}

#[allow(clippy::too_many_arguments)]
fn account_row(
    provider: &str,
    account: &ProviderAccount,
    is_active: bool,
    highlighted: bool,
    busy: bool,
    on_use: &Rc<dyn Fn(String, String)>,
    on_remove: &Rc<dyn Fn(String, String)>,
    on_rename: &Rc<dyn Fn(String, String, String)>,
) -> View {
    let account_id = account.id.clone();
    let display = account_display(account);
    let is_env = account.env.unwrap_or(false);

    let mut entry = row()
        .items_center()
        .justify_between()
        .px(8.)
        .py(5.)
        .rounded(6.)
        .bg(if highlighted {
            t("console.overlay_strong")
        } else {
            inset()
        })
        .gap(8.)
        .child(
            row()
                .gap(8.)
                .items_center()
                .child(text(display.clone()).text_size(12.).text_color(t("console.text")))
                // The synthetic stand-in for an environment-token login (plan
                // §4.4): it always owns the provider while present, so a Use
                // button would lie.
                .children(is_env.then(|| {
                    text("Environment token")
                        .text_size(10.)
                        .text_color(t("console.text_tertiary"))
                }))
                .children(is_active.then(|| {
                    text("ACTIVE")
                        .text_size(10.)
                        .font_weight(600)
                        .px(6.)
                        .py(1.)
                        .rounded(4.)
                        .bg(t("console.overlay_strong"))
                        .text_color(t("console.accent"))
                })),
        );

    if !is_env {
        let provider = provider.to_string();
        entry = entry.child(
            row()
                .gap(10.)
                .items_center()
                .children((!is_active).then(|| {
                    text_action(
                        if busy { "Using..." } else { "Use" },
                        if busy {
                            t("console.text_ghost")
                        } else {
                            t("console.text_secondary")
                        },
                        {
                            let on_use = on_use.clone();
                            let provider = provider.clone();
                            let account_id = account_id.clone();
                            move || on_use(provider.clone(), account_id.clone())
                        },
                    )
                }))
                // Rename works on the active account too: labels are
                // display-only, so they never interfere with pinning.
                .child(text_action("Rename", t("console.text_secondary"), {
                    let on_rename = on_rename.clone();
                    let provider = provider.clone();
                    let account_id = account_id.clone();
                    let display = display.clone();
                    move || on_rename(provider.clone(), account_id.clone(), display.clone())
                }))
                .child(text_action(
                    if busy { "Removing..." } else { "Remove" },
                    t("console.text_secondary"),
                    {
                        let on_remove = on_remove.clone();
                        let provider = provider.clone();
                        let account_id = account_id.clone();
                        move || on_remove(provider.clone(), account_id.clone())
                    },
                )),
        );
    }
    entry
}

impl ProvidersPage {
    pub fn view(&self) -> View {
        let on_login = self.on_login.clone();
        let on_copy_login_url = self.on_copy_login_url.clone();

        column()
            .gap(16.)
            .child(page_header(
                "AI Providers",
                "Manage provider credentials and authentication for LLM agents.",
            ))
            .child(column().gap(10.).children(
                self.providers
                    .iter()
                    .filter(|p| p.auth_method != "none" && p.auth_method != "api-key")
                    .map(|provider| {
                        let provider_id = provider.name.clone();
                        let is_logging_in = self.logging_in.contains(&provider_id);
                        let prov_status = self
                            .auth_status
                            .as_ref()
                            .and_then(|st| auth_status_for(st, &provider_id));

                        let is_logged_in = prov_status.is_some_and(|s| s.logged_in);
                        // "Connected as …" shows the account's display
                        // name (label or email local part), never the raw
                        // email.
                        let active_name = prov_status
                            .and_then(|s| s.accounts.iter().find(|a| a.active.unwrap_or(false)))
                            .map(account_display);
                        let accounts = prov_status
                            .map(|s| s.accounts.clone())
                            .unwrap_or_default();
                        let any_active = accounts.iter().any(|a| a.active.unwrap_or(false));
                        // Switched-provider id matching: the catalog may
                        // say "openai"/"anthropic" for codex/claude while
                        // status and callbacks use the canonical ids, but
                        // both pages key on the same strings the server
                        // sends, so plain equality is right here.
                        let recent = self
                            .recent_login_account
                            .as_ref()
                            .filter(|(p, _)| p == &provider_id)
                            .map(|(_, id)| id.clone());
                        let row_busy = self
                            .account_busy
                            .as_ref()
                            .filter(|(p, _)| p == &provider_id)
                            .map(|(_, id)| id.clone());
                        let account_error = self
                            .account_error
                            .as_ref()
                            .filter(|(p, _)| p == &provider_id)
                            .map(|(_, text)| text.clone());
                        let login_error = self
                            .login_error
                            .as_ref()
                            .filter(|(p, _)| p == &provider_id)
                            .map(|(_, text)| text.clone());
                        // While a sign-in is in flight (or just failed) the
                        // authorize URL is still valid, so the row keeps a
                        // manual copy as a fallback for the system opener.
                        let copy_link = if is_logging_in || login_error.is_some() {
                            self.login_url
                                .as_ref()
                                .filter(|(p, _)| p == &provider_id)
                                .map(|(_, url)| url.clone())
                        } else {
                            None
                        };

                        let status_text = if is_logging_in {
                            "Authenticating...".to_string()
                        } else if is_logged_in {
                            if let Some(name) = active_name {
                                format!("Connected as {name}")
                            } else {
                                "Connected".to_string()
                            }
                        } else {
                            "Not connected".to_string()
                        };

                        let status_color = if is_logging_in || is_logged_in {
                            t("console.accent")
                        } else {
                            t("console.text_ghost")
                        };

                        let mut card = column()
                            .p(12.)
                            .rounded(8.)
                            .border(1.)
                            .border_color(t("console.border"))
                            .bg(t("console.surface"))
                            .gap(10.);
                        if let Some(error) = &account_error {
                            card = card.child(
                                text(error.clone())
                                    .text_size(11.5)
                                    .text_wrap(true)
                                    .text_color(danger()),
                            );
                        }
                        if let Some(error) = &login_error {
                            card = card.child(
                                text(error.clone())
                                    .text_size(11.5)
                                    .text_wrap(true)
                                    .text_color(danger()),
                            );
                        }
                        card = card.child(
                            row()
                                .items_center()
                                .justify_between()
                                .child(
                                    row()
                                        .gap(10.)
                                        .items_center()
                                        .child(status_dot(status_color))
                                        .child(
                                            column()
                                                .gap(2.)
                                                .child(
                                                    text(provider.display_name.clone())
                                                        .text_size(13.5)
                                                        .font_weight(500)
                                                        .text_color(t("console.text")),
                                                )
                                                .child(
                                                    text(status_text)
                                                        .text_size(11.5)
                                                        .text_color(t("console.text_tertiary")),
                                                ),
                                        ),
                                )
                                .child(
                                    row()
                                        .gap(10.)
                                        .items_center()
                                        // "+ Add account" uses the same
                                        // login flow: the callback
                                        // registers under the
                                        // provider's identity and
                                        // never steals active (§0).
                                        .child(text_action(
                                            if is_logging_in {
                                                "Authenticating..."
                                            } else {
                                                "+ Add account"
                                            },
                                            t("console.text_ghost"),
                                            {
                                                let on_add_click = on_login.clone();
                                                let add_pid = provider_id.clone();
                                                move || on_add_click(add_pid.clone())
                                            },
                                        ))
                                        .child(ghost_button(
                                            if is_logging_in {
                                                "Authenticating..."
                                            } else if is_logged_in {
                                                "Re-login"
                                            } else {
                                                "Login"
                                            },
                                            {
                                                let on_login_click = on_login.clone();
                                                let pid = provider_id.clone();
                                                move || on_login_click(pid.clone())
                                            },
                                        )),
                                ),
                        );
                        if let Some(url) = copy_link {
                            card = card.child(
                                row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(6.)
                                    .child(
                                        text("Browser didn't open the full link?")
                                            .text_size(11.)
                                            .text_color(t("console.text_tertiary")),
                                    )
                                    .child(text_action(
                                        "Copy sign-in link",
                                        t("console.accent"),
                                        {
                                            let on_copy_url = on_copy_login_url.clone();
                                            let url = url.clone();
                                            move || on_copy_url(url.clone())
                                        },
                                    )),
                            );
                        }
                        // Account list: every stored login for this
                        // provider, oldest first. A provider with
                        // rows but no ACTIVE account is disabled
                        // (zero-active rule, plan §0): no credential
                        // file, no fallback — so the card says so
                        // instead of pretending an old login works.
                        if !accounts.is_empty() {
                            let mut list = column().gap(4.);
                            if !any_active {
                                list = list.child(
                                    text("No account selected — choose one.")
                                        .text_size(11.5)
                                        .text_color(t("console.text_secondary")),
                                );
                            }
                            list = list.children(accounts.iter().map(|account| {
                                let is_active = account.active.unwrap_or(false);
                                let busy = row_busy
                                    .as_ref()
                                    .map(|id| id == &account.id)
                                    .unwrap_or(false);
                                let highlighted = recent
                                    .as_ref()
                                    .map(|id| id == &account.id)
                                    .unwrap_or(false);
                                account_row(
                                    &provider_id,
                                    account,
                                    is_active,
                                    highlighted,
                                    busy,
                                    &self.on_account_use,
                                    &self.on_account_remove,
                                    &self.on_account_rename,
                                )
                            }));
                            card = card.child(list);
                        }
                        card
                    }),
            ))
            // Pasted-key providers render as their own rows below the OAuth
            // ones. They are filtered out of the list above so they do not get
            // a Login button they cannot use.
            .child(
                column()
                    .gap(10.)
                    .children(self.api_keys.iter().map(|section| section.view())),
            )
            // GitHub sits below the LLM providers as a sibling section, not
            // inside the provider list: it is a git credential, not a chat
            // provider, and its auth method (pasted token) has no equivalent
            // among the catalog entries above.
            .children(
                self.github
                    .as_ref()
                    .map(|github| div().mt(8.).child(github.view())),
            )
            // Speech-to-text sits below GitHub as a sibling section for the
            // same reason.
            .children(
                self.stt
                    .as_ref()
                    .map(|stt| div().mt(8.).child(stt.view())),
            )
    }
}

/// The rename-account dialog, rendered in the shared settings modal shell.
/// The input arrives pre-seeded with the account's display name; Save hands
/// it to the caller (which issues the PATCH). A failed PATCH keeps the
/// dialog open with the server's error text visible, so the name the user
/// typed is still there to fix and resubmit.
pub struct RenameAccountModal {
    /// The account name being edited.
    pub input: Signal<String>,
    /// True while the rename PATCH is in flight: Save reads "Renaming...".
    pub busy: bool,
    /// Server-authored failure text for the last rename attempt, verbatim.
    pub error: Option<String>,
    pub on_close: Rc<dyn Fn()>,
    pub on_save: Rc<dyn Fn()>,
}

impl RenameAccountModal {
    pub fn modal(&self) -> Modal {
        let mut content = column()
            .gap(4.)
            .child(
                text("Account name")
                    .text_size(11.5)
                    .font_weight(500)
                    .text_color(t("console.text_secondary")),
            )
            .child(
                text_input("Account name", self.input.clone())
                    .w_full()
                    .p(6.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.canvas"))
                    .text_size(12.)
                    .text_color(t("console.text")),
            );
        if let Some(error) = &self.error {
            content = content.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(danger()),
            );
        }

        let footer = row()
            .items_center()
            .justify_end()
            .gap(8.)
            .child(
                button()
                    .px(10.)
                    .py(4.)
                    .rounded(5.)
                    .border(1.)
                    .border_color(border_strong())
                    .bg(t("console.raised"))
                    .cursor(Cursor::Pointer)
                    .hover(|s| s.bg(t("console.overlay")))
                    .on_click({ let f = self.on_close.clone(); move || f() })
                    .child(
                        text("Cancel")
                            .text_size(11.5)
                            .text_color(t("console.text_secondary")),
                    ),
            )
            .child(
                button()
                    .px(10.)
                    .py(4.)
                    .rounded(5.)
                    .cursor(Cursor::Pointer)
                    .bg(if self.busy {
                        Themed::Value(Color(0, 0, 0, 0))
                    } else {
                        t("console.accent")
                    })
                    .hover(|s| if self.busy { s } else { s.opacity(0.9) })
                    .on_click({
                        let busy = self.busy;
                        let on_save = self.on_save.clone();
                        move || {
                            if !busy {
                                on_save();
                            }
                        }
                    })
                    .child(
                        text(if self.busy { "Renaming..." } else { "Save" })
                            .text_size(11.5)
                            .font_weight(500)
                            .text_color(on_inverse()),
                    ),
            );

        Modal {
            title: "Rename Account".to_string(),
            width: 360.0,
            content,
            footer,
            on_close: self.on_close.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Usage page
// ---------------------------------------------------------------------------

pub struct UsagePage {
    pub reports: Option<Rc<HashMap<String, Option<UsageReport>>>>,
    pub providers: Rc<[ProviderCatalogEntry]>,
    pub auth_status: Option<AuthStatusResponse>,
    /// Pasted provider API keys, keyed by provider id. Only "is there a key"
    /// is read here — the key itself never reaches a client.
    pub credentials: Rc<HashMap<String, ProviderCredentialStatus>>,
    pub loading: bool,
    pub on_refresh: Rc<dyn Fn()>,
    pub on_login: Rc<dyn Fn(String)>,
}

impl UsagePage {
    pub fn view(&self) -> View {
        let is_loading = self.loading;

        column()
            .gap(16.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(page_header(
                        "AI Quota & Usage",
                        "Live quota tracking and rate limits across AI providers.",
                    ))
                    .child(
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
                            .on_click({ let f = self.on_refresh.clone(); move || f() })
                            .child(
                                row()
                                    .text_color(if is_loading {
                                        t("console.accent")
                                    } else {
                                        t("console.text_secondary")
                                    })
                                    .child(app_icon(IconName::Refresh, 13.)),
                            )
                            .child(
                                text(if is_loading { "Refreshing..." } else { "Refresh" })
                                    .text_size(12.)
                                    .font_weight(500)
                                    .text_color(t("console.text")),
                            ),
                    ),
            )
            .child(column().gap(12.).children(
                self.providers
                    .iter()
                    .filter(|p| {
                        matches!(p.name.as_str(), "antigravity" | "codex" | "claude" | "opencode")
                    })
                    .map(|provider| self.provider_card(provider, is_loading)),
            ))
    }

    fn provider_card(&self, provider: &ProviderCatalogEntry, is_loading: bool) -> View {
        let on_login = self.on_login.clone();
        let provider_id = provider.name.clone();
        let prov_status = self
            .auth_status
            .as_ref()
            .and_then(|st| auth_status_for(st, &provider_id));

        // A provider whose credential is a pasted key has no
        // OAuth session, so "signed in" means "a key is
        // configured" — the only thing the server reports.
        let uses_api_key = provider.auth_method == "api-key";
        let key_configured = self
            .credentials
            .get(&provider_id)
            .and_then(|c| c.configured)
            .unwrap_or(false);

        let is_logged_in = if uses_api_key {
            key_configured
        } else {
            prov_status.is_some_and(|s| s.logged_in)
        };
        let user_email = prov_status.and_then(|s| s.email.clone());

        let report_opt = self
            .reports
            .as_ref()
            .and_then(|map| map.get(&provider_id).cloned().flatten());

        let mut sorted_limits: Vec<UsageLimit> = report_opt
            .as_ref()
            .map(|r| r.limits.clone())
            .unwrap_or_default();

        // Sort most pressured first (lowest remaining fraction).
        // The server derives used_percent; remaining is its complement.
        sorted_limits.sort_by(|a, b| {
            let rem = |limit: &UsageLimit| {
                limit
                    .amount
                    .as_ref()
                    .and_then(|amt| amt.used_percent)
                    .map_or(100.0, |p| 100.0 - p)
            };
            rem(a)
                .partial_cmp(&rem(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let status_line = if uses_api_key {
            // A pasted key has no account behind it, so there is no
            // email to show.
            if is_logged_in {
                "Using your API key".to_string()
            } else {
                "No API key set".to_string()
            }
        } else if is_logged_in {
            if let Some(email) = user_email {
                format!("Connected as {email}")
            } else {
                "Connected".to_string()
            }
        } else {
            "Not connected".to_string()
        };

        let mut card = column()
            .p(14.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .gap(12.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .gap(10.)
                            .items_center()
                            .child(status_dot(if is_logged_in {
                                t("console.accent")
                            } else {
                                t("console.text_ghost")
                            }))
                            .child(
                                column()
                                    .gap(2.)
                                    .child(
                                        text(provider.display_name.clone())
                                            .text_size(13.5)
                                            .font_weight(500)
                                            .text_color(t("console.text")),
                                    )
                                    .child(
                                        text(status_line)
                                            .text_size(11.5)
                                            .text_color(t("console.text_tertiary")),
                                    ),
                            ),
                    )
                    // OAuth login only. A key provider is
                    // configured under Providers, and a
                    // "Login" button that silently does
                    // nothing would be worse than none.
                    .children((!is_logged_in && !uses_api_key).then(|| {
                        ghost_button("Login", {
                            let on_login = on_login.clone();
                            let pid = provider_id.clone();
                            move || on_login(pid.clone())
                        })
                    })),
            );

        if is_logged_in {
            if sorted_limits.is_empty() {
                card = card.child(
                    text(if is_loading || self.reports.is_none() {
                        "Fetching quota details..."
                    } else {
                        "No quota limits reported for this account."
                    })
                    .pt(6.)
                    .text_size(12.)
                    .text_color(t("console.text_tertiary")),
                );
            } else {
                card = card.child(
                    column()
                        .pt(8.)
                        .gap(10.)
                        .children(sorted_limits.into_iter().map(|limit| {
                            // The server derives both; render verbatim.
                            let used_percent = limit
                                .amount
                                .as_ref()
                                .and_then(|amt| amt.used_percent)
                                .unwrap_or(0.0);
                            let used_frac = used_percent / 100.0;
                            let remaining_percent = (100.0 - used_percent).clamp(0.0, 100.0);

                            let status_color = match limit.status.as_deref() {
                                Some("exhausted") => danger(),
                                Some("warning") => warning(),
                                _ => t("console.success"),
                            };

                            // Server-computed countdown ("resets in 3h 20m").
                            let reset_str = limit.window.as_ref().and_then(|w| {
                                w.reset_label
                                    .clone()
                                    .or_else(|| (!w.label.is_empty()).then(|| w.label.clone()))
                            });

                            let tier_label =
                                limit.scope.as_ref().and_then(|scope| scope.tier.clone());

                            column()
                                .gap(5.)
                                .child(
                                    row()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            row()
                                                .gap(6.)
                                                .items_center()
                                                .child(
                                                    text(limit.label.clone())
                                                        .text_size(12.5)
                                                        .font_weight(500)
                                                        .text_color(t("console.text")),
                                                )
                                                .children(tier_label.map(|tier| {
                                                    div()
                                                        .px(6.)
                                                        .py(2.)
                                                        .rounded(4.)
                                                        .bg(t("console.raised"))
                                                        .border(1.)
                                                        .border_color(t("console.border"))
                                                        .child(
                                                            text(tier)
                                                                .text_size(10.)
                                                                .font_weight(500)
                                                                .text_color(
                                                                    t("console.text_secondary"),
                                                                ),
                                                        )
                                                })),
                                        )
                                        .child(
                                            text(format!(
                                                "{used_percent:.1}% used ({remaining_percent:.1}% remaining)"
                                            ))
                                            .text_size(11.5)
                                            .text_color(t("console.text_secondary")),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(6.)
                                        .rounded(3.)
                                        .bg(t("console.raised"))
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w_percent(used_frac as f32)
                                                .rounded(3.)
                                                .bg(status_color),
                                        ),
                                )
                                .children(reset_str.map(|reset_text| {
                                    text(reset_text)
                                        .text_size(11.)
                                        .text_color(t("console.text_tertiary"))
                                }))
                        }))
                );
            }
        } else if uses_api_key {
            // A key provider with no key cannot report quota.
            // Say where to fix it instead of showing an empty
            // card.
            card = card.child(
                text("Add an API key under Providers to see quota.")
                    .pt(6.)
                    .text_size(12.)
                    .text_color(t("console.text_tertiary")),
            );
        }
        card
    }
}

// ---------------------------------------------------------------------------
// Projects page
// ---------------------------------------------------------------------------

pub struct ProjectsPage {
    pub projects: Rc<[ProjectInfo]>,
    pub on_add_project: Rc<dyn Fn()>,
    pub on_remove_project: Rc<dyn Fn(String)>,
}

impl ProjectsPage {
    pub fn view(&self) -> View {
        let on_remove = self.on_remove_project.clone();

        column()
            .gap(16.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(page_header(
                        "Active Projects",
                        "Working directories accessible to local tools and agents.",
                    ))
                    .child(
                        accent_button("Open Project", { let f = self.on_add_project.clone(); move || f() }).child(
                            row()
                                .text_color(on_inverse())
                                .child(app_icon(IconName::Folder, 13.)),
                        ),
                    ),
            )
            .child(if self.projects.is_empty() {
                column()
                    .p(24.)
                    .rounded(8.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.surface"))
                    .items_center()
                    .justify_center()
                    .gap(8.)
                    .child(
                        row()
                            .text_color(t("console.text_ghost"))
                            .child(app_icon(IconName::Folder, 24.)),
                    )
                    .child(
                        text("No active projects found.")
                            .text_size(13.)
                            .text_color(t("console.text_secondary")),
                    )
            } else {
                column().gap(8.).children(self.projects.iter().map(|proj| {
                    let proj_id = proj.id.clone();
                    row()
                        .p(12.)
                        .rounded(8.)
                        .border(1.)
                        .border_color(t("console.border"))
                        .bg(t("console.surface"))
                        .items_center()
                        .justify_between()
                        .child(
                            row()
                                .gap(10.)
                                .items_center()
                                .child(
                                    row()
                                        .text_color(t("console.accent"))
                                        .child(app_icon(IconName::Folder, 16.)),
                                )
                                .child(
                                    column()
                                        .gap(2.)
                                        .child(
                                            text(proj.name.clone())
                                                .text_size(13.5)
                                                .font_weight(500)
                                                .text_color(t("console.text")),
                                        )
                                        .child(
                                            text(proj.path.clone())
                                                .text_size(11.5)
                                                .min_w(0.)
                                                .truncate()
                                                .text_color(t("console.text_tertiary")),
                                        ),
                                ),
                        )
                        .child(
                            button()
                                .px(6.)
                                .py(4.)
                                .rounded(5.)
                                .cursor(Cursor::Pointer)
                                .hover(|s| s.bg(t("console.overlay_strong")))
                                .on_click({
                                    let on_remove = on_remove.clone();
                                    let proj_id = proj_id.clone();
                                    move || on_remove(proj_id.clone())
                                })
                                .child(
                                    row()
                                        .text_color(t("console.text_ghost"))
                                        .child(app_icon(IconName::TrashBinMinimalistic, 13.)),
                                ),
                        )
                }))
            })
    }
}

// ---------------------------------------------------------------------------
// Models page
// ---------------------------------------------------------------------------

/// Which group the role pickers browse, as the GPUI picker's tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerTab {
    Providers,
    Favorites,
}

pub struct ModelsPage {
    pub providers: Rc<[ProviderCatalogEntry]>,
    pub models_by_provider: Rc<HashMap<String, Vec<Model>>>,
    pub tabs: [PickerTab; 2],
    pub favorites: Rc<std::collections::HashSet<String>>,
    /// The `provider/model-id` text of each role, edited in place.
    pub vision_input: Signal<String>,
    pub smol_input: Signal<String>,
    pub vision_search: Signal<String>,
    pub smol_search: Signal<String>,
    pub on_select: Rc<dyn Fn(String, String, String)>,
    pub on_clear: Rc<dyn Fn(String)>,
    pub on_tab: Rc<dyn Fn(usize, PickerTab)>,
    pub on_favorite: Rc<dyn Fn(String, String)>,
    pub on_save: Rc<dyn Fn()>,
    pub saving: bool,
    pub error: Option<String>,
}

impl ModelsPage {
    pub fn view(&self) -> View {
        let mut card = column()
            .p(14.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .gap(14.)
            .child(self.role_picker(
                0,
                "Vision",
                "Image and screenshot inspection model",
                &self.vision_input,
                &self.vision_search,
            ))
            .child(self.role_picker(
                1,
                "Smol",
                "Fast model for titles, summaries and suggestions. Suggestions stay off until it is set.",
                &self.smol_input,
                &self.smol_search,
            ))
            .child(accent_button("Save model roles", { let f = self.on_save.clone(); move || f() }));
        if self.saving {
            card = card.child(
                text("Saving…")
                    .text_size(12.)
                    .text_color(t("console.text_secondary")),
            );
        }
        if let Some(error) = &self.error {
            card = card.child(
                text(error.clone())
                    .text_size(12.)
                    .text_wrap(true)
                    .text_color(danger()),
            );
        }

        column()
            .gap(16.)
            .child(page_header(
                "Model roles",
                "Choose the model used for each harness role. Roles left not set use the chat model.",
            ))
            .child(card)
    }

    /// One role: its current `provider/model` value, a search field, and the
    /// matching providers and models to pick from.
    fn role_picker(
        &self,
        index: usize,
        label: &'static str,
        description: &str,
        value: &Signal<String>,
        search: &Signal<String>,
    ) -> View {
        let selected = value.get();
        let trimmed = selected.trim().to_string();
        let query = search.get().to_lowercase();

        let mut picker = column()
            .gap(8.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(
                        column()
                            .gap(2.)
                            .child(
                                text(label)
                                    .text_size(13.)
                                    .font_weight(500)
                                    .text_color(t("console.text")),
                            )
                            .child(
                                text(description)
                                    .text_size(11.5)
                                    .text_wrap(true)
                                    .text_color(t("console.text_secondary")),
                            ),
                    )
                    .children((!trimmed.is_empty()).then(|| {
                        ghost_button("Clear", {
                            let on_clear = self.on_clear.clone();
                            let label = label.to_string();
                            move || on_clear(label.clone())
                        })
                    })),
            )
            .child(
                text_input(format!("{label} model search"), search.clone())
                    .w_full()
                    .px(8.)
                    .py(6.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(border_strong())
                    .bg(inset())
                    .text_size(12.)
                    .text_color(t("console.text")),
            )
            .child(
                text(if trimmed.is_empty() {
                    "Not set — uses the chat model.".to_string()
                } else {
                    format!("Selected: {trimmed}")
                })
                .text_size(11.5)
                .text_color(t("console.text_tertiary")),
            );

        // Providers whose catalog entry matches the search, with their
        // models; picking one fills the role's `provider/model` value.
        let favorites = self.favorites.clone();
        let matching: Vec<&ProviderCatalogEntry> = self
            .providers
            .iter()
            .filter(|provider| query.is_empty() || provider.name.to_lowercase().contains(&query))
            .collect();
        picker = picker.child(column().gap(6.).children(matching.iter().map(
            |provider| {
                let provider_id = provider.name.clone();
                let models = self
                    .models_by_provider
                    .get(&provider_id)
                    .cloned()
                    .unwrap_or_default();
                let models: Vec<Model> = models
                    .into_iter()
                    .filter(|model| {
                        let name = model_name(model).to_lowercase();
                        query.is_empty() || name.contains(&query)
                    })
                    .collect();
                let is_favorite = favorites.contains(&provider_id);

                column()
                    .gap(4.)
                    .child(
                        row()
                            .gap(6.)
                            .items_center()
                            .child(
                                text(provider.display_name.clone())
                                    .text_size(12.)
                                    .font_weight(500)
                                    .text_color(t("console.text")),
                            )
                            .children(is_favorite.then(|| {
                                row()
                                    .text_color(t("console.accent"))
                                    .child(app_icon(IconName::StarFill, 11.))
                            })),
                    )
                    .child(
                        row().flex_wrap().gap(4.).children(models.into_iter().map(
                            |model| {
                                let model_id = model_id_of(&model);
                                let is_selected =
                                    trimmed == format!("{provider_id}/{model_id}");
                                button()
                                    .px(8.)
                                    .py(3.)
                                    .rounded(5.)
                                    .bg(if is_selected {
                                        t("console.accent")
                                    } else {
                                        t("console.overlay")
                                    })
                                    .cursor(Cursor::Pointer)
                                    .hover(|s| s.bg(t("console.overlay_strong")))
                                    .on_click({
                                        let on_select = self.on_select.clone();
                                        let provider_id = provider_id.clone();
                                        let model_id = model_id.clone();
                                        let label = label.to_string();
                                        move || {
                                            on_select(
                                                label.clone(),
                                                provider_id.clone(),
                                                model_id.clone(),
                                            )
                                        }
                                    })
                                    .child(
                                        text(model_id)
                                            .text_size(11.5)
                                            .text_color(if is_selected {
                                                on_inverse()
                                            } else {
                                                t("console.text_secondary")
                                            }),
                                    )
                            },
                        )),
                    )
            },
        )));

        // The favorites/providers split the GPUI picker showed as tabs.
        picker.child(
            row()
                .gap(6.)
                .child(
                    button()
                        .px(8.)
                        .py(3.)
                        .rounded(5.)
                        .bg(if self.tabs[index] == PickerTab::Providers {
                            t("console.overlay_strong")
                        } else {
                            t("console.overlay")
                        })
                        .on_click({
                            let on_tab = self.on_tab.clone();
                            move || on_tab(index, PickerTab::Providers)
                        })
                        .child(
                            text("All providers")
                                .text_size(11.)
                                .text_color(t("console.text_secondary")),
                        ),
                )
                .child(
                    button()
                        .px(8.)
                        .py(3.)
                        .rounded(5.)
                        .bg(if self.tabs[index] == PickerTab::Favorites {
                            t("console.overlay_strong")
                        } else {
                            t("console.overlay")
                        })
                        .on_click({
                            let on_tab = self.on_tab.clone();
                            move || on_tab(index, PickerTab::Favorites)
                        })
                        .child(
                            text("Favorites")
                                .text_size(11.)
                                .text_color(t("console.text_secondary")),
                        ),
                ),
        )
    }
}

fn model_name(model: &Model) -> &str {
    // The wire type carries only an id; use it as the label.
    &model.id
}

fn model_id_of(model: &Model) -> String {
    model.id.clone()
}

// ---------------------------------------------------------------------------
// Integrations page
// ---------------------------------------------------------------------------

pub struct IntegrationsPage {
    pub integrations: Vec<IntegrationStatus>,
    pub loading: bool,
    pub error: Option<String>,
    pub on_refresh: Rc<dyn Fn()>,
    /// Install a missing integration the official way for the server's
    /// platform. Shown only on rows that report not installed.
    pub on_install: Rc<dyn Fn(String)>,
}

impl IntegrationsPage {
    pub fn view(&self) -> View {
        let mut page = column()
            .gap(16.)
            .child(
                row()
                    .items_start()
                    .justify_between()
                    .gap(12.)
                    .child(page_header(
                        "Integrations",
                        "Helper tools the server uses on your behalf. Status is checked live on the server — install anything missing and the row updates when it finishes.",
                    ))
                    .child(self.refresh_button()),
            );
        if let Some(error) = &self.error {
            page = page.child(
                div()
                    .px(12.)
                    .py(8.)
                    .rounded(6.)
                    .bg(wash(danger_value(), 0.12))
                    .border(1.)
                    .border_color(danger())
                    .child(
                        text(error.clone())
                            .text_size(12.)
                            .text_wrap(true)
                            .text_color(danger()),
                    ),
            );
        }
        if self.integrations.is_empty() {
            page = page.child(
                text(if self.loading {
                    "Checking the server…"
                } else {
                    "No integrations reported."
                })
                .px(2.)
                .text_size(12.5)
                .text_color(t("console.text_ghost")),
            );
        } else {
            page = page.child(column().gap(10.).children(
                self.integrations
                    .iter()
                    .map(|integration| self.integration_row(integration)),
            ));
        }
        page
    }

    fn refresh_button(&self) -> View {
        let mut refresh = ghost_button(
            if self.loading { "Checking…" } else { "Refresh" },
            { let f = self.on_refresh.clone(); move || f() },
        )
        .px(12.)
        .py(6.);
        if self.loading {
            refresh = refresh.opacity(0.5);
        }
        refresh
    }

    /// One integration: name + status pill, description, then either the
    /// detected version/path or the install hint + URL with an Install button.
    fn integration_row(&self, integration: &IntegrationStatus) -> View {
        // `installed` has explicit presence on the wire — a missing key reads as
        // not installed, never as unknown.
        let installed = integration.installed.unwrap_or(false);
        let (pill_text, pill_color) = if installed {
            ("Installed", t("console.success"))
        } else {
            ("Not installed", danger())
        };

        let mut card = column()
            .gap(8.)
            .p(12.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .gap(8.)
                    .child(
                        text(integration.name.clone())
                            .text_size(13.)
                            .font_weight(600)
                            .text_color(t("console.text")),
                    )
                    .child(
                        div()
                            .px(8.)
                            .py(2.)
                            .rounded(999.)
                            .bg(wash(danger_value(), 0.12))
                            .child(
                                text(pill_text)
                                    .text_size(11.)
                                    .font_weight(500)
                                    .text_color(pill_color),
                            ),
                    ),
            )
            .child(
                text(integration.description.clone())
                    .text_size(12.)
                    .text_wrap(true)
                    .text_color(t("console.text_secondary")),
            );

        if installed {
            // Version/path are optional on the wire: a binary that resolves but
            // whose probe fails still reads installed, just without details.
            let mut details = String::new();
            if let Some(version) = integration.version.as_ref() {
                details.push_str(&format!("v{version}"));
            }
            if let Some(path) = integration.binary_path.as_ref() {
                if !details.is_empty() {
                    details.push_str(" · ");
                }
                details.push_str(path);
            }
            if !details.is_empty() {
                card = card.child(
                    text(details)
                        .text_size(11.5)
                        .text_color(t("console.text_ghost")),
                );
            }
        } else {
            let install_id = integration.id.clone();
            let mut install_button = accent_button(
                if self.loading { "Installing…" } else { "Install" },
                {
                    let on_install = self.on_install.clone();
                    let install_id = install_id.clone();
                    move || on_install(install_id.clone())
                },
            );
            if self.loading {
                install_button = install_button.opacity(0.5);
            }

            card = card.child(
                column()
                    .gap(8.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.canvas"))
                    .px(10.)
                    .py(8.)
                    .child(
                        row()
                            .items_center()
                            .justify_between()
                            .gap(8.)
                            .child(
                                column()
                                    .grow()
                                    .gap(4.)
                                    .child(
                                        text(format!("Install with: {}", integration.install_hint))
                                            .text_size(11.5)
                                            .text_wrap(true)
                                            .text_color(t("console.text_secondary")),
                                    )
                                    .child(
                                        text(integration.install_url.clone())
                                            .text_size(11.)
                                            .min_w(0.)
                                            .truncate()
                                            .text_color(t("console.text_ghost")),
                                    ),
                            )
                            .child(install_button),
                    ),
            );
        }

        card
    }
}

/// The plain `danger` color, for calls that need a `Color` rather than a
/// `Themed<Color>` (washes).
fn danger_value() -> Color {
    rgb(0xE2726A)
}

// ---------------------------------------------------------------------------
// MCP page
// ---------------------------------------------------------------------------

/// Is the MCP modal open to add a server or edit an existing one?
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpModalMode {
    Add,
    Edit(String),
}

pub struct McpPage {
    pub servers: Vec<McpServerConfig>,
    pub expanded_server_id: Option<String>,
    pub action_error: Option<String>,
    pub on_open_add: Rc<dyn Fn()>,
    pub on_open_edit: Rc<dyn Fn(String)>,
    pub on_delete: Rc<dyn Fn(String)>,
    pub on_connect: Rc<dyn Fn(String)>,
    pub on_disconnect: Rc<dyn Fn(String)>,
    pub on_toggle_expand: Rc<dyn Fn(String)>,
}

impl McpPage {
    pub fn view(&self) -> View {
        let mut page = column()
            .gap(16.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .gap(12.)
                    .child(
                        column()
                            .grow()
                            .min_w(0.)
                            .gap(4.)
                            .child(
                                text("Model Context Protocol (MCP)")
                                    .text_size(16.)
                                    .font_weight(600)
                                    .text_color(t("console.text")),
                            )
                            .child(
                                text(
                                    "Connect external tools and services via local stdio or remote HTTP servers.",
                                )
                                .text_size(12.5)
                                .text_color(t("console.text_secondary")),
                            ),
                    )
                    .child(
                        accent_button("Add Server", { let f = self.on_open_add.clone(); move || f() }).child(
                            row().text_color(on_inverse()).child(app_icon(IconName::Plus, 13.)),
                        ),
                    ),
            );
        if let Some(err) = &self.action_error {
            page = page.child(
                div()
                    .px(12.)
                    .py(8.)
                    .rounded(6.)
                    .bg(wash(danger_value(), 0.12))
                    .border(1.)
                    .border_color(danger())
                    .min_w(0.)
                    .child(
                        text(err.clone())
                            .text_size(12.)
                            .text_color(danger()),
                    ),
            );
        }
        page.child(if self.servers.is_empty() {
            self.empty_state()
        } else {
            self.server_list()
        })
    }

    fn empty_state(&self) -> View {
        column()
            .items_center()
            .justify_center()
            .py(48.)
            .gap(12.)
            .border(1.)
            .border_color(t("console.border"))
            .rounded(8.)
            .bg(t("console.surface"))
            .child(
                row()
                    .text_color(t("console.text_ghost"))
                    .child(app_icon(IconName::Server, 36.)),
            )
            .child(
                text("No MCP servers configured")
                    .text_size(14.)
                    .font_weight(500)
                    .text_color(t("console.text")),
            )
            .child(
                text(
                    "Add local stdio commands or remote HTTP servers like Atlassian to equip the harness with dynamic tools.",
                )
                .max_w(380.)
                .text_align(TextAlign::Center)
                .text_size(12.)
                .text_color(t("console.text_secondary")),
            )
            .child(
                button()
                    .mt(4.)
                    .px(12.)
                    .py(6.)
                    .rounded(6.)
                    .bg(t("console.accent"))
                    .text_size(12.)
                    .font_weight(500)
                    .cursor(Cursor::Pointer)
                    .hover(|s| s.opacity(0.9))
                    .on_click({ let f = self.on_open_add.clone(); move || f() })
                    .child(
                        text("Add your first MCP server").text_color(on_inverse()),
                    ),
            )
    }

    fn server_list(&self) -> View {
        column()
            .min_w(0.)
            .gap(10.)
            .children(self.servers.iter().map(|server| self.server_card(server)))
    }

    fn server_card(&self, server: &McpServerConfig) -> View {
        let id = server.id.clone();
        let is_expanded = self.expanded_server_id.as_deref() == Some(&id);

        let (status_badge, status_color) = match &server.status {
            McpConnectionStatus::Connected => (
                format!("Connected ({} tools)", server.tools.len()),
                t("console.accent"),
            ),
            McpConnectionStatus::Connecting => ("Connecting...".to_string(), t("console.accent")),
            McpConnectionStatus::NeedsAuth => ("Needs Auth".to_string(), warning()),
            McpConnectionStatus::Disconnected => {
                ("Disconnected".to_string(), t("console.text_secondary"))
            }
            McpConnectionStatus::Error(e) => (format!("Error: {e}"), danger()),
        };

        let transport_badge = match server.transport {
            McpTransportType::Stdio => "stdio",
            McpTransportType::Http => "http",
        };

        let target_info = match server.transport {
            McpTransportType::Stdio => {
                let cmd = server.command.clone().unwrap_or_default();
                let args = server.args.join(" ");
                if args.is_empty() {
                    cmd
                } else {
                    format!("{cmd} {args}")
                }
            }
            McpTransportType::Http => server.url.clone().unwrap_or_default(),
        };

        let connect_label = match server.status {
            McpConnectionStatus::NeedsAuth => "Authorize",
            McpConnectionStatus::Connected => "Reconnect",
            _ => "Connect",
        };

        let mut card = column()
            .p(14.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .min_w(0.)
            .gap(8.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .gap(12.)
                    .child(
                        row()
                            .items_center()
                            .grow()
                            .min_w(0.)
                            .gap(8.)
                            .child(
                                text(server.name.clone())
                                    .min_w(0.)
                                    .truncate()
                                    .text_size(14.)
                                    .font_weight(600)
                                    .text_color(t("console.text")),
                            )
                            .child(
                                div()
                                    .shrink_0()
                                    .px(6.)
                                    .py(1.5)
                                    .rounded(4.)
                                    .bg(t("console.overlay"))
                                    .child(
                                        text(transport_badge)
                                            .text_size(10.5)
                                            .font_weight(500)
                                            .text_color(t("console.text_secondary")),
                                    ),
                            )
                            .child(
                                div()
                                    .px(6.)
                                    .py(1.5)
                                    .rounded(4.)
                                    .min_w(0.)
                                    .truncate()
                                    .bg(t("console.overlay"))
                                    .child(
                                        text(status_badge)
                                            .text_size(10.5)
                                            .font_weight(500)
                                            .text_color(status_color),
                                    ),
                            ),
                    )
                    .child(
                        row()
                            .shrink_0()
                            .items_center()
                            .gap(6.)
                            .child(
                                ghost_button(connect_label, {
                                    let on_connect = self.on_connect.clone();
                                    let id = id.clone();
                                    move || on_connect(id.clone())
                                })
                                .px(8.)
                                .py(4.),
                            )
                            .children((server.status == McpConnectionStatus::Connected).then(|| {
                                ghost_button("Disconnect", {
                                    let on_disconnect = self.on_disconnect.clone();
                                    let id = id.clone();
                                    move || on_disconnect(id.clone())
                                })
                                .px(8.)
                                .py(4.)
                            }))
                            .child(
                                ghost_button("Edit", {
                                    let on_open_edit = self.on_open_edit.clone();
                                    let id = id.clone();
                                    move || on_open_edit(id.clone())
                                })
                                .px(8.)
                                .py(4.),
                            )
                            .child(
                                button()
                                    .px(8.)
                                    .py(4.)
                                    .rounded(4.)
                                    .bg(wash(danger_value(), 0.12))
                                    .cursor(Cursor::Pointer)
                                    .hover(|s| s.bg(wash(danger_value(), 0.2)))
                                    .on_click({
                                        let on_delete = self.on_delete.clone();
                                        let id = id.clone();
                                        move || on_delete(id.clone())
                                    })
                                    .child(
                                        text("Delete")
                                            .text_size(11.5)
                                            .text_color(danger()),
                                    ),
                            ),
                    ),
            )
            .child(
                text(target_info)
                    .min_w(0.)
                    .truncate()
                    .text_size(12.)
                    .text_color(t("console.text_secondary")),
            );

        if !server.tools.is_empty() {
            let mut tools = column().gap(6.).child(
                button()
                    .items_center()
                    .gap(4.)
                    .cursor(Cursor::Pointer)
                    .on_click({
                        let on_toggle_expand = self.on_toggle_expand.clone();
                        let id = id.clone();
                        move || on_toggle_expand(id.clone())
                    })
                    .child(
                        row()
                            .text_color(t("console.text_secondary"))
                            .child(app_icon(
                                if is_expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                },
                                12.,
                            )),
                    )
                    .child(
                        text(format!("{} Advertised Tools", server.tools.len()))
                            .text_size(11.5)
                            .font_weight(500)
                            .text_color(t("console.text_secondary")),
                    ),
            );
            if is_expanded {
                tools = tools.child(column().min_w(0.).gap(4.).p(8.).rounded(6.).bg(t("console.canvas")).children(
                    server.tools.iter().map(|tool| {
                        column()
                            .min_w(0.)
                            .gap(2.)
                            .child(
                                text(tool.name.clone())
                                    .min_w(0.)
                                    .truncate()
                                    .text_size(11.5)
                                    .font_weight(500)
                                    .text_color(t("console.text")),
                            )
                            .children(tool.description.clone().map(|desc| {
                                text(desc)
                                    .min_w(0.)
                                    .truncate()
                                    .text_size(11.)
                                    .text_color(t("console.text_secondary"))
                            }))
                    }),
                ));
            }
            card = card.child(tools);
        }

        card
    }
}

// ---------------------------------------------------------------------------
// Deleted chats page
// ---------------------------------------------------------------------------

pub struct DeletedChatsPage {
    pub deleted_sessions: Vec<SessionListItem>,
    pub on_restore: Rc<dyn Fn(String)>,
    pub on_permanent_delete: Rc<dyn Fn(String)>,
}

impl DeletedChatsPage {
    pub fn view(&self) -> View {
        column()
            .gap(16.)
            .child(
                column()
                    .gap(4.)
                    .child(
                        text("Deleted Chats (Trash)")
                            .text_size(16.)
                            .font_weight(600)
                            .text_color(t("console.text")),
                    )
                    .child(
                        text(
                            "Browse deleted conversations. Restoring returns them to your active sidebar.",
                        )
                        .text_size(12.5)
                        .text_color(t("console.text_secondary")),
                    ),
            )
            .child(if self.deleted_sessions.is_empty() {
                column()
                    .p(32.)
                    .rounded(8.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.surface"))
                    .items_center()
                    .justify_center()
                    .gap(8.)
                    .child(
                        row()
                            .text_color(t("console.text_ghost"))
                            .child(app_icon(IconName::TrashBinMinimalistic, 24.)),
                    )
                    .child(
                        text("Trash is empty.")
                            .text_size(13.)
                            .text_color(t("console.text_secondary")),
                    )
            } else {
                column().gap(8.).children(
                    self.deleted_sessions
                        .iter()
                        .map(|session| self.session_row(session)),
                )
            })
    }

    fn session_row(&self, session: &SessionListItem) -> View {
        let session_id = session.id.clone();

        // A chat that never got a generated title keeps the
        // whole first prompt as its title. This card shows
        // one compact row, so use the first non-empty line;
        // `.truncate()` below ellipsizes it to fit.
        let title = session
            .title
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("Untitled")
            .to_string();
        // The GPUI client formats this with chrono; console-zgx does not
        // depend on it, so the UTC date is formatted by hand.
        let date_str = format_millis(session.updated_at);

        row()
            .p(12.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .items_center()
            .justify_between()
            .gap(12.)
            .child(
                column()
                    .gap(2.)
                    .grow()
                    .min_w(0.)
                    .child(
                        text(title)
                            .text_size(13.5)
                            .font_weight(500)
                            .text_color(t("console.text"))
                            .truncate(),
                    )
                    .child(
                        text(date_str)
                            .text_size(11.5)
                            .text_color(t("console.text_tertiary"))
                            .truncate(),
                    ),
            )
            .child(
                row().shrink_0().items_center().gap(8.)
                    .child(
                        button()
                            .size(26., 26.)
                            .rounded(5.)
                            .border(1.)
                            .border_color(border_strong())
                            .bg(t("console.raised"))
                            .items_center()
                            .justify_center()
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(t("console.overlay")))
                            .on_click({
                                let on_restore = self.on_restore.clone();
                                let session_id = session_id.clone();
                                move || on_restore(session_id.clone())
                            })
                            .child(
                                row().text_color(t("console.accent")).child(app_icon(IconName::Restart, 14.)),
                            ),
                    )
                    .child(
                        button()
                            .size(26., 26.)
                            .rounded(5.)
                            .items_center()
                            .justify_center()
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(t("console.overlay_strong")))
                            .on_click({
                                let on_perm = self.on_permanent_delete.clone();
                                let session_id = session_id.clone();
                                move || on_perm(session_id.clone())
                            })
                            .child(
                                row().text_color(danger()).child(app_icon(IconName::TrashBinMinimalistic, 14.)),
                            ),
                    ),
            )
    }
}

/// `Dec 08, 2026 · 14:03` from a UTC epoch-milliseconds timestamp, without
/// pulling chrono into console-zgx. Empty on out-of-range input, matching the
/// GPUI client's `unwrap_or_default`.
fn format_millis(millis: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let secs = millis.div_euclid(1000);
    let (days, secs_of_day) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant's civil-from-days algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let (h, min) = (secs_of_day / 3600, (secs_of_day % 3600) / 60);
    format!(
        "{:?} {d:02}, {y:04} · {h:02}:{min:02}",
        MONTHS[(m - 1) as usize]
    )
}

// ---------------------------------------------------------------------------
// MCP modal
// ---------------------------------------------------------------------------

/// The add/edit MCP server form.
///
/// The fields each carry their own [`Signal<String>`]; values are read at
/// save time. The transport and auth choices are set on the owner, which
/// rebuilds the modal.
pub struct McpModal {
    pub modal_mode: McpModalMode,
    pub selected_transport: McpTransportType,
    pub selected_auth: McpAuthType,
    pub name_input: Signal<String>,
    pub url_input: Signal<String>,
    pub command_input: Signal<String>,
    pub args_input: Signal<String>,
    pub env_input: Signal<String>,
    /// The static-auth secret. Only shown for a remote server with static
    /// auth, and only ever empty: the stored token is never sent back.
    pub token_input: Signal<String>,
    pub action_error: Option<String>,
    pub is_submitting: bool,
    pub on_close_modal: Rc<dyn Fn()>,
    pub on_select_transport: Rc<dyn Fn(McpTransportType)>,
    pub on_select_auth: Rc<dyn Fn(McpAuthType)>,
    pub on_save: Rc<dyn Fn()>,
}

impl McpModal {
    pub fn modal(&self) -> Modal {
        let is_edit = matches!(self.modal_mode, McpModalMode::Edit(_));
        let on_close = self.on_close_modal.clone();
        let on_save = self.on_save.clone();
        let on_select_trans = self.on_select_transport.clone();
        let on_select_auth = self.on_select_auth.clone();

        let title = if is_edit {
            "Edit MCP Server"
        } else {
            "Add MCP Server"
        };

        // The fields scroll; the title and the buttons stay put, so a long
        // form on a short window still has a way out.
        let mut body = column()
            .gap(12.)
            .child(labeled_field("Server Name / ID", &self.name_input))
            .child(
                column()
                    .gap(4.)
                    .child(
                        text("Transport Type")
                            .text_size(12.)
                            .font_weight(500)
                            .text_color(t("console.text")),
                    )
                    .child(
                        row()
                            .gap(8.)
                            .child(self.choice_chip(
                                "Local (stdio)",
                                self.selected_transport == McpTransportType::Stdio,
                                {
                                    let on_select_trans = on_select_trans.clone();
                                    move || on_select_trans(McpTransportType::Stdio)
                                },
                            ))
                            .child(self.choice_chip(
                                "Remote (HTTP / SSE)",
                                self.selected_transport == McpTransportType::Http,
                                {
                                    let on_select_trans = on_select_trans.clone();
                                    move || on_select_trans(McpTransportType::Http)
                                },
                            )),
                    ),
            );

        if self.selected_transport == McpTransportType::Stdio {
            body = body
                .child(labeled_field("Command", &self.command_input))
                .child(labeled_field("Arguments (space-delimited)", &self.args_input))
                .child(labeled_field(
                    "Environment Variables (KEY=VAL, comma-separated)",
                    &self.env_input,
                ));
        }

        if self.selected_transport == McpTransportType::Http {
            body = body
                .child(labeled_field("Endpoint URL", &self.url_input))
                .child(
                    column()
                        .gap(4.)
                        .child(
                            text("Authentication")
                                .text_size(12.)
                                .font_weight(500)
                                .text_color(t("console.text")),
                        )
                        .child(
                            row()
                                .gap(8.)
                                .child(self.choice_chip(
                                    "OAuth 2.1 (Browser)",
                                    self.selected_auth == McpAuthType::Oauth2,
                                    {
                                        let on_select_auth = on_select_auth.clone();
                                        move || on_select_auth(McpAuthType::Oauth2)
                                    },
                                ))
                                .child(self.choice_chip(
                                    "Static Token",
                                    self.selected_auth == McpAuthType::Static,
                                    {
                                        let on_select_auth = on_select_auth.clone();
                                        move || on_select_auth(McpAuthType::Static)
                                    },
                                ))
                                .child(self.choice_chip("None", self.selected_auth == McpAuthType::None, {
                                    let on_select_auth = on_select_auth.clone();
                                    move || on_select_auth(McpAuthType::None)
                                })),
                        ),
                );
        }

        // The static-auth secret. Only a remote server authenticates
        // with a token, and the field is always empty: the server
        // stores the token and never sends it back, so an empty field
        // leaves the stored one alone.
        if self.selected_transport == McpTransportType::Http
            && self.selected_auth == McpAuthType::Static
        {
            body = body.child(labeled_field("Token", &self.token_input));
        }

        if let Some(err) = &self.action_error {
            body = body.child(
                div()
                    .px(12.)
                    .py(8.)
                    .rounded(6.)
                    .bg(wash(danger_value(), 0.12))
                    .border(1.)
                    .border_color(danger())
                    .min_w(0.)
                    .child(text(err.clone()).text_size(12.).text_color(danger())),
            );
        }

        let mut save = accent_button(
            if self.is_submitting { "Saving..." } else { "Save Server" },
            { let f = on_save.clone(); move || f() },
        )
        .px(12.)
        .py(5.);
        if self.is_submitting {
            save = save.opacity(0.5);
        }

        let footer = row()
            .items_center()
            .justify_end()
            .gap(8.)
            .mt(6.)
            .child(ghost_button("Cancel", { let f = on_close.clone(); move || f() }).px(10.).py(5.))
            .child(save);

        Modal {
            title: title.to_string(),
            width: 520.0,
            content: body,
            footer,
            on_close,
        }
    }

    /// One selectable chip in the transport / auth rows.
    fn choice_chip(
        &self,
        label: &str,
        is_sel: bool,
        on_select: impl Fn() + 'static,
    ) -> View {
        button()
            .px(10.)
            .py(5.)
            .rounded(6.)
            .cursor(Cursor::Pointer)
            .bg(if is_sel { t("console.accent") } else { t("console.overlay") })
            .text_size(12.)
            .font_weight(500)
            .on_click(on_select)
            .child(text(label).text_color(if is_sel {
                on_inverse()
            } else {
                t("console.text")
            }))
    }
}

// ---------------------------------------------------------------------------
// Keybindings page
// ---------------------------------------------------------------------------

/// One shortcut row as it will render: an action, the keystroke chips for the
/// running platform, and the key context it lives in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeybindingEntry {
    pub action_name: String,
    pub description: String,
    pub keys: Vec<String>,
    pub context: String,
}

#[derive(Clone)]
pub struct KeybindingCategory {
    pub title: String,
    pub entries: Vec<KeybindingEntry>,
}

/// A binding harvested from the keymap, before descriptions and grouping are
/// applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutInfo {
    pub action_name: String,
    pub keys: Vec<String>,
    pub context: String,
}

/// `(action, category, description)` — human metadata only. Key combos live
/// in the keymap and are derived at runtime, so they can never drift from
/// this table.
const ACTION_META: &[(&str, &str, &str)] = &[
    ("FocusSidebarSearch", "Global & Window", "Search sessions"),
    ("ToggleCommandPalette", "Global & Window", "Open command palette"),
    ("ToggleTabPalette", "Global & Window", "Switch workspace"),
    ("QuickOpenFile", "Global & Window", "Quick open file"),
    ("AddProject", "Global & Window", "Open project browser"),
    ("NewWindow", "Global & Window", "New desktop window"),
    ("NewChat", "Global & Window", "New chat session"),
    ("SettleSession", "Global & Window", "Settle the selected chat / move it back to active"),
    ("PinSession", "Global & Window", "Pin or unpin the selected chat"),
    ("DeleteSession", "Global & Window", "Delete the selected chat"),
    ("NewTerminal", "Global & Window", "New terminal tab"),
    ("NewBrowser", "Global & Window", "New browser tab"),
    ("CloseTab", "Global & Window", "Close active tab"),
    ("ToggleLeftSidebar", "Global & Window", "Toggle left sidebar"),
    ("OpenSettings", "Global & Window", "Open settings window"),
    ("FocusComposer", "Global & Window", "Focus composer input"),
    ("ToggleModelPicker", "Global & Window", "Toggle model picker"),
    ("ToggleThinkingPicker", "Global & Window", "Toggle thinking mode selector"),
    ("FocusModelSearch", "Global & Window", "Focus open picker search field"),
    ("CycleApprovalMode", "Global & Window", "Cycle approval mode"),
    ("SwitchSession", "Global & Window", "Switch session by number"),
    ("SwitchWorkspaceTab", "Global & Window", "Switch workspace tab by number"),
    ("Quit", "Global & Window", "Quit the app"),
    ("HideApp", "Global & Window", "Hide the app"),
    ("HideOthers", "Global & Window", "Hide other apps"),
    ("Minimize", "Global & Window", "Minimize window"),
    ("ShowNextTab", "Global & Window", "Show next tab"),
    ("ShowPreviousTab", "Global & Window", "Show previous tab"),
    ("NewProject", "Global & Window", "Open add-project dialog (menu only)"),
    ("CheckForUpdates", "Global & Window", "Check for updates (menu only)"),
    ("Enter", "Chat & Composer", "Submit prompt / send"),
    ("Newline", "Chat & Composer", "Insert newline"),
    ("SubmitSteer", "Chat & Composer", "Steer the running turn / queue follow-up"),
    ("SelectAll", "Chat & Composer", "Select all text"),
    ("Copy", "Chat & Composer", "Copy selection"),
    ("Cut", "Chat & Composer", "Cut selection"),
    ("Paste", "Chat & Composer", "Paste"),
    ("Undo", "Chat & Composer", "Undo edit"),
    ("Redo", "Chat & Composer", "Redo edit"),
    ("Backspace", "Chat & Composer", "Delete backwards"),
    ("Delete", "Chat & Composer", "Delete forwards"),
    ("DeleteToPreviousWord", "Chat & Composer", "Delete previous word"),
    ("DeleteToNextWord", "Chat & Composer", "Delete next word"),
    ("DeleteToStart", "Chat & Composer", "Delete to line start"),
    ("DeleteToEnd", "Chat & Composer", "Delete to line end"),
    ("Left", "Chat & Composer", "Move caret left"),
    ("Right", "Chat & Composer", "Move caret right"),
    ("Up", "Chat & Composer", "Move caret up"),
    ("Down", "Chat & Composer", "Move caret down"),
    ("Home", "Chat & Composer", "Move to line / text start"),
    ("End", "Chat & Composer", "Move to line / text end"),
    ("SelectLeft", "Chat & Composer", "Extend selection left"),
    ("SelectRight", "Chat & Composer", "Extend selection right"),
    ("SelectToStart", "Chat & Composer", "Select to line / text start"),
    ("SelectToEnd", "Chat & Composer", "Select to line / text end"),
    ("SelectToPreviousWord", "Chat & Composer", "Select previous word"),
    ("SelectToNextWord", "Chat & Composer", "Select next word"),
    ("MoveToPreviousWord", "Chat & Composer", "Move to previous word"),
    ("MoveToNextWord", "Chat & Composer", "Move to next word"),
    ("AutocompleteNext", "Autocomplete", "Next suggestion"),
    ("AutocompletePrevious", "Autocomplete", "Previous suggestion"),
    ("AutocompleteConfirm", "Autocomplete", "Confirm autocomplete"),
    ("AutocompleteDismiss", "Autocomplete", "Dismiss autocomplete"),
    ("FileMentionTrigger", "Autocomplete", "Trigger file mention (typed)"),
    ("SlashCommandTrigger", "Autocomplete", "Trigger slash command (typed)"),
    ("ChatRefTrigger", "Autocomplete", "Reference another chat (typed)"),
    ("Cancel", "Panels & Overlays", "Cancel / dismiss the focused panel"),
    ("ConfirmMatch", "Panels & Overlays", "Confirm highlighted result"),
    ("SelectNext", "Panels & Overlays", "Next result / entry"),
    ("SelectPrev", "Panels & Overlays", "Previous result / entry"),
    ("SelectNextEntry", "Panels & Overlays", "Next menu entry"),
    ("SelectPreviousEntry", "Panels & Overlays", "Previous menu entry"),
    ("SelectNextTab", "Panels & Overlays", "Next menu tab"),
    ("SelectPreviousTab", "Panels & Overlays", "Previous menu tab"),
    ("ConfirmEntry", "Panels & Overlays", "Confirm menu entry"),
    ("DismissMenu", "Panels & Overlays", "Dismiss open menu / palette"),
    ("CancelSidebarSearch", "Panels & Overlays", "Cancel sidebar search"),
    ("CommitSessionRename", "Panels & Overlays", "Commit session rename"),
    ("CancelSessionRename", "Panels & Overlays", "Cancel session rename"),
    ("FocusBrowserAddress", "Browser Surface", "Focus address bar"),
    ("BrowserReload", "Browser Surface", "Reload page"),
    ("BrowserHardReload", "Browser Surface", "Hard reload (bypass cache)"),
    ("BrowserBack", "Browser Surface", "Navigate back"),
    ("BrowserForward", "Browser Surface", "Navigate forward"),
    ("BrowserStop", "Browser Surface", "Stop loading"),
    ("BrowserDevtools", "Browser Surface", "Toggle web inspector / devtools"),
    ("BrowserToggleInspect", "Browser Surface", "Toggle element inspect mode"),
    ("BrowserAddressCancel", "Browser Surface", "Cancel address edit"),
    ("WebviewCopy", "Browser Surface", "Copy webview selection"),
    ("WebviewCut", "Browser Surface", "Cut webview selection"),
    ("WebviewPaste", "Browser Surface", "Paste into webview"),
    ("WebviewSelectAll", "Browser Surface", "Select all in webview"),
    ("TerminalTab", "Terminal & Code Viewer", "Send Tab to terminal (PTY)"),
    ("TerminalShiftTab", "Terminal & Code Viewer", "Send Shift+Tab to terminal (PTY)"),
    ("CopySelection", "Terminal & Code Viewer", "Copy selection"),
];

const CATEGORY_ORDER: &[&str] = &[
    "Global & Window",
    "Chat & Composer",
    "Autocomplete",
    "Panels & Overlays",
    "Browser Surface",
    "Terminal & Code Viewer",
    "Other",
];

/// Friendly label for a key-context predicate string. Longer matches first —
/// several contexts nest `ComposerInput` inside a parent context.
fn friendly_context(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return "Global".to_string();
    }
    for (needle, label) in [
        ("ComposerAutocomplete", "Autocomplete open"),
        ("ConsoleSidebarSearch", "Sidebar search"),
        ("ConsoleSessionRename", "Session rename"),
        ("FloatingComposer", "Floating composer"),
        ("GlobalSearchPanel", "Global search panel"),
        ("BrowserAddress", "Address bar"),
        ("ComposerInput", "Composer"),
        ("Browser", "Browser"),
        ("Terminal", "Terminal"),
        ("CodeViewer", "Code viewer"),
        ("ConsoleMenu", "Menu open"),
    ] {
        if raw.contains(needle) {
            return label.to_string();
        }
    }
    raw.to_string()
}

fn key_label(key: &str, mac: bool) -> String {
    match key {
        "escape" => "Esc".to_string(),
        "backspace" => {
            if mac {
                "⌫".to_string()
            } else {
                "Backspace".to_string()
            }
        }
        "delete" => {
            if mac {
                "⌦".to_string()
            } else {
                "Delete".to_string()
            }
        }
        "left" => "←".to_string(),
        "right" => "→".to_string(),
        "up" => "↑".to_string(),
        "down" => "↓".to_string(),
        "enter" => "Enter".to_string(),
        "tab" => "Tab".to_string(),
        "space" => "Space".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "pageup" => "Page Up".to_string(),
        "pagedown" => "Page Down".to_string(),
        other => other.to_string(),
    }
}

/// Label one keystroke from its modifier flags and key name, as the GPUI
/// client's `keystroke_label` did. The caller reads the modifiers off its own
/// keymap representation.
pub fn keystroke_label(platform: bool, control: bool, alt: bool, shift: bool, key: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let mut label = String::new();
    if platform {
        label.push_str(if mac { "⌘" } else { "Cmd" });
    }
    if control {
        label.push_str("Ctrl");
    }
    if alt {
        label.push_str(if mac { "⌥" } else { "Alt" });
    }
    if shift {
        label.push_str(if mac { "⇧" } else { "Shift" });
    }
    label.push_str(&key_label(key, mac));
    label
}

/// Merge harvested bindings into display rows. Platform duplicate bindings
/// (mac registers both `cmd-*` and `ctrl-*` variants so either works) are
/// collapsed to the preferred one, and same-action same-context bindings
/// (Tab / Enter confirm) merge into one row.
///
/// The GPUI client harvested these from the live keymap; zgx has no keymap to
/// read, so the caller passes `(action, labeled keys, raw context)` tuples
/// from wherever its bindings live.
pub fn shortcuts_from_bindings(
    bindings: impl IntoIterator<Item = (String, Vec<String>, String)>,
) -> Vec<ShortcutInfo> {
    let mut shortcuts: Vec<ShortcutInfo> = Vec::new();
    for (action_name, keys, raw_context) in bindings {
        if action_name.is_empty() {
            continue;
        }
        let context = friendly_context(&raw_context);
        // Prefer the platform modifier over a cross-platform ctrl duplicate.
        let uses_platform = keys
            .iter()
            .any(|key| key.starts_with("⌘") || key.starts_with("Cmd"));
        let uses_ctrl = keys.iter().any(|key| key.starts_with("Ctrl"));
        if uses_ctrl && !uses_platform
            && shortcuts
                .iter()
                .any(|existing| existing.action_name == action_name && existing.context == context)
        {
            continue;
        }
        if let Some(existing) = shortcuts
            .iter_mut()
            .find(|existing| existing.action_name == action_name && existing.context == context)
        {
            for key in keys {
                if !existing.keys.contains(&key) {
                    existing.keys.push(key);
                }
            }
        } else {
            shortcuts.push(ShortcutInfo {
                action_name,
                keys,
                context,
            });
        }
    }
    shortcuts
}

/// Entries the keymap cannot express: menu-only actions and typed prefixes.
fn synthetic_shortcuts() -> Vec<ShortcutInfo> {
    [
        ("NewProject", vec!["Menu".to_string()]),
        ("CheckForUpdates", vec!["Menu".to_string()]),
        ("FileMentionTrigger", vec!["@".to_string()]),
        ("SlashCommandTrigger", vec!["/".to_string()]),
        ("ChatRefTrigger", vec!["$".to_string()]),
    ]
    .into_iter()
    .map(|(action, keys)| ShortcutInfo {
        action_name: action.to_string(),
        keys,
        context: if action == "FileMentionTrigger"
            || action == "SlashCommandTrigger"
            || action == "ChatRefTrigger"
        {
            "Typed in composer".to_string()
        } else {
            "Global".to_string()
        },
    })
    .collect()
}

fn meta_for(action_name: &str) -> Option<(&'static str, &'static str)> {
    // Numbered actions (SwitchSession1…9, SwitchWorkspaceTab1…9) share one
    // metadata row under the unnumbered name.
    let base = action_name.trim_end_matches(|c: char| c.is_ascii_digit());
    ACTION_META
        .iter()
        .find(|meta| meta.0 == base)
        .map(|meta| (meta.1, meta.2))
}

/// Collapse numbered action families (SwitchSession1…9) into a single row so
/// the page shows one "by number" entry instead of nine.
fn collapse_numbered_families(shortcuts: Vec<ShortcutInfo>) -> Vec<ShortcutInfo> {
    let base_of = |name: &str| -> Option<String> {
        let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
        (base != name && base.len() >= 2).then(|| base.to_string())
    };
    let mut collapsed: Vec<ShortcutInfo> = Vec::new();
    let mut family_sizes: HashMap<String, usize> = HashMap::new();
    for shortcut in shortcuts {
        let Some(base) = base_of(&shortcut.action_name) else {
            collapsed.push(shortcut);
            continue;
        };
        let merged = collapsed.iter_mut().any(|existing| {
            base_of(&existing.action_name).as_deref() == Some(base.as_str())
                && existing.context == shortcut.context
                && {
                    for key in &shortcut.keys {
                        if !existing.keys.contains(key) {
                            existing.keys.push(key.clone());
                        }
                    }
                    true
                }
        });
        if merged {
            *family_sizes.entry(base).or_insert(1) += 1;
        } else {
            collapsed.push(shortcut);
        }
    }
    for collapsed_shortcut in &mut collapsed {
        if let Some(base) = base_of(&collapsed_shortcut.action_name)
            && family_sizes.get(&base).copied().unwrap_or(1) > 1
        {
            collapsed_shortcut.action_name = base;
        }
    }
    collapsed
}

/// Derive the display catalog from harvested shortcuts. Every shortcut renders —
/// unknown actions fall back to their action name in an "Other" bucket.
pub fn keybinding_categories(shortcuts: &[ShortcutInfo]) -> Vec<KeybindingCategory> {
    let mut catalog: Vec<ShortcutInfo> = shortcuts.to_vec();
    for synthetic in synthetic_shortcuts() {
        if !catalog
            .iter()
            .any(|shortcut| shortcut.action_name == synthetic.action_name)
        {
            catalog.push(synthetic);
        }
    }
    let catalog = collapse_numbered_families(catalog);

    let mut categories: Vec<KeybindingCategory> = CATEGORY_ORDER
        .iter()
        .map(|title| KeybindingCategory {
            title: title.to_string(),
            entries: Vec::new(),
        })
        .collect();
    let category_index = |title: &str| {
        CATEGORY_ORDER
            .iter()
            .position(|candidate| *candidate == title)
    };

    for shortcut in &catalog {
        let (category, description) = match meta_for(&shortcut.action_name) {
            Some((category, description)) => (category.to_string(), description.to_string()),
            None => ("Other".to_string(), shortcut.action_name.clone()),
        };
        let index = category_index(&category)
            .or_else(|| category_index("Other"))
            .unwrap_or(0);
        categories[index].entries.push(KeybindingEntry {
            action_name: shortcut.action_name.clone(),
            description,
            keys: shortcut.keys.clone(),
            context: if shortcut.context.is_empty() {
                "Global".to_string()
            } else {
                shortcut.context.clone()
            },
        });
    }
    categories.retain(|category| !category.entries.is_empty());
    categories
}

fn key_search_aliases(key: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut base = String::new();
    let (mut has_cmd, mut has_alt, mut has_shift) = (false, false, false);
    for c in key.chars() {
        match c {
            '⌘' => {
                parts.push("cmd command ctrl".to_string());
                has_cmd = true;
            }
            '⌥' => {
                parts.push("alt option opt".to_string());
                has_alt = true;
            }
            '⇧' => {
                parts.push("shift".to_string());
                has_shift = true;
            }
            '⌫' => parts.push("backspace".to_string()),
            '⌦' => parts.push("delete".to_string()),
            _ => base.push(c),
        }
    }
    let letter = base.to_lowercase();
    if !letter.is_empty() {
        parts.push(letter.clone());
    }
    if has_cmd && has_shift {
        parts.push(format!(
            "cmd+shift+{letter} shift+cmd+{letter} ctrl+shift+{letter} shift+ctrl+{letter}"
        ));
    } else if has_cmd && has_alt {
        parts.push(format!("cmd+alt+{letter} alt+cmd+{letter} cmd+opt+{letter} opt+cmd+{letter} ctrl+alt+{letter} alt+ctrl+{letter}"));
    } else if has_cmd {
        parts.push(format!("cmd+{letter} ctrl+{letter} command+{letter}"));
    } else if has_alt {
        parts.push(format!("alt+{letter} opt+{letter} option+{letter}"));
    } else if has_shift {
        parts.push(format!("shift+{letter}"));
    }
    parts.join(" ")
}

fn shortcut_search_text(entry: &KeybindingEntry) -> String {
    let key_blob = entry
        .keys
        .iter()
        .map(|key| key_search_aliases(key))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "{} {} {} {} {}",
        entry.action_name,
        entry.description,
        entry.context,
        entry.keys.join("+"),
        key_blob,
    )
    .to_lowercase()
}

fn entry_matches(entry: &KeybindingEntry, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    shortcut_search_text(entry).contains(&query)
}

fn filter_categories(query: &str, categories: &[KeybindingCategory]) -> Vec<KeybindingCategory> {
    categories
        .iter()
        .filter_map(|category| {
            let entries: Vec<KeybindingEntry> = category
                .entries
                .iter()
                .filter(|entry| entry_matches(entry, query))
                .cloned()
                .collect();
            if entries.is_empty() {
                None
            } else {
                Some(KeybindingCategory {
                    title: category.title.clone(),
                    entries,
                })
            }
        })
        .collect()
}

pub struct KeybindingsPage {
    pub filter_query: String,
    pub search_input: Signal<String>,
    /// The derived catalog. The GPUI client cached it in a global keyed off
    /// the live keymap; zgx has no global store, so the owner builds it once
    /// and passes it in.
    pub categories: Rc<[KeybindingCategory]>,
}

fn key_chip(key: &str) -> View {
    div()
        .px(6.)
        .py(2.)
        .rounded(5.)
        .border(1.)
        .border_color(t("console.border"))
        .bg(t("console.surface"))
        .child(
            text(key.to_string())
                .text_size(11.5)
                .text_color(t("console.text")),
        )
}

impl KeybindingsPage {
    pub fn view(&self) -> View {
        let categories: Vec<KeybindingCategory> = if self.filter_query.trim().is_empty() {
            (*self.categories).to_vec()
        } else {
            filter_categories(&self.filter_query, &self.categories)
        };
        let is_empty = categories.is_empty();

        let mut content = column()
            .gap(16.)
            .child(
                column()
                    .gap(4.)
                    .child(
                        text("Keyboard Shortcuts")
                            .text_size(16.)
                            .font_weight(600)
                            .text_color(t("console.text")),
                    )
                    .child(
                        text(
                            "Every shortcut registered in the app, grouped by surface. Read-only.",
                        )
                        .text_size(12.5)
                        .text_color(t("console.text_secondary")),
                    ),
            )
            .child(
                row()
                    .items_center()
                    .gap(6.)
                    .h(30.)
                    .px(8.)
                    .rounded(7.)
                    .border(1.)
                    .border_color(border_strong())
                    .bg(inset())
                    .child(
                        row()
                            .text_color(t("console.text_ghost"))
                            .child(app_icon(IconName::Search, 13.)),
                    )
                    .child(
                        text_input("Shortcut filter", self.search_input.clone())
                            .grow()
                            .min_w(0.)
                            .text_size(12.)
                            .text_color(t("console.text")),
                    ),
            );

        if is_empty {
            content = content.child(
                column()
                    .p(32.)
                    .rounded(8.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.surface"))
                    .items_center()
                    .justify_center()
                    .gap(8.)
                    .child(
                        row()
                            .text_color(t("console.text_ghost"))
                            .child(app_icon(IconName::Search, 24.)),
                    )
                    .child(
                        text("No shortcuts match this filter.")
                            .text_size(13.)
                            .text_color(t("console.text_secondary")),
                    ),
            );
        } else {
            for category in &categories {
                content = content.child(
                    column()
                        .gap(2.)
                        .child(
                            text(category.title.clone())
                                .text_size(12.)
                                .font_weight(600)
                                .text_color(t("console.text_secondary")),
                        )
                        .child(
                            column()
                                .px(12.)
                                .rounded(8.)
                                .border(1.)
                                .border_color(t("console.border"))
                                .bg(t("console.raised"))
                                .children(
                                    category
                                        .entries
                                        .iter()
                                        .enumerate()
                                        .flat_map(|(index, entry)| {
                                            let mut items = Vec::new();
                                            // zgx styles no per-side borders, so
                                            // the GPUI row separators are thin
                                            // divider divs between rows.
                                            if index > 0 {
                                                items.push(
                                                    div()
                                                        .w_full()
                                                        .h(1.)
                                                        .bg(t("console.border")),
                                                );
                                            }
                                            items.push(self.entry_row(entry));
                                            items
                                        }),
                                ),
                        ),
                );
            }
        }

        content
    }

    fn entry_row(&self, entry: &KeybindingEntry) -> View {
        row()
            .py(7.)
            .items_center()
            .justify_between()
            .gap(12.)
            .child(
                column()
                    .gap(2.)
                    .min_w(0.)
                    .grow()
                    .child(
                        text(entry.description.clone())
                            .text_size(13.)
                            .text_color(t("console.text"))
                            .truncate(),
                    )
                    .child(
                        text(format!("{} · {}", entry.action_name, entry.context))
                            .text_size(11.)
                            .text_color(t("console.text_tertiary")),
                    ),
            )
            .child(
                row()
                    .items_center()
                    .gap(4.)
                    .children(entry.keys.iter().map(|key| key_chip(key))),
            )
    }
}

// ---------------------------------------------------------------------------
// Browser page
// ---------------------------------------------------------------------------

/// One row in the profile picker.
#[derive(Clone, Debug)]
pub struct BrowserProfileRow {
    pub id: String,
    pub name: String,
}

pub struct BrowserPage {
    /// Chrome profiles with data on this machine.
    pub profiles: Vec<BrowserProfileRow>,
    pub selected_profile: Option<usize>,
    pub loading_profiles: bool,
    pub importing: bool,
    /// Import result / error line.
    pub status: Option<String>,
    pub history_count: usize,
    pub on_refresh_profiles: Rc<dyn Fn()>,
    pub on_select_profile: Rc<dyn Fn(usize)>,
    pub on_import: Rc<dyn Fn()>,
}

impl BrowserPage {
    pub fn view(&self) -> View {
        let mut container = column().gap(16.).child(
            column()
                .gap(4.)
                .child(
                    text("Browser")
                        .text_size(16.)
                        .font_weight(600)
                        .text_color(t("console.text")),
                )
                .child(
                    text(
                        "Import your Chrome profile into the built-in browser: its history feeds the address bar, and its cookies log you in where you already are.",
                    )
                    .text_size(12.5)
                    .text_color(t("console.text_secondary")),
                ),
        );

        // History summary: the store keeps unique sites, not raw visits.
        container = container.child(
            row()
                .items_center()
                .gap(8.)
                .child(
                    text(format!(
                        "{} {} in history",
                        self.history_count,
                        if self.history_count == 1 {
                            "site"
                        } else {
                            "sites"
                        }
                    ))
                    .text_size(12.5)
                    .text_color(t("console.text_secondary")),
                )
                .child(
                    text("(repeated Chrome visits merge into one entry)")
                        .text_size(11.5)
                        .text_color(t("console.text_tertiary")),
                ),
        );

        let profiles_card = if self.loading_profiles {
            column()
                .p(24.)
                .rounded(8.)
                .border(1.)
                .border_color(t("console.border"))
                .bg(t("console.surface"))
                .items_center()
                .gap(8.)
                .child(
                    text("Looking for Chrome profiles…")
                        .text_size(12.5)
                        .text_color(t("console.text_secondary")),
                )
        } else if self.profiles.is_empty() {
            column()
                .p(24.)
                .rounded(8.)
                .border(1.)
                .border_color(t("console.border"))
                .bg(t("console.surface"))
                .items_center()
                .justify_center()
                .gap(8.)
                .child(
                    row()
                        .text_color(t("console.text_ghost"))
                        .child(app_icon(IconName::Globe, 24.)),
                )
                .child(
                    text("No Chrome profiles found on this machine.")
                        .text_size(13.)
                        .text_color(t("console.text_secondary")),
                )
        } else {
            column()
                .rounded(8.)
                .border(1.)
                .border_color(t("console.border"))
                .bg(t("console.surface"))
                .overflow_hidden()
                .children(
                    self.profiles
                        .iter()
                        .enumerate()
                        .map(|(index, profile)| self.profile_row(index, profile)),
                )
        };

        container = container.child(
            column()
                .gap(8.)
                .child(
                    text("Import from Chrome")
                        .text_size(13.)
                        .font_weight(600)
                        .text_color(t("console.text")),
                )
                .child(profiles_card)
                .child(
                    row()
                        .items_center()
                        .gap(10.)
                        .child(
                            button()
                                .rounded(6.)
                                .border(1.)
                                .border_color(t("console.border"))
                                .px(10.)
                                .py(6.)
                                .text_size(12.)
                                .cursor(Cursor::Pointer)
                                .hover(|s| s.bg(t("console.overlay")))
                                .on_click({ let f = self.on_refresh_profiles.clone(); move || f() })
                                .child(
                                    text("Refresh profiles")
                                        .text_color(t("console.text_secondary")),
                                ),
                        )
                        .child(self.import_button()),
                ),
        );

        if let Some(status) = &self.status {
            container = container.child(
                div()
                    .p(10.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.canvas"))
                    .child(
                        text(status.clone())
                            .text_size(12.)
                            .text_color(t("console.text_secondary")),
                    ),
            );
        }

        container.child(
            text(
                "macOS asks once to let Console read the Chrome cookie encryption key. Cookies decrypt in memory and go straight into Console's webview — they are never written to disk, and imported history stays on this machine.",
            )
            .text_size(11.5)
            .text_color(t("console.text_tertiary")),
        )
    }

    fn profile_row(&self, index: usize, profile: &BrowserProfileRow) -> View {
        let selected = self.selected_profile == Some(index);
        button()
            .cursor(Cursor::Pointer)
            .bg(if selected {
                t("console.overlay_strong")
            } else {
                t("console.surface")
            })
            .hover(|s| s.bg(t("console.overlay")))
            .tooltip(profile.id.clone())
            .on_click({
                let on_select = self.on_select_profile.clone();
                move || on_select(index)
            })
            .items_center()
            .gap(10.)
            .px(12.)
            .py(10.)
            .child(
                column()
                    .grow()
                    .min_w(0.)
                    .gap(2.)
                    .child(
                        row()
                            .items_center()
                            .gap(6.)
                            .child(
                                text(profile.name.clone())
                                    .text_size(13.5)
                                    .font_weight(500)
                                    .text_color(t("console.text")),
                            )
                            .children(selected.then(|| {
                                div()
                                    .rounded(3.)
                                    .bg(t("console.accent"))
                                    .px(5.)
                                    .child(
                                        text("selected")
                                            .text_size(10.)
                                            .font_weight(500)
                                            .text_color(on_inverse()),
                                    )
                            })),
                    )
                    .child(
                        text(profile.id.clone())
                            .text_size(11.5)
                            .text_color(t("console.text_tertiary")),
                    ),
            )
    }

    fn import_button(&self) -> View {
        let disabled = self.importing || self.selected_profile.is_none();
        let mut import = button()
            .rounded(6.)
            .bg(t("console.accent"))
            .px(12.)
            .py(6.)
            .text_size(12.)
            .font_weight(500)
            .cursor(Cursor::Pointer)
            .tooltip("Import history and cookies from the selected profile")
            .on_click({
                let on_import = self.on_import.clone();
                let disabled = disabled;
                move || {
                    if !disabled {
                        on_import();
                    }
                }
            })
            .child(
                text(if self.importing { "Importing…" } else { "Import" })
                    .text_color(on_inverse()),
            );
        if disabled {
            import = import.opacity(0.4);
        } else {
            import = import.hover(|s| s.opacity(0.9));
        }
        import
    }
}

// ---------------------------------------------------------------------------
// Updates page
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available {
        build: u64,
    },
    Downloading(f32),
    Failed(String),
}

pub struct UpdatesPage {
    /// None for a local build, which has no number to compare.
    pub installed_build: Option<u64>,
    pub status: UpdateStatus,
    pub on_check: Rc<dyn Fn()>,
    pub on_install: Rc<dyn Fn()>,
}

impl UpdatesPage {
    pub fn view(&self) -> View {
        let installed = match self.installed_build {
            Some(build) => format!("Installed build {build}"),
            None => "Local build".to_string(),
        };
        let summary = match &self.status {
            UpdateStatus::Idle => installed,
            UpdateStatus::Checking => "Checking for updates…".to_string(),
            UpdateStatus::UpToDate => format!("You're on the latest version. {installed}."),
            UpdateStatus::Available { build } => {
                format!("Build {build} is available. {installed}.")
            }
            UpdateStatus::Downloading(progress) => {
                format!("Downloading update… {}%", (*progress * 100.0) as u32)
            }
            UpdateStatus::Failed(message) => message.clone(),
        };
        let failed = matches!(self.status, UpdateStatus::Failed(_));
        let busy = matches!(
            self.status,
            UpdateStatus::Checking | UpdateStatus::Downloading(_)
        );
        let available = matches!(self.status, UpdateStatus::Available { .. });
        let disabled = busy || self.installed_build.is_none();

        let mut action = accent_button(
            if available {
                "Install and restart"
            } else {
                "Check for updates"
            },
            {
                let f = if available {
                    self.on_install.clone()
                } else {
                    self.on_check.clone()
                };
                move || f()
            },
        )
        .px(12.)
        .py(6.);
        if disabled {
            action = action.opacity(0.4);
        }

        column()
            .gap(16.)
            .child(
                column()
                    .gap(4.)
                    .child(
                        text("Updates")
                            .text_size(16.)
                            .font_weight(600)
                            .text_color(t("console.text")),
                    )
                    .child(
                        text("Console restarts to finish installing an update.")
                            .text_size(12.5)
                            .text_color(t("console.text_secondary")),
                    ),
            )
            .child(
                div()
                    .p(12.)
                    .rounded(8.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.surface"))
                    .child(
                        text(summary).text_size(12.5).text_color(if failed {
                            danger()
                        } else {
                            t("console.text_secondary")
                        }),
                    ),
            )
            .child(row().child(action))
    }
}








