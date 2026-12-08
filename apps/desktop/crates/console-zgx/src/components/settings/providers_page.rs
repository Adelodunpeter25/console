//! The providers page, as GPUI `providers_page.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/providers_page.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use console_core::{AuthStatusResponse, ProviderAccount, ProviderCatalogEntry, auth_status_for};
use std::rc::Rc;
use zgx::{compose::View, reactive::Signal, scene::Color, theme::Themed};

pub struct ProvidersPage {
    pub providers: Rc<[ProviderCatalogEntry]>,
    pub auth_status: Option<AuthStatusResponse>,
    pub logging_in: Rc<std::collections::HashSet<String>>,
    pub on_login: Rc<dyn Fn(String)>,
    /// (provider, account id) a Use or Remove click is mutating right now, so
    /// that row's buttons read in-flight instead of firing duplicates.
    pub account_busy: Option<(String, String)>,
    /// The account the most recent OAuth callback landed in, as
    /// (provider, id). Highlighted so a re-login that lands in a NEW account
    /// is visible immediately. Cleared when the next login starts.
    pub recent_login_account: Option<(String, String)>,
    pub on_account_use: Rc<dyn Fn(String, String)>,
    pub on_account_remove: Rc<dyn Fn(String, String)>,
    /// (provider, account id, current display name): opens the rename
    /// dialog. The dialog itself renders above the whole window (built by
    /// the settings window), like the server modals.
    pub on_account_rename: Rc<dyn Fn(String, String, String)>,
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
    pub on_copy_login_url: Rc<dyn Fn(String)>,
    /// GitHub git-credential state. Rendered below the LLM providers as a
    /// sibling section — GitHub is not a chat provider and authenticates by
    /// token, not OAuth.
    pub github: Option<GitHubSection>,
    /// Speech-to-text credential state. Rendered below GitHub as a sibling
    /// section — it is a server-side Whisper credential, not a chat provider.
    pub stt: Option<SttSection>,
    /// Providers that authenticate by a pasted API key, in catalog order.
    /// Each carries its own form state and callbacks, keyed by provider id.
    pub api_keys: Vec<ApiKeyProviderSection>,
}

/// What an account row shows instead of the raw email: its label when the
/// user named it, else the local part of the email — readable, and the full
/// address never renders unless the user typed it as a name themselves.
fn account_display(account: &ProviderAccount) -> String {
    if let Some(label) = account.label.clone().filter(|l| !l.is_empty()) {
        return label;
    }
    if let Some(local) = account
        .email
        .clone()
        .filter(|e| !e.is_empty())
        .and_then(|email| email.split('@').next().map(str::to_string))
        .filter(|local| !local.is_empty())
    {
        return local;
    }
    account.id.clone()
}

#[allow(clippy::too_many_arguments)]
fn account_row(
    provider: &str,
    account: &ProviderAccount,
    is_active: bool,
    highlighted: bool,
    busy: bool,
    on_use: &Rc<dyn Fn(String, String)>,
    on_remove: &Rc<dyn Fn(String, String)>,
    on_rename: &Rc<dyn Fn(String, String, String)>,
) -> View {
    let account_id = account.id.clone();
    let display = account_display(account);
    let is_env = account.env.unwrap_or(false);

    let mut entry = row()
        .items_center()
        .justify_between()
        .px(8.)
        .py(5.)
        .rounded(6.)
        .bg(if highlighted {
            t("console.overlay_strong")
        } else {
            inset()
        })
        .gap(8.)
        .child(
            row()
                .gap(8.)
                .items_center()
                .child(
                    text(display.clone())
                        .text_size(12.)
                        .text_color(t("console.text")),
                )
                // The synthetic stand-in for an environment-token login (plan
                // §4.4): it always owns the provider while present, so a Use
                // button would lie.
                .children(is_env.then(|| {
                    text("Environment token")
                        .text_size(10.)
                        .text_color(t("console.text_tertiary"))
                }))
                .children(is_active.then(|| {
                    text("ACTIVE")
                        .text_size(10.)
                        .font_weight(600)
                        .px(6.)
                        .py(1.)
                        .rounded(4.)
                        .bg(t("console.overlay_strong"))
                        .text_color(t("console.accent"))
                })),
        );

    if !is_env {
        let provider = provider.to_string();
        entry = entry.child(
            row()
                .gap(10.)
                .items_center()
                .children((!is_active).then(|| {
                    text_action(
                        if busy { "Using..." } else { "Use" },
                        if busy {
                            t("console.text_ghost")
                        } else {
                            t("console.text_secondary")
                        },
                        {
                            let on_use = on_use.clone();
                            let provider = provider.clone();
                            let account_id = account_id.clone();
                            move || on_use(provider.clone(), account_id.clone())
                        },
                    )
                }))
                // Rename works on the active account too: labels are
                // display-only, so they never interfere with pinning.
                .child(text_action("Rename", t("console.text_secondary"), {
                    let on_rename = on_rename.clone();
                    let provider = provider.clone();
                    let account_id = account_id.clone();
                    let display = display.clone();
                    move || on_rename(provider.clone(), account_id.clone(), display.clone())
                }))
                .child(text_action(
                    if busy { "Removing..." } else { "Remove" },
                    t("console.text_secondary"),
                    {
                        let on_remove = on_remove.clone();
                        let provider = provider.clone();
                        let account_id = account_id.clone();
                        move || on_remove(provider.clone(), account_id.clone())
                    },
                )),
        );
    }
    entry
}

impl ProvidersPage {
    pub fn view(&self) -> View {
        let on_login = self.on_login.clone();
        let on_copy_login_url = self.on_copy_login_url.clone();

        column()
            .gap(16.)
            .child(page_header(
                "AI Providers",
                "Manage provider credentials and authentication for LLM agents.",
            ))
            .child(
                column().gap(10.).children(
                    self.providers
                        .iter()
                        .filter(|p| p.auth_method != "none" && p.auth_method != "api-key")
                        .map(|provider| {
                            let provider_id = provider.name.clone();
                            let is_logging_in = self.logging_in.contains(&provider_id);
                            let prov_status = self
                                .auth_status
                                .as_ref()
                                .and_then(|st| auth_status_for(st, &provider_id));

                            let is_logged_in = prov_status.is_some_and(|s| s.logged_in);
                            // "Connected as …" shows the account's display
                            // name (label or email local part), never the raw
                            // email.
                            let active_name = prov_status
                                .and_then(|s| s.accounts.iter().find(|a| a.active.unwrap_or(false)))
                                .map(account_display);
                            let accounts =
                                prov_status.map(|s| s.accounts.clone()).unwrap_or_default();
                            let any_active = accounts.iter().any(|a| a.active.unwrap_or(false));
                            // Switched-provider id matching: the catalog may
                            // say "openai"/"anthropic" for codex/claude while
                            // status and callbacks use the canonical ids, but
                            // both pages key on the same strings the server
                            // sends, so plain equality is right here.
                            let recent = self
                                .recent_login_account
                                .as_ref()
                                .filter(|(p, _)| p == &provider_id)
                                .map(|(_, id)| id.clone());
                            let row_busy = self
                                .account_busy
                                .as_ref()
                                .filter(|(p, _)| p == &provider_id)
                                .map(|(_, id)| id.clone());
                            let account_error = self
                                .account_error
                                .as_ref()
                                .filter(|(p, _)| p == &provider_id)
                                .map(|(_, text)| text.clone());
                            let login_error = self
                                .login_error
                                .as_ref()
                                .filter(|(p, _)| p == &provider_id)
                                .map(|(_, text)| text.clone());
                            // While a sign-in is in flight (or just failed) the
                            // authorize URL is still valid, so the row keeps a
                            // manual copy as a fallback for the system opener.
                            let copy_link = if is_logging_in || login_error.is_some() {
                                self.login_url
                                    .as_ref()
                                    .filter(|(p, _)| p == &provider_id)
                                    .map(|(_, url)| url.clone())
                            } else {
                                None
                            };

                            let status_text = if is_logging_in {
                                "Authenticating...".to_string()
                            } else if is_logged_in {
                                if let Some(name) = active_name {
                                    format!("Connected as {name}")
                                } else {
                                    "Connected".to_string()
                                }
                            } else {
                                "Not connected".to_string()
                            };

                            let status_color = if is_logging_in || is_logged_in {
                                t("console.accent")
                            } else {
                                t("console.text_ghost")
                            };

                            let mut card = column()
                                .p(12.)
                                .rounded(8.)
                                .border(1.)
                                .border_color(t("console.border"))
                                .bg(t("console.surface"))
                                .gap(10.);
                            if let Some(error) = &account_error {
                                card = card.child(
                                    text(error.clone())
                                        .text_size(11.5)
                                        .text_wrap(true)
                                        .text_color(danger()),
                                );
                            }
                            if let Some(error) = &login_error {
                                card = card.child(
                                    text(error.clone())
                                        .text_size(11.5)
                                        .text_wrap(true)
                                        .text_color(danger()),
                                );
                            }
                            card = card.child(
                                row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        row()
                                            .gap(10.)
                                            .items_center()
                                            .child(status_dot(status_color))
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
                                                        text(status_text)
                                                            .text_size(11.5)
                                                            .text_color(t("console.text_tertiary")),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        row()
                                            .gap(10.)
                                            .items_center()
                                            // "+ Add account" uses the same
                                            // login flow: the callback
                                            // registers under the
                                            // provider's identity and
                                            // never steals active (§0).
                                            .child(text_action(
                                                if is_logging_in {
                                                    "Authenticating..."
                                                } else {
                                                    "+ Add account"
                                                },
                                                t("console.text_ghost"),
                                                {
                                                    let on_add_click = on_login.clone();
                                                    let add_pid = provider_id.clone();
                                                    move || on_add_click(add_pid.clone())
                                                },
                                            ))
                                            .child(ghost_button(
                                                if is_logging_in {
                                                    "Authenticating..."
                                                } else if is_logged_in {
                                                    "Re-login"
                                                } else {
                                                    "Login"
                                                },
                                                {
                                                    let on_login_click = on_login.clone();
                                                    let pid = provider_id.clone();
                                                    move || on_login_click(pid.clone())
                                                },
                                            )),
                                    ),
                            );
                            if let Some(url) = copy_link {
                                card = card.child(
                                    row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(6.)
                                        .child(
                                            text("Browser didn't open the full link?")
                                                .text_size(11.)
                                                .text_color(t("console.text_tertiary")),
                                        )
                                        .child(text_action(
                                            "Copy sign-in link",
                                            t("console.accent"),
                                            {
                                                let on_copy_url = on_copy_login_url.clone();
                                                let url = url.clone();
                                                move || on_copy_url(url.clone())
                                            },
                                        )),
                                );
                            }
                            // Account list: every stored login for this
                            // provider, oldest first. A provider with
                            // rows but no ACTIVE account is disabled
                            // (zero-active rule, plan §0): no credential
                            // file, no fallback — so the card says so
                            // instead of pretending an old login works.
                            if !accounts.is_empty() {
                                let mut list = column().gap(4.);
                                if !any_active {
                                    list = list.child(
                                        text("No account selected — choose one.")
                                            .text_size(11.5)
                                            .text_color(t("console.text_secondary")),
                                    );
                                }
                                list = list.children(accounts.iter().map(|account| {
                                    let is_active = account.active.unwrap_or(false);
                                    let busy = row_busy
                                        .as_ref()
                                        .map(|id| id == &account.id)
                                        .unwrap_or(false);
                                    let highlighted = recent
                                        .as_ref()
                                        .map(|id| id == &account.id)
                                        .unwrap_or(false);
                                    account_row(
                                        &provider_id,
                                        account,
                                        is_active,
                                        highlighted,
                                        busy,
                                        &self.on_account_use,
                                        &self.on_account_remove,
                                        &self.on_account_rename,
                                    )
                                }));
                                card = card.child(list);
                            }
                            card
                        }),
                ),
            )
            // Pasted-key providers render as their own rows below the OAuth
            // ones. They are filtered out of the list above so they do not get
            // a Login button they cannot use.
            .child(
                column()
                    .gap(10.)
                    .children(self.api_keys.iter().map(|section| section.view())),
            )
            // GitHub sits below the LLM providers as a sibling section, not
            // inside the provider list: it is a git credential, not a chat
            // provider, and its auth method (pasted token) has no equivalent
            // among the catalog entries above.
            .children(
                self.github
                    .as_ref()
                    .map(|github| div().mt(8.).child(github.view())),
            )
            // Speech-to-text sits below GitHub as a sibling section for the
            // same reason.
            .children(self.stt.as_ref().map(|stt| div().mt(8.).child(stt.view())))
    }
}

/// The rename-account dialog, rendered in the shared settings modal shell.
/// The input arrives pre-seeded with the account's display name; Save hands
/// it to the caller (which issues the PATCH). A failed PATCH keeps the
/// dialog open with the server's error text visible, so the name the user
/// typed is still there to fix and resubmit.
pub struct RenameAccountModal {
    /// The account name being edited.
    pub input: Signal<String>,
    /// True while the rename PATCH is in flight: Save reads "Renaming...".
    pub busy: bool,
    /// Server-authored failure text for the last rename attempt, verbatim.
    pub error: Option<String>,
    pub on_close: Rc<dyn Fn()>,
    pub on_save: Rc<dyn Fn()>,
}

impl RenameAccountModal {
    pub fn modal(&self) -> Modal {
        let mut content = column()
            .gap(4.)
            .child(
                text("Account name")
                    .text_size(11.5)
                    .font_weight(500)
                    .text_color(t("console.text_secondary")),
            )
            .child(
                text_input("Account name", self.input.clone())
                    .w_full()
                    .p(6.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.canvas"))
                    .text_size(12.)
                    .text_color(t("console.text")),
            );
        if let Some(error) = &self.error {
            content = content.child(
                text(error.clone())
                    .text_size(11.5)
                    .text_wrap(true)
                    .text_color(danger()),
            );
        }

        let footer = row()
            .items_center()
            .justify_end()
            .gap(8.)
            .child(
                button()
                    .px(10.)
                    .py(4.)
                    .rounded(5.)
                    .border(1.)
                    .border_color(border_strong())
                    .bg(t("console.raised"))
                    .cursor(Cursor::Pointer)
                    .hover(|s| s.bg(t("console.overlay")))
                    .on_click({
                        let f = self.on_close.clone();
                        move || f()
                    })
                    .child(
                        text("Cancel")
                            .text_size(11.5)
                            .text_color(t("console.text_secondary")),
                    ),
            )
            .child(
                button()
                    .px(10.)
                    .py(4.)
                    .rounded(5.)
                    .cursor(Cursor::Pointer)
                    .bg(if self.busy {
                        Themed::Value(Color(0, 0, 0, 0))
                    } else {
                        t("console.accent")
                    })
                    .hover(|s| if self.busy { s } else { s.opacity(0.9) })
                    .on_click({
                        let busy = self.busy;
                        let on_save = self.on_save.clone();
                        move || {
                            if !busy {
                                on_save();
                            }
                        }
                    })
                    .child(
                        text(if self.busy { "Renaming..." } else { "Save" })
                            .text_size(11.5)
                            .font_weight(500)
                            .text_color(on_inverse()),
                    ),
            );

        Modal {
            title: "Rename Account".to_string(),
            width: 360.0,
            content,
            footer,
            on_close: self.on_close.clone(),
        }
    }
}
