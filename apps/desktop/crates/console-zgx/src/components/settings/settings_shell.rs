//! The settings window chrome, as GPUI `settings_shell.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/settings_shell.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use crate::icons::{IconName, app_icon};
use std::rc::Rc;
use zgx::{compose::View, reactive::Signal, scene::Color, theme::Themed};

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
                .child(
                    row()
                        .text_color(t("console.text"))
                        .child(app_icon(IconName::Settings, 16.)),
                )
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
        nav = nav.child(
            column()
                .gap(12.)
                .children(SETTINGS_GROUPS.iter().map(|group| {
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
                })),
        );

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
                scroll(self.scroll_offset).grow().min_w(0.).h_full().child(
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
