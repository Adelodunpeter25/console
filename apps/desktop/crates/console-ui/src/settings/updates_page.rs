//! Updates settings page: check for, download and install a newer build.

use super::kit::{button, card, led, page, row};
use crate::theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::{App, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px};
use std::rc::Rc;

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

#[derive(IntoElement)]
pub struct UpdatesPage {
    /// None for a local build, which has no number to compare.
    pub installed_build: Option<u64>,
    pub status: UpdateStatus,
    pub on_check: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_install: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

impl RenderOnce for UpdatesPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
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
                format!("Downloading update… {}%", (progress * 100.0) as u32)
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
        let on_click = if available {
            self.on_install
        } else {
            self.on_check
        };

        let color = if failed {
            theme.danger
        } else {
            theme.text_secondary
        };
        let dot = if failed {
            theme.danger
        } else if available {
            theme.warning
        } else {
            theme.text_ghost
        };
        let action = button(
            &theme,
            "updates-action",
            if available {
                "Install and restart"
            } else {
                "Check for updates"
            },
            available,
            move |window, cx| {
                if !disabled {
                    (on_click)(window, cx);
                }
            },
        )
        .when(disabled, |el| el.opacity(0.4));

        page(
            &theme,
            "Updates",
            "Console restarts to finish installing an update.",
            None,
        )
        .child(
            card(&theme).child(
                row(&theme, 0)
                    .child(led(dot))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(color)
                            .text_size(px(13.0))
                            .child(summary),
                    )
                    .child(action),
            ),
        )
    }
}
