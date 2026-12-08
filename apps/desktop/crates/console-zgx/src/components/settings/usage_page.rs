//! The AI quota/usage page, as GPUI `usage_page.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/usage_page.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use crate::icons::{IconName, app_icon};
use console_core::{
    AuthStatusResponse, ProviderCatalogEntry, ProviderCredentialStatus, UsageLimit, UsageReport,
    auth_status_for,
};
use std::collections::HashMap;
use std::rc::Rc;
use zgx::compose::View;

pub struct UsagePage {
    pub reports: Option<Rc<HashMap<String, Option<UsageReport>>>>,
    pub providers: Rc<[ProviderCatalogEntry]>,
    pub auth_status: Option<AuthStatusResponse>,
    /// Pasted provider API keys, keyed by provider id. Only "is there a key"
    /// is read here — the key itself never reaches a client.
    pub credentials: Rc<HashMap<String, ProviderCredentialStatus>>,
    pub loading: bool,
    pub on_refresh: Rc<dyn Fn()>,
    pub on_login: Rc<dyn Fn(String)>,
}

impl UsagePage {
    pub fn view(&self) -> View {
        let is_loading = self.loading;

        column()
            .gap(16.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(page_header(
                        "AI Quota & Usage",
                        "Live quota tracking and rate limits across AI providers.",
                    ))
                    .child(
                        button()
                            .px(10.)
                            .py(5.)
                            .rounded(6.)
                            .border(1.)
                            .border_color(border_strong())
                            .bg(t("console.raised"))
                            .items_center()
                            .gap(6.)
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(t("console.overlay")))
                            .on_click({
                                let f = self.on_refresh.clone();
                                move || f()
                            })
                            .child(
                                row()
                                    .text_color(if is_loading {
                                        t("console.accent")
                                    } else {
                                        t("console.text_secondary")
                                    })
                                    .child(app_icon(IconName::Refresh, 13.)),
                            )
                            .child(
                                text(if is_loading {
                                    "Refreshing..."
                                } else {
                                    "Refresh"
                                })
                                .text_size(12.)
                                .font_weight(500)
                                .text_color(t("console.text")),
                            ),
                    ),
            )
            .child(
                column().gap(12.).children(
                    self.providers
                        .iter()
                        .filter(|p| {
                            matches!(
                                p.name.as_str(),
                                "antigravity" | "codex" | "claude" | "opencode"
                            )
                        })
                        .map(|provider| self.provider_card(provider, is_loading)),
                ),
            )
    }

    fn provider_card(&self, provider: &ProviderCatalogEntry, is_loading: bool) -> View {
        let on_login = self.on_login.clone();
        let provider_id = provider.name.clone();
        let prov_status = self
            .auth_status
            .as_ref()
            .and_then(|st| auth_status_for(st, &provider_id));

        // A provider whose credential is a pasted key has no
        // OAuth session, so "signed in" means "a key is
        // configured" — the only thing the server reports.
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

        let report_opt = self
            .reports
            .as_ref()
            .and_then(|map| map.get(&provider_id).cloned().flatten());

        let mut sorted_limits: Vec<UsageLimit> = report_opt
            .as_ref()
            .map(|r| r.limits.clone())
            .unwrap_or_default();

        // Sort most pressured first (lowest remaining fraction).
        // The server derives used_percent; remaining is its complement.
        sorted_limits.sort_by(|a, b| {
            let rem = |limit: &UsageLimit| {
                limit
                    .amount
                    .as_ref()
                    .and_then(|amt| amt.used_percent)
                    .map_or(100.0, |p| 100.0 - p)
            };
            rem(a)
                .partial_cmp(&rem(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let status_line = if uses_api_key {
            // A pasted key has no account behind it, so there is no
            // email to show.
            if is_logged_in {
                "Using your API key".to_string()
            } else {
                "No API key set".to_string()
            }
        } else if is_logged_in {
            if let Some(email) = user_email {
                format!("Connected as {email}")
            } else {
                "Connected".to_string()
            }
        } else {
            "Not connected".to_string()
        };

        let mut card = column()
            .p(14.)
            .rounded(8.)
            .border(1.)
            .border_color(t("console.border"))
            .bg(t("console.surface"))
            .gap(12.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .gap(10.)
                            .items_center()
                            .child(status_dot(if is_logged_in {
                                t("console.accent")
                            } else {
                                t("console.text_ghost")
                            }))
                            .child(
                                column()
                                    .gap(2.)
                                    .child(
                                        text(provider.display_name.clone())
                                            .text_size(13.5)
                                            .font_weight(500)
                                            .text_color(t("console.text")),
                                    )
                                    .child(
                                        text(status_line)
                                            .text_size(11.5)
                                            .text_color(t("console.text_tertiary")),
                                    ),
                            ),
                    )
                    // OAuth login only. A key provider is
                    // configured under Providers, and a
                    // "Login" button that silently does
                    // nothing would be worse than none.
                    .children((!is_logged_in && !uses_api_key).then(|| {
                        ghost_button("Login", {
                            let on_login = on_login.clone();
                            let pid = provider_id.clone();
                            move || on_login(pid.clone())
                        })
                    })),
            );

        if is_logged_in {
            if sorted_limits.is_empty() {
                card = card.child(
                    text(if is_loading || self.reports.is_none() {
                        "Fetching quota details..."
                    } else {
                        "No quota limits reported for this account."
                    })
                    .pt(6.)
                    .text_size(12.)
                    .text_color(t("console.text_tertiary")),
                );
            } else {
                card = card.child(
                    column()
                        .pt(8.)
                        .gap(10.)
                        .children(sorted_limits.into_iter().map(|limit| {
                            // The server derives both; render verbatim.
                            let used_percent = limit
                                .amount
                                .as_ref()
                                .and_then(|amt| amt.used_percent)
                                .unwrap_or(0.0);
                            let used_frac = used_percent / 100.0;
                            let remaining_percent = (100.0 - used_percent).clamp(0.0, 100.0);

                            let status_color = match limit.status.as_deref() {
                                Some("exhausted") => danger(),
                                Some("warning") => warning(),
                                _ => t("console.success"),
                            };

                            // Server-computed countdown ("resets in 3h 20m").
                            let reset_str = limit.window.as_ref().and_then(|w| {
                                w.reset_label
                                    .clone()
                                    .or_else(|| (!w.label.is_empty()).then(|| w.label.clone()))
                            });

                            let tier_label =
                                limit.scope.as_ref().and_then(|scope| scope.tier.clone());

                            column()
                                .gap(5.)
                                .child(
                                    row()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            row()
                                                .gap(6.)
                                                .items_center()
                                                .child(
                                                    text(limit.label.clone())
                                                        .text_size(12.5)
                                                        .font_weight(500)
                                                        .text_color(t("console.text")),
                                                )
                                                .children(tier_label.map(|tier| {
                                                    div()
                                                        .px(6.)
                                                        .py(2.)
                                                        .rounded(4.)
                                                        .bg(t("console.raised"))
                                                        .border(1.)
                                                        .border_color(t("console.border"))
                                                        .child(
                                                            text(tier)
                                                                .text_size(10.)
                                                                .font_weight(500)
                                                                .text_color(
                                                                    t("console.text_secondary"),
                                                                ),
                                                        )
                                                })),
                                        )
                                        .child(
                                            text(format!(
                                                "{used_percent:.1}% used ({remaining_percent:.1}% remaining)"
                                            ))
                                            .text_size(11.5)
                                            .text_color(t("console.text_secondary")),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(6.)
                                        .rounded(3.)
                                        .bg(t("console.raised"))
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w_percent(used_frac as f32)
                                                .rounded(3.)
                                                .bg(status_color),
                                        ),
                                )
                                .children(reset_str.map(|reset_text| {
                                    text(reset_text)
                                        .text_size(11.)
                                        .text_color(t("console.text_tertiary"))
                                }))
                        }))
                );
            }
        } else if uses_api_key {
            // A key provider with no key cannot report quota.
            // Say where to fix it instead of showing an empty
            // card.
            card = card.child(
                text("Add an API key under Providers to see quota.")
                    .pt(6.)
                    .text_size(12.)
                    .text_color(t("console.text_tertiary")),
            );
        }
        card
    }
}
