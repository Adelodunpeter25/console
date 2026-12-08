//! The integrations page, as GPUI `integrations_page.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/integrations_page.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use console_core::IntegrationStatus;
use std::rc::Rc;
use zgx::compose::View;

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
            page = page.child(
                column().gap(10.).children(
                    self.integrations
                        .iter()
                        .map(|integration| self.integration_row(integration)),
                ),
            );
        }
        page
    }

    fn refresh_button(&self) -> View {
        let mut refresh = ghost_button(
            if self.loading {
                "Checking…"
            } else {
                "Refresh"
            },
            {
                let f = self.on_refresh.clone();
                move || f()
            },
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
                if self.loading {
                    "Installing…"
                } else {
                    "Install"
                },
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
