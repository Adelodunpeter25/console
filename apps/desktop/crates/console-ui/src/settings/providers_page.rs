use super::kit::{
    button, card, error_note, led, note, page, quiet_button, remove_button, row, row_text, section,
    tag,
};
use crate::input::ComposerInput;
use crate::settings::{GitHubSection, SttSection};
use crate::theme::Theme;
use console_core::types::{
    AuthStatusResponse, ProviderAccount, ProviderCatalogEntry, auth_status_for,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    RenderOnce, Styled, Window, div, px,
};
use std::collections::HashSet;
use std::rc::Rc;

#[derive(IntoElement)]
pub struct ProvidersPage {
    pub providers: Rc<[ProviderCatalogEntry]>,
    pub auth_status: Option<AuthStatusResponse>,
    pub logging_in: HashSet<String>,
    pub on_login: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    /// (provider, account id) a Use or Remove click is mutating right now, so
    /// that row's buttons read in-flight instead of firing duplicates.
    pub account_busy: Option<(String, String)>,
    /// The account the most recent OAuth callback landed in, as
    /// (provider, id). Highlighted so a re-login that lands in a NEW account
    /// is visible immediately. Cleared when the next login starts.
    pub recent_login_account: Option<(String, String)>,
    pub on_account_use: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    pub on_account_remove: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    /// (provider, account id, current display name): opens the rename
    /// dialog. The dialog itself renders above the whole window (built by
    /// the settings window), like the server modals.
    pub on_account_rename: Rc<dyn Fn(String, String, String, &mut Window, &mut App) + 'static>,
    /// (provider, server-authored failure text) for the last account
    /// mutation failure, shown verbatim on that provider's card.
    pub account_error: Option<(String, String)>,
    /// (provider, text) for the last OAuth sign-in failure, shown verbatim on
    /// that provider's card.
    pub login_error: Option<(String, String)>,
    /// (provider, authorize URL) for the in-flight sign-in. Rendered as a
    /// "Copy sign-in link" action so a misbehaving system browser opener can
    /// be worked around by pasting the link manually.
    pub login_url: Option<(String, String)>,
    pub on_copy_login_url: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    /// GitHub git-credential state. Rendered below the LLM providers as a
    /// sibling section — GitHub is not a chat provider and authenticates by
    /// token, not OAuth.
    pub github: Option<GitHubSection>,
    /// Speech-to-text credential state. Rendered below GitHub as a sibling
    /// section — it is a server-side Whisper credential, not a chat provider.
    pub stt: Option<SttSection>,
    /// Providers that authenticate by a pasted API key, in catalog order.
    /// Each carries its own form state and callbacks, keyed by provider id.
    pub api_keys: Vec<crate::settings::ApiKeyProviderSection>,
}

/// What an account row shows instead of the raw email: its label when the
/// user named it, else the local part of the email — readable, and the full
/// address never renders unless the user typed it as a name themselves.
fn account_display(account: &ProviderAccount) -> String {
    let label = account.label.clone().filter(|l| !l.is_empty());
    if let Some(label) = label {
        return label;
    }
    if let Some(email) = account.email.clone().filter(|e| !e.is_empty())
        && let Some(local) = email.split('@').next()
        && !local.is_empty()
    {
        return local.to_string();
    }
    account.id.clone()
}

#[allow(clippy::too_many_arguments)]
fn account_row(
    theme: &Theme,
    provider: &str,
    account: &ProviderAccount,
    is_active: bool,
    highlighted: bool,
    busy: bool,
    on_use: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    on_remove: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    on_rename: Rc<dyn Fn(String, String, String, &mut Window, &mut App) + 'static>,
) -> gpui::AnyElement {
    let account_id = account.id.clone();
    let display = account_display(account);
    // An environment-token login always owns its provider while present, so
    // it offers no actions.
    let is_env = account.env.unwrap_or(false);

    let row = row(theme, 1)
        .min_h(px(46.0))
        .pl(px(38.0))
        .when(highlighted, |el| el.bg(theme.overlay_strong))
        .child(row_text(theme, display.clone(), "", theme.text_secondary))
        .when(is_env, |el| {
            el.child(tag(theme, "Environment token", theme.text_secondary))
        })
        .when(is_active, |el| {
            el.child(tag(theme, "Active", theme.success))
        });

    if is_env {
        return row.into_any_element();
    }

    let use_button = (!is_active).then(|| {
        let id = account_id.clone();
        let provider = provider.to_string();
        quiet_button(
            theme,
            ElementId::from(format!("use-{provider}-{id}")),
            if busy { "Using…" } else { "Use" },
            move |window, cx| (on_use)(provider.clone(), id.clone(), window, cx),
        )
    });
    let rename = {
        let id = account_id.clone();
        let provider = provider.to_string();
        quiet_button(
            theme,
            ElementId::from(format!("rename-{provider}-{id}")),
            "Rename",
            move |window, cx| {
                (on_rename)(provider.clone(), id.clone(), display.clone(), window, cx)
            },
        )
    };
    let remove = {
        let id = account_id;
        let provider = provider.to_string();
        remove_button(
            theme,
            ElementId::from(format!("remove-{provider}-{id}")),
            if busy { "Removing…" } else { "Remove" },
            move |window, cx| (on_remove)(provider.clone(), id.clone(), window, cx),
        )
    };

    row.children(use_button)
        .child(rename)
        .child(remove)
        .into_any_element()
}

impl RenderOnce for ProvidersPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);

        let subscriptions = self
            .providers
            .iter()
            .filter(|p| p.auth_method != "none" && p.auth_method != "api-key")
            .enumerate()
            .map(|(index, provider)| {
                let provider_id = provider.name.clone();
                let is_logging_in = self.logging_in.contains(&provider_id);
                let prov_status = self
                    .auth_status
                    .as_ref()
                    .and_then(|st| auth_status_for(st, &provider_id))
                    .cloned();

                let is_logged_in = prov_status.as_ref().is_some_and(|s| s.logged_in);
                // The display name (label or email local part), never the raw email.
                let active_name = prov_status
                    .as_ref()
                    .and_then(|s| s.accounts.iter().find(|a| a.active.unwrap_or(false)))
                    .map(account_display);
                let accounts = prov_status
                    .as_ref()
                    .map(|s| s.accounts.clone())
                    .unwrap_or_default();
                let any_active = accounts.iter().any(|a| a.active.unwrap_or(false));
                let mine = |pair: &Option<(String, String)>| {
                    pair.as_ref()
                        .filter(|(p, _)| p == &provider_id)
                        .map(|(_, value)| value.clone())
                };
                let recent = mine(&self.recent_login_account);
                let row_busy = mine(&self.account_busy);
                let account_error = mine(&self.account_error);
                let login_error = mine(&self.login_error);
                // While a sign-in is in flight (or just failed) the authorize
                // URL is still valid, so it can be copied if the browser
                // never opened it.
                let copy_link = if is_logging_in || login_error.is_some() {
                    mine(&self.login_url)
                } else {
                    None
                };

                let status_text = if is_logging_in {
                    "Authenticating…".to_string()
                } else if is_logged_in {
                    match active_name {
                        Some(name) => format!("Connected as {name}"),
                        None => "Connected".to_string(),
                    }
                } else {
                    "Not connected".to_string()
                };
                let status_color = if is_logging_in {
                    theme.warning
                } else if is_logged_in {
                    theme.success
                } else {
                    theme.text_ghost
                };

                let add_account = is_logged_in.then(|| {
                    let on_login = self.on_login.clone();
                    let id = provider_id.clone();
                    quiet_button(
                        &theme,
                        ElementId::from(format!("btn-add-{id}")),
                        "+ Add account",
                        move |window, cx| (on_login)(id.clone(), window, cx),
                    )
                });
                let login = {
                    let on_login = self.on_login.clone();
                    let id = provider_id.clone();
                    button(
                        &theme,
                        ElementId::from(format!("btn-login-{id}")),
                        if is_logging_in {
                            "Authenticating…"
                        } else if is_logged_in {
                            "Re-login"
                        } else {
                            "Login"
                        },
                        false,
                        move |window, cx| (on_login)(id.clone(), window, cx),
                    )
                };

                div()
                    .flex()
                    .flex_col()
                    .when(index > 0, |el| el.border_t_1().border_color(theme.border))
                    .child(
                        row(&theme, 0)
                            .child(led(status_color))
                            .child(row_text(
                                &theme,
                                provider.display_name.clone(),
                                status_text,
                                theme.text_secondary,
                            ))
                            .children(add_account)
                            .child(login),
                    )
                    .when_some(account_error, |el, error| {
                        el.child(error_note(&theme, error).px(px(16.0)).pb(px(10.0)))
                    })
                    .when_some(login_error, |el, error| {
                        el.child(error_note(&theme, error).px(px(16.0)).pb(px(10.0)))
                    })
                    .when_some(copy_link, |el, url| {
                        let on_copy = self.on_copy_login_url.clone();
                        el.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .px(px(16.0))
                                .pb(px(10.0))
                                .child(note(&theme, "Browser didn't open the full link?"))
                                .child(quiet_button(
                                    &theme,
                                    ElementId::from(format!("btn-copy-login-{provider_id}")),
                                    "Copy sign-in link",
                                    move |window, cx| (on_copy)(url.clone(), window, cx),
                                )),
                        )
                    })
                    // Accounts but no active one means the provider is
                    // disabled, so the card says so.
                    .when(!accounts.is_empty() && !any_active, |el| {
                        el.child(
                            note(&theme, "No account selected — choose one.")
                                .px(px(16.0))
                                .pb(px(10.0)),
                        )
                    })
                    .children(accounts.iter().map(|account| {
                        account_row(
                            &theme,
                            &provider_id,
                            account,
                            account.active.unwrap_or(false),
                            recent.as_ref() == Some(&account.id),
                            row_busy.as_ref() == Some(&account.id),
                            self.on_account_use.clone(),
                            self.on_account_remove.clone(),
                            self.on_account_rename.clone(),
                        )
                    }))
            })
            .collect::<Vec<_>>();

        let group =
            |title: &'static str, body: gpui::Div| section(&theme, title, None::<gpui::Div>, body);
        let ruled = |index: usize, child: gpui::AnyElement| {
            div()
                .flex()
                .flex_col()
                .when(index > 0, |el| el.border_t_1().border_color(theme.border))
                .child(child)
        };
        let has_keys = !self.api_keys.is_empty();
        let api_keys = self
            .api_keys
            .into_iter()
            .enumerate()
            .map(|(i, key)| ruled(i, key.into_any_element()));

        page(
            &theme,
            "Providers",
            "Sign in to the models and services your agents use.",
            None,
        )
        .child(group("Subscriptions", card(&theme).children(subscriptions)))
        .when(has_keys, |el| {
            el.child(group("API keys", card(&theme).children(api_keys)))
        })
        .when_some(self.github, |el, github| {
            el.child(group("Code access", card(&theme).child(github)))
        })
        .when_some(self.stt, |el, stt| {
            el.child(group("Dictation", card(&theme).child(stt)))
        })
        .into_any_element()
    }
}

/// The rename-account dialog, rendered in the shared settings modal shell.
/// The input arrives pre-seeded with the account's display name; Save hands
/// it to the caller (which issues the PATCH). A failed PATCH keeps the
/// dialog open with the server's error text visible, so the name the user
/// typed is still there to fix and resubmit.
#[derive(IntoElement)]
pub struct RenameAccountModal {
    pub input: Option<Entity<ComposerInput>>,
    /// True while the rename PATCH is in flight: Save reads "Renaming...".
    pub busy: bool,
    /// Server-authored failure text for the last rename attempt, verbatim.
    pub error: Option<String>,
    pub on_close: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_save: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

impl RenderOnce for RenameAccountModal {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let on_close = self.on_close.clone();
        let busy = self.busy;

        let content = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(theme.text_secondary)
                    .child("Account name"),
            )
            .when_some(self.input.clone(), |el, input| {
                el.child(
                    div()
                        .p(px(6.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.canvas)
                        .child(input),
                )
            })
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme.danger)
                        .child(error),
                )
            });

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                div()
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(theme.border_strong)
                    .bg(theme.raised)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.overlay))
                    .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                        cx.stop_propagation();
                        (on_close)(window, cx);
                    })
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.text_secondary)
                            .child("Cancel"),
                    ),
            )
            .child({
                let on_save = self.on_save.clone();
                div()
                    .id("btn-rename-save")
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .when(!busy, |el| {
                        el.bg(theme.accent)
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.9))
                    })
                    .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                        if busy {
                            return;
                        }
                        cx.stop_propagation();
                        (on_save)(window, cx);
                    })
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme.on_inverse)
                            .child(if busy { "Renaming..." } else { "Save" }),
                    )
            });

        super::Modal {
            title: "Rename Account".to_string(),
            width: 360.0,
            content: content.into_any_element(),
            footer: footer.into_any_element(),
            on_close: self.on_close.clone(),
        }
    }
}
