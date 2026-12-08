//! The Chrome import page, as GPUI `browser_page.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/browser_page.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use crate::icons::{IconName, app_icon};
use std::rc::Rc;
use zgx::compose::View;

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
                                .on_click({
                                    let f = self.on_refresh_profiles.clone();
                                    move || f()
                                })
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
                                div().rounded(3.).bg(t("console.accent")).px(5.).child(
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
                text(if self.importing {
                    "Importing…"
                } else {
                    "Import"
                })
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
