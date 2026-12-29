//! Experimental features of one server. The server supplies the rows.

use super::kit::{card, empty, error_note, note, page, row, switch};
use crate::primitives::icons::IconName;
use crate::primitives::motion;
use crate::theme::Theme;
use console_core::services::ExperimentalFeature;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use std::rc::Rc;

#[derive(IntoElement)]
pub struct ExperimentalPage {
    /// None until the server has answered, or when it is too old to.
    pub features: Option<Vec<ExperimentalFeature>>,
    /// Choices kept by this app, shown whatever the server says.
    pub device_features: Vec<ExperimentalFeature>,
    pub loading: bool,
    /// Id of the one feature whose change is still running, if any.
    pub pending: Option<String>,
    pub error: Option<String>,
    pub on_toggle: Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static>,
}

impl RenderOnce for ExperimentalPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let loading = self.loading && self.features.is_none();
        let outdated = !loading && self.features.is_none() && self.error.is_none();

        page(
            &theme,
            "Experimental",
            "Features still being tried out. Changes apply to this server right away.",
            None,
        )
        .when(!self.device_features.is_empty(), |el| {
            el.child(note(&theme, "This device"))
                .child(card(&theme).children(feature_rows(
                    &theme,
                    self.device_features,
                    None,
                    &self.on_toggle,
                )))
        })
        .when_some(self.error, |el, error| el.child(error_note(&theme, error)))
        .when(loading, |el| {
            el.child(
                card(&theme)
                    .items_center()
                    .gap(px(8.0))
                    .py(px(48.0))
                    .child(motion::spin(IconName::LoadingDot, 14.0, theme.accent))
                    .child(note(&theme, "Loading features…")),
            )
        })
        .when(outdated, |el| {
            el.child(empty(
                &theme,
                IconName::Zap,
                "Update this server to use experimental features.",
            ))
        })
        .when_some(self.features, |el, features| {
            el.child(card(&theme).children(feature_rows(
                &theme,
                features,
                self.pending.as_deref(),
                &self.on_toggle,
            )))
        })
    }
}

fn feature_rows(
    theme: &Theme,
    features: Vec<ExperimentalFeature>,
    pending: Option<&str>,
    on_toggle: &Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static>,
) -> impl Iterator<Item = gpui::Div> {
    let theme = theme.clone();
    let pending = pending.map(str::to_owned);
    let on_toggle = on_toggle.clone();
    features
        .into_iter()
        .enumerate()
        .map(move |(index, feature)| {
            let on_toggle = on_toggle.clone();
            let enabled = feature.enabled;
            let is_pending = pending.as_deref() == Some(feature.id.as_str());
            let toggle_id = ElementId::from(format!("feature-toggle-{}", feature.id));
            let id = feature.id;

            row(&theme, index)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .when(is_pending, |el| el.opacity(0.6))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(feature.name),
                        )
                        .child(note(&theme, feature.description).truncate()),
                )
                .child(
                    // The fixed width reserves the spinner space, so the row does not jump when it appears.
                    div()
                        .flex_none()
                        .w(px(54.0))
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(8.0))
                        .when(is_pending, |el| {
                            el.child(motion::spin(
                                IconName::LoaderCircle,
                                14.0,
                                theme.text_secondary,
                            ))
                        })
                        .child(
                            switch(&theme, enabled)
                                .id(toggle_id)
                                .when(!is_pending, |el| {
                                    el.cursor_pointer().on_click(move |_, window, cx| {
                                        (on_toggle)(id.clone(), !enabled, window, cx)
                                    })
                                })
                                .when(is_pending, |el| el.opacity(0.5)),
                        ),
                )
        })
}
