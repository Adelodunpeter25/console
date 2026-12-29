//! Browser settings page: Chrome data import (profiles, history, cookies).

use super::kit::{button, card, empty, note, page, quiet_button, row, row_text, section};
use crate::primitives::icons::{IconName, app_icon};
use crate::theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use std::rc::Rc;

#[derive(Clone, Debug)]
pub struct BrowserProfileRow {
    pub id: String,
    pub name: String,
}

#[derive(IntoElement)]
pub struct BrowserPage {
    /// Chrome profiles with data on this machine.
    pub profiles: Vec<BrowserProfileRow>,
    pub selected_profile: Option<usize>,
    pub loading_profiles: bool,
    pub importing: bool,
    /// Import result / error line.
    pub status: Option<String>,
    pub history_count: usize,
    pub on_refresh_profiles: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_select_profile: Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>,
    pub on_import: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

impl RenderOnce for BrowserPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let on_refresh = self.on_refresh_profiles.clone();
        let on_import = self.on_import.clone();

        let history = format!(
            "{} {} in history · repeated visits merge into one",
            self.history_count,
            if self.history_count == 1 {
                "site"
            } else {
                "sites"
            }
        );

        let profiles = if self.loading_profiles {
            card(&theme).child(row(&theme, 0).child(note(&theme, "Looking for Chrome profiles…")))
        } else if self.profiles.is_empty() {
            empty(
                &theme,
                IconName::Globe,
                "No Chrome profiles found on this machine.",
            )
        } else {
            card(&theme).children(self.profiles.iter().enumerate().map(|(index, profile)| {
                let on_select = self.on_select_profile.clone();
                let selected = self.selected_profile == Some(index);
                row(&theme, index)
                    .id(ElementId::from(format!("chrome-profile-{}", profile.id)))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.overlay))
                    .on_click(move |_event, window, cx| (on_select)(index, window, cx))
                    .child(app_icon(IconName::CircleUser, 18.0, theme.text_secondary))
                    .child(row_text(
                        &theme,
                        profile.name.clone(),
                        profile.id.clone(),
                        theme.text_secondary,
                    ))
                    .when(selected, |el| {
                        el.child(app_icon(IconName::Check, 16.0, theme.success))
                    })
            }))
        };

        let disabled = self.importing || self.selected_profile.is_none();
        let import = button(
            &theme,
            "browser-import-run",
            if self.importing {
                "Importing…"
            } else {
                "Import profile"
            },
            true,
            move |window, cx| {
                if !disabled {
                    (on_import)(window, cx);
                }
            },
        )
        .when(disabled, |el| el.opacity(0.4));

        page(
            &theme,
            "Browser",
            "Import a Chrome profile so the built-in browser has your history and sign-ins.",
            None,
        )
        .child(section(
            &theme,
            "Choose a Chrome profile",
            Some(quiet_button(
                &theme,
                "browser-import-refresh",
                "Refresh profiles",
                move |window, cx| (on_refresh)(window, cx),
            )),
            profiles,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(note(&theme, history).flex_1())
                .child(import),
        )
        .when_some(self.status.clone(), |el, status| {
            el.child(card(&theme).child(row(&theme, 0).child(note(&theme, status))))
        })
        .child(note(
            &theme,
            "macOS asks once to let Console read the Chrome cookie key. Cookies decrypt in memory and are never written to disk. History stays on this machine.",
        ))
    }
}
