use super::kit::{
    button, card, icon_button_labelled, led, note, page, row, row_text, section, tag,
};
use super::usage_stats_view::{underline_tabs, usage_stats_view};
use crate::primitives::icons::IconName;
use crate::theme::Theme;
use console_core::types::{
    AuthStatusResponse, ProviderCatalogEntry, ProviderCredentialStatus, UsageLimit, UsageReport,
    UsageStats, auth_status_for,
};
use gpui::prelude::FluentBuilder;
use gpui::{App, ElementId, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(IntoElement)]
pub struct UsagePage {
    pub reports: Option<Rc<HashMap<String, Option<UsageReport>>>>,
    pub providers: Rc<[ProviderCatalogEntry]>,
    pub auth_status: Option<AuthStatusResponse>,
    /// Pasted provider API keys, keyed by provider id. Only "is there a key"
    /// is read here — the key itself never reaches a client.
    pub credentials: Rc<HashMap<String, ProviderCredentialStatus>>,
    pub loading: bool,
    pub show_stats: bool,
    pub stats: Option<Rc<UsageStats>>,
    pub stats_days: i32,
    pub stats_loading: bool,
    pub on_view: Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>,
    pub on_days: Rc<dyn Fn(i32, &mut Window, &mut App) + 'static>,
    pub on_refresh: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_login: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
}

// The server precomputes reset labels ("resets in 3h 20m") in
// ToProtoReport; this local fallback only covers hand-made reports in
// tests/previews that carry a raw resets_at.

impl RenderOnce for UsagePage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let on_refresh = self.on_refresh.clone();
        let on_login = self.on_login.clone();
        let auth_status = self.auth_status.clone();
        let is_loading = self.loading || (self.show_stats && self.stats_loading);
        let show_stats = self.show_stats;
        let view_toggle = {
            let (on_a, on_b) = (self.on_view.clone(), self.on_view.clone());
            let a: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |w, cx| (on_a)(false, w, cx));
            let b: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |w, cx| (on_b)(true, w, cx));
            underline_tabs(
                &theme,
                "usage-view",
                vec![
                    ("Limits".into(), !show_stats, a),
                    ("Token usage".into(), show_stats, b),
                ],
            )
        };
        let stats_view = show_stats.then(|| {
            usage_stats_view(
                &theme,
                self.stats.as_deref(),
                self.stats_loading,
                self.stats_days,
                self.on_days.clone(),
            )
        });

        let reports_map = self.reports.clone();

        let refresh = icon_button_labelled(
            &theme,
            "btn-refresh-usage",
            IconName::Refresh,
            if is_loading {
                "Refreshing…"
            } else {
                "Refresh"
            },
            false,
            move |window, cx| (on_refresh)(window, cx),
        );

        page(
            &theme,
            "Usage",
            if show_stats {
                "Tokens and cache hit rate from runs on this server."
            } else {
                "Quota and rate limits across your providers."
            },
            Some(refresh.into_any_element()),
        )
        .child(view_toggle)
        .when(!show_stats, |root| {
            root.child(
                div().flex().flex_col().gap(px(24.0)).children(
                    self.providers
                        .iter()
                        .filter(|p| {
                            matches!(
                                p.name.as_str(),
                                "antigravity" | "codex" | "claude" | "opencode"
                            )
                        })
                        .map(|provider| {
                            let provider_id = provider.name.clone();
                            let prov_status = auth_status
                                .as_ref()
                                .and_then(|st| auth_status_for(st, &provider_id));

                            // A provider with a pasted key has no OAuth session,
                            // so "signed in" means a key is configured.
                            let uses_api_key = provider.auth_method == "api-key";
                            let key_configured = self
                                .credentials
                                .get(&provider_id)
                                .and_then(|c| c.configured)
                                .unwrap_or(false);

                            let is_logged_in = if uses_api_key {
                                key_configured
                            } else {
                                prov_status.is_some_and(|s| s.logged_in)
                            };
                            let user_email = prov_status.and_then(|s| s.email.clone());

                            let report_opt = reports_map
                                .as_ref()
                                .and_then(|map| map.get(&provider_id).cloned().flatten());

                            let mut sorted_limits: Vec<UsageLimit> = report_opt
                                .as_ref()
                                .map(|r| r.limits.clone())
                                .unwrap_or_default();

                            sorted_limits.sort_by(|a, b| {
                                let a_rem = a
                                    .amount
                                    .as_ref()
                                    .and_then(|amt| amt.used_percent)
                                    .map_or(100.0, |p| 100.0 - p);
                                let b_rem = b
                                    .amount
                                    .as_ref()
                                    .and_then(|amt| amt.used_percent)
                                    .map_or(100.0, |p| 100.0 - p);
                                a_rem
                                    .partial_cmp(&b_rem)
                                    .unwrap_or(std::cmp::Ordering::Equal)
                            });

                            let title = match user_email {
                                Some(email) if is_logged_in && !uses_api_key => {
                                    format!("{} · {email}", provider.display_name)
                                }
                                _ => provider.display_name.clone(),
                            };

                            let body = if !is_logged_in {
                                let login = (!uses_api_key).then(|| {
                                    let on_login = on_login.clone();
                                    let id = provider_id.clone();
                                    button(
                                        &theme,
                                        ElementId::from(format!("btn-usage-login-{id}")),
                                        "Login",
                                        false,
                                        move |window, cx| (on_login)(id.clone(), window, cx),
                                    )
                                });
                                card(&theme).child(
                                    row(&theme, 0)
                                        .child(led(theme.text_ghost))
                                        .child(row_text(
                                            &theme,
                                            if uses_api_key {
                                                "No API key set"
                                            } else {
                                                "Not connected"
                                            },
                                            if uses_api_key {
                                                "Add an API key under Providers to see quota."
                                            } else {
                                                "Sign in to see quota."
                                            },
                                            theme.text_secondary,
                                        ))
                                        .children(login),
                                )
                            } else if sorted_limits.is_empty() {
                                card(&theme).child(row(&theme, 0).child(note(
                                    &theme,
                                    if is_loading || reports_map.is_none() {
                                        "Fetching quota details…"
                                    } else {
                                        "No quota limits reported for this account."
                                    },
                                )))
                            } else {
                                card(&theme).children(sorted_limits.into_iter().enumerate().map(
                                    |(index, limit)| {
                                        let used_percent = limit
                                            .amount
                                            .as_ref()
                                            .and_then(|amt| amt.used_percent)
                                            .unwrap_or(0.0);
                                        let status_color = match limit.status.as_deref() {
                                            Some("exhausted") => theme.danger,
                                            Some("warning") => theme.warning,
                                            _ => theme.success,
                                        };
                                        let reset = limit.window.as_ref().and_then(|w| {
                                            w.reset_label.clone().or_else(|| {
                                                (!w.label.is_empty()).then(|| w.label.clone())
                                            })
                                        });
                                        let detail = match reset {
                                            Some(reset) => {
                                                format!("{used_percent:.1}% used · {reset}")
                                            }
                                            None => format!("{used_percent:.1}% used"),
                                        };
                                        let tier = limit
                                            .scope
                                            .as_ref()
                                            .and_then(|scope| scope.tier.clone());

                                        row(&theme, index)
                                            .flex_col()
                                            .items_stretch()
                                            .justify_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(px(12.0))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(6.0))
                                                            .child(
                                                                div()
                                                                    .text_size(px(13.5))
                                                                    .font_weight(
                                                                        gpui::FontWeight::MEDIUM,
                                                                    )
                                                                    .text_color(theme.text)
                                                                    .child(limit.label),
                                                            )
                                                            .when_some(tier, |el, tier| {
                                                                el.child(tag(
                                                                    &theme,
                                                                    tier,
                                                                    theme.text_secondary,
                                                                ))
                                                            }),
                                                    )
                                                    .child(note(&theme, detail)),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .h(px(6.0))
                                                    .rounded_full()
                                                    .bg(theme.overlay_strong)
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .h_full()
                                                            .w(gpui::relative(
                                                                (used_percent / 100.0)
                                                                    .clamp(0.0, 1.0)
                                                                    as f32,
                                                            ))
                                                            .rounded_full()
                                                            .bg(status_color),
                                                    ),
                                            )
                                    },
                                ))
                            };

                            section(&theme, title, None::<gpui::Div>, body)
                        }),
                ),
            )
        })
        .children(stats_view)
    }
}
