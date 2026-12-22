use super::SettingsTab;
use crate::primitives::icons::{IconName, app_icon};
use crate::theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::rc::Rc;

/// The width of the settings navigation column.
pub const SETTINGS_NAV_WIDTH: f32 = 232.0;

struct SettingsGroup {
    title: &'static str,
    tabs: &'static [(SettingsTab, IconName, &'static str)],
}

/// The settings are grouped the same way the phone app groups them, so the
/// two clients read as one product: the same names, in the same places.
const SETTINGS_GROUPS: &[SettingsGroup] = &[
    SettingsGroup {
        title: "Account",
        tabs: &[(SettingsTab::Account, IconName::User, "Account")],
    },
    SettingsGroup {
        title: "Connections",
        tabs: &[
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
            (SettingsTab::Prompts, IconName::Compose, "Prompts"),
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

#[derive(IntoElement)]
pub struct SettingsShell {
    pub active_tab: SettingsTab,
    pub on_select_tab: Rc<dyn Fn(SettingsTab, &mut Window, &mut App) + 'static>,
    pub content: AnyElement,
    /// The server the pages show, as a chip under the title. Absent with one server.
    pub server_selector: Option<AnyElement>,
}

impl SettingsShell {
    pub fn new(
        active_tab: SettingsTab,
        on_select_tab: Rc<dyn Fn(SettingsTab, &mut Window, &mut App) + 'static>,
        content: impl IntoElement,
    ) -> Self {
        Self {
            active_tab,
            on_select_tab,
            content: content.into_any_element(),
            server_selector: None,
        }
    }

    pub fn server_selector(mut self, selector: Option<impl IntoElement>) -> Self {
        self.server_selector = selector.map(IntoElement::into_any_element);
        self
    }
}

impl RenderOnce for SettingsShell {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let on_select = self.on_select_tab.clone();

        div()
            .flex()
            .size_full()
            .bg(theme.canvas)
            .text_color(theme.text)
            .child(
                div()
                    .w(px(SETTINGS_NAV_WIDTH))
                    .flex_shrink_0()
                    .h_full()
                    .border_r_1()
                    .border_color(theme.sidebar_border)
                    .bg(theme.sidebar)
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .pt(px(8.0))
                    .pb(px(16.0))
                    .px(px(12.0))
                    .id("settings-nav")
                    .overflow_y_scroll()
                    .children(
                        self.server_selector
                            .map(|selector| div().px(px(10.0)).child(selector)),
                    )
                    .children(SETTINGS_GROUPS.iter().map(|group| {
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .px(px(10.0))
                                    .pt(px(12.0))
                                    .pb(px(4.0))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_tertiary)
                                    .child(group.title),
                            )
                            .children(group.tabs.iter().map(|(tab, icon_name, label)| {
                                let is_active = self.active_tab == *tab;
                                let on_tab_click = on_select.clone();
                                let tab_val = *tab;

                                div()
                                    .id(ElementId::from(format!("settings-tab-{:?}", tab)))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .h(px(32.0))
                                    .px(px(10.0))
                                    .rounded(px(7.0))
                                    .cursor_pointer()
                                    .when(is_active, |el| el.bg(theme.overlay_strong))
                                    .when(!is_active, |el| el.hover(|s| s.bg(theme.overlay)))
                                    .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                        cx.stop_propagation();
                                        (on_tab_click)(tab_val, window, cx);
                                    })
                                    .child(app_icon(
                                        *icon_name,
                                        15.0,
                                        if is_active {
                                            theme.text
                                        } else {
                                            theme.text_secondary
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(if is_active {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if is_active {
                                                theme.text
                                            } else {
                                                theme.text_secondary
                                            })
                                            .child(*label),
                                    )
                            }))
                    })),
            )
            // Right content container with readable max-width and comfortable padding
            .child(
                div()
                    .id("settings-content-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(824.0))
                            .mx_auto()
                            .pt(px(32.0))
                            .pb(px(40.0))
                            .px(px(32.0))
                            .child(self.content),
                    ),
            )
    }
}
