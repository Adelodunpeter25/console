//! Integrations settings page: helper tools the *server* shells out to
//! (gh CLI, the Linux desktop stack), with live installed/missing status and
//! an Install button that runs the official setup on the server.
//!
//! Detection runs live server-side on every refresh, so installing then
//! hitting Refresh flips the row with no restart.

use super::kit::{
    button, card, error_note, icon_button_labelled, note, page, row, row_text, section, tag,
};
use crate::primitives::icons::IconName;
use crate::theme::Theme;
use console_core::types::IntegrationStatus;
use gpui::prelude::FluentBuilder;
use gpui::{App, ElementId, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px};
use std::rc::Rc;

#[derive(IntoElement)]
pub struct IntegrationsPage {
    pub integrations: Vec<IntegrationStatus>,
    pub loading: bool,
    pub error: Option<String>,
    pub on_refresh: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    /// Install a missing integration the official way for the server's
    /// platform. Shown only on rows that report not installed.
    pub on_install: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    /// Update an outdated integration to its latest release. Shown only
    /// on rows that report an update available.
    pub on_update: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
}

impl RenderOnce for IntegrationsPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);

        let loading = self.loading;
        let on_refresh = self.on_refresh.clone();
        let refresh = icon_button_labelled(
            &theme,
            "integrations-refresh",
            IconName::Refresh,
            if loading { "Checking…" } else { "Refresh" },
            false,
            move |window, cx| {
                if !loading {
                    (on_refresh)(window, cx);
                }
            },
        )
        .when(loading, |el| el.opacity(0.5));

        let (installed, available): (Vec<_>, Vec<_>) = self
            .integrations
            .iter()
            .partition(|row| row.installed.unwrap_or(false));
        let group = |title: &'static str, rows: Vec<&IntegrationStatus>| {
            (!rows.is_empty()).then(|| {
                section(
                    &theme,
                    title,
                    None::<gpui::Div>,
                    card(&theme).children(rows.into_iter().enumerate().map(|(index, item)| {
                        integration_row(
                            index,
                            item,
                            loading,
                            self.on_install.clone(),
                            self.on_update.clone(),
                            &theme,
                        )
                    })),
                )
            })
        };

        page(
            &theme,
            "Integrations",
            "Helper tools the server uses on your behalf, checked live.",
            Some(refresh.into_any_element()),
        )
        .when_some(self.error.clone(), |el, err| {
            el.child(error_note(&theme, err))
        })
        .when(self.integrations.is_empty(), |el| {
            el.child(note(
                &theme,
                if loading {
                    "Checking the server…"
                } else {
                    "No integrations reported."
                },
            ))
        })
        .children(group("Installed", installed))
        .children(group("Available", available))
    }
}

fn integration_row(
    index: usize,
    item: &IntegrationStatus,
    loading: bool,
    on_install: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_update: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    theme: &Theme,
) -> impl IntoElement {
    // A missing `installed` key reads as not installed, never as unknown.
    let installed = item.installed.unwrap_or(false);
    let update_available = item.update_available.unwrap_or(false);
    let (status, color) = if !installed && item.install_percent.unwrap_or(0) > 0 {
        (Box::leak(format!("Downloading \u{2026} {}%", item.install_percent.unwrap_or(0)).into_boxed_str()) as &str, theme.warning)
    } else if !installed {
        ("Not installed", theme.text_secondary)
    } else if update_available {
        ("Update available", theme.warning)
    } else {
        ("Installed", theme.success)
    };

    let detail = if installed {
        [
            item.version.as_ref().map(|v| format!("v{v}")),
            item.binary_path.clone(),
            item.latest_version
                .as_ref()
                .filter(|_| update_available)
                .map(|v| format!("v{v} available")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    } else {
        format!("Install with: {} · {}", item.install_hint, item.install_url)
    };

    let action = (!installed || update_available).then(|| {
        let id = item.id.clone();
        let run = if installed { on_update } else { on_install };
        let label = match (installed, loading) {
            (false, false) => "Install",
            (false, true) => "Installing…",
            (true, false) => "Update",
            (true, true) => "Updating…",
        };
        button(
            theme,
            ElementId::from(format!("integrations-action-{}", item.id)),
            label,
            !installed,
            move |window, cx| {
                if !loading {
                    (run)(id.clone(), window, cx);
                }
            },
        )
        .when(loading, |el| el.opacity(0.5))
    });

    row(theme, index)
        .child(
            row_text(
                theme,
                item.name.clone(),
                item.description.clone(),
                theme.text_secondary,
            )
            .when(!detail.is_empty(), |el| {
                el.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme.text_tertiary)
                        .child(detail),
                )
            }),
        )
        .child(tag(theme, status, color))
        .children(action)
}
