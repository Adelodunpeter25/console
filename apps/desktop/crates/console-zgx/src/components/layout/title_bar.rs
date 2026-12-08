use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::{Action, TITLEBAR_HEIGHT};

/// Leading inset in the title bar: reserved for the macOS traffic lights,
/// normal padding when the window keeps its native system titlebar.
const LEADING_INSET: f32 = if cfg!(target_os = "macos") { 72.0 } else { 8.0 };

/// The action in the title bar's leading slot.
pub enum LeadingAction {
    /// Show or hide the session sidebar.
    SidebarToggle,
    /// Go back to whatever the window was showing before: the views that take
    /// the window over have no sidebar to toggle, but they do have a way back.
    Back(Action),
}

/// Full-width window title bar, mirroring the GPUI `TitleBar`: `title` centered
/// (e.g. "can you see this image — Gpui-ui"), a sidebar toggle on the left and
/// the ports popover on the right.
pub struct TitleBar {
    title: Option<String>,
    sidebar_width: f32,
    on_toggle_sidebar: Action,
    leading: LeadingAction,
    ports_element: Option<View>,
}

impl TitleBar {
    pub fn new(title: Option<String>, sidebar_width: f32, on_toggle_sidebar: Action) -> Self {
        Self {
            title,
            sidebar_width,
            on_toggle_sidebar,
            leading: LeadingAction::SidebarToggle,
            ports_element: None,
        }
    }

    /// Replace the sidebar toggle with a back arrow.
    pub fn with_back_action(mut self, on_back: Action) -> Self {
        self.leading = LeadingAction::Back(on_back);
        self
    }

    pub fn with_ports(mut self, ports: Option<View>) -> Self {
        self.ports_element = ports;
        self
    }

    /// Render into a plain compose view. There is no fullscreen query in zgx,
    /// so the leading inset is the constant rather than the window's state.
    pub fn render(self) -> View {
        let on_toggle = self.on_toggle_sidebar;
        let title = self.title;
        let sidebar_width = self.sidebar_width;
        let leading_inset = LEADING_INSET;

        let leading_button =
            |id: &'static str, icon: IconName, tooltip: &'static str, on_click: Action| {
                row()
                    .id(id)
                    .mt(4.)
                    .w(26.)
                    .h(26.)
                    .rounded(6.)
                    .items_center()
                    .justify_center()
                    .text_color(token("console.text_tertiary"))
                    .hover(|style| style.bg(token("console.overlay")))
                    .active(|style| style.bg(token("console.overlay_strong")))
                    .tooltip(tooltip)
                    .child(app_icon(icon, 14.))
                    .on_click(move || on_click())
            };

        row()
            .id("window-titlebar")
            .h(TITLEBAR_HEIGHT)
            .w_full()
            .items_center()
            .bg(token("console.sidebar"))
            .border(1.)
            .border_color(token("console.border"))
            .child(
                // Left: sidebar-width block keeps the center title optically
                // centered. On macOS the toggle sits right after the traffic
                // lights; elsewhere the window keeps its native titlebar, so a
                // normal inset is enough.
                row()
                    .w(sidebar_width)
                    .shrink_0()
                    .items_center()
                    .pl(leading_inset)
                    .child(match self.leading {
                        LeadingAction::SidebarToggle => leading_button(
                            "titlebar-sidebar-toggle",
                            IconName::PanelLeft,
                            "Toggle sidebar",
                            on_toggle,
                        ),
                        LeadingAction::Back(on_back) => {
                            leading_button("titlebar-back", IconName::ArrowLeft, "Back", on_back)
                        }
                    }),
            )
            // Center: the selected session's chat title — folder name. It is
            // dead-center because the side blocks are equal width.
            .child(
                div()
                    .grow()
                    .flex()
                    .justify_center()
                    .min_w(0.)
                    .when_some(title, |el, title| {
                        let single_line = title
                            .lines()
                            .find(|line| !line.trim().is_empty())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        el.child(
                            text(single_line)
                                .truncate()
                                .max_w(480.)
                                .text_size(12.)
                                .text_color(token("console.text_secondary")),
                        )
                    }),
            )
            // Right: ports popover
            .child(
                row()
                    .w(sidebar_width)
                    .shrink_0()
                    .items_center()
                    .justify_end()
                    .gap(4.)
                    .pr(12.)
                    .when_some(self.ports_element, |el, ports| el.child(ports)),
            )
    }
}
