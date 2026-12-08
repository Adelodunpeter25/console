//! The updates page, as GPUI `updates_page.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/updates_page.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use std::rc::Rc;
use zgx::compose::View;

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
                    .child(text(summary).text_size(12.5).text_color(if failed {
                        danger()
                    } else {
                        t("console.text_secondary")
                    })),
            )
            .child(row().child(action))
    }
}
