//! The Console account page: who is signed in, machines waiting for approval,
//! the servers on the account with a live online check, and one-time codes for
//! adding a server by hand.

use crate::primitives::icons::{IconName, app_icon};
use crate::theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    RenderOnce, Styled, Window, div, px,
};
use std::rc::Rc;

/// Live answer from a direct check of one server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ServerLive {
    /// Being checked.
    #[default]
    Checking,
    Online,
    Offline,
}

#[derive(Clone, Debug)]
pub struct AccountServerRow {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub live: ServerLive,
    /// Shown under an offline server, e.g. "Last seen 2h ago".
    pub last_seen: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PendingRow {
    pub id: String,
    pub machine_name: String,
    pub detail: String,
    pub check_code: String,
}

#[derive(Clone, Debug)]
pub struct DeviceRow {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub current: bool,
}

#[derive(Clone, Debug)]
pub struct CodeCard {
    pub code: String,
    pub expires: String,
}

#[derive(IntoElement)]
pub struct AccountPage {
    pub name: String,
    pub email: String,
    pub pending: Vec<PendingRow>,
    pub servers: Vec<AccountServerRow>,
    pub devices: Vec<DeviceRow>,
    pub loading: bool,
    pub error: Option<String>,
    pub code: Option<CodeCard>,
    pub on_refresh: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_resolve: Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static>,
    pub on_remove: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    pub on_create_code: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_revoke_device: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    pub on_revoke_others: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_sign_out: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

fn section(theme: &Theme, title: &'static str, body: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_secondary)
                .child(title.to_uppercase()),
        )
        .child(body)
}

fn card(theme: &Theme) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(10.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
}

/// A real button: raised surface and a border, so it reads as one on a card.
fn button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: &'static str,
    primary: bool,
    danger: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (bg, fg, border) = if primary {
        (theme.accent, theme.on_inverse, theme.accent)
    } else if danger {
        (theme.raised, theme.danger, theme.border_strong)
    } else {
        (theme.raised, theme.text, theme.border_strong)
    };
    let hover = theme.overlay;
    div()
        .id(id)
        .px(px(12.0))
        .py(px(6.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .cursor_pointer()
        .when(primary, |el| el.hover(|s| s.opacity(0.9)))
        .when(!primary, |el| el.hover(move |s| s.bg(hover)))
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .child(label),
        )
}

fn pill(theme: &Theme, live: ServerLive) -> impl IntoElement {
    let (text, color) = match live {
        ServerLive::Online => ("Online", theme.success),
        ServerLive::Offline => ("Offline", theme.text_secondary),
        ServerLive::Checking => ("Checking", theme.text_ghost),
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(10.0))
        .py(px(3.0))
        .rounded_full()
        .border_1()
        .border_color(color.opacity(0.3))
        .bg(color.opacity(0.14))
        .child(div().size(px(6.0)).rounded_full().bg(color))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(text),
        )
}

impl RenderOnce for AccountPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);

        let profile = card(&theme).child(
            div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .p(px(16.0))
                .child(
                    div()
                        .size(px(36.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(theme.raised)
                        .child(app_icon(IconName::User, 17.0, theme.text_secondary)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(14.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text)
                                .child(self.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(theme.text_secondary)
                                .child(self.email.clone()),
                        ),
                ),
        );

        let on_resolve = self.on_resolve.clone();
        let pending = (!self.pending.is_empty()).then(|| {
            let rows = self.pending.iter().enumerate().map(|(i, p)| {
                let approve = on_resolve.clone();
                let decline = on_resolve.clone();
                let approve_id = p.id.clone();
                let decline_id = p.id.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(16.0))
                    .when(i > 0, |el| el.border_t_1().border_color(theme.border))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child(p.machine_name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(theme.text_secondary)
                            .child(p.detail.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(theme.text_tertiary)
                                    .child("Check code"),
                            )
                            .child(
                                div()
                                    .text_size(px(18.0))
                                    .font_weight(FontWeight::BOLD)
                                    .font_family("monospace")
                                    .text_color(theme.text)
                                    .child(p.check_code.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.text_tertiary)
                            .child("Approve only if this matches the code on the machine."),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(button(
                                &theme,
                                ElementId::from(format!("approve-{}", p.id)),
                                "Approve",
                                true,
                                false,
                                move |w, cx| approve(approve_id.clone(), true, w, cx),
                            ))
                            .child(button(
                                &theme,
                                ElementId::from(format!("decline-{}", p.id)),
                                "Decline",
                                false,
                                false,
                                move |w, cx| decline(decline_id.clone(), false, w, cx),
                            )),
                    )
            });
            section(&theme, "Waiting for approval", card(&theme).children(rows))
        });

        let on_remove = self.on_remove.clone();
        let server_rows: Vec<gpui::AnyElement> = if self.servers.is_empty() {
            vec![
                div()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text)
                            .child(if self.loading {
                                "Loading…"
                            } else {
                                "No servers yet"
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.text_tertiary)
                            .child(
                                "Create a code below, then run console login --code on the machine.",
                            ),
                    )
                    .into_any_element(),
            ]
        } else {
            self.servers
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let remove = on_remove.clone();
                    let remove_id = s.id.clone();
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .p(px(16.0))
                        .when(i > 0, |el| el.border_t_1().border_color(theme.border))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(14.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text)
                                                .child(s.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(theme.text_secondary)
                                                .child(s.detail.clone()),
                                        ),
                                )
                                .child(pill(&theme, s.live)),
                        )
                        .when_some(
                            s.last_seen
                                .clone()
                                .filter(|_| s.live == ServerLive::Offline),
                            |el, seen| {
                                el.child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(theme.text_tertiary)
                                        .child(seen),
                                )
                            },
                        )
                        .child(div().flex().child(button(
                            &theme,
                            ElementId::from(format!("remove-{}", s.id)),
                            "Remove",
                            false,
                            true,
                            move |w, cx| remove(remove_id.clone(), w, cx),
                        )))
                        .into_any_element()
                })
                .collect()
        };
        let servers = section(&theme, "Servers", card(&theme).children(server_rows));

        let on_revoke_device = self.on_revoke_device.clone();
        let device_rows: Vec<gpui::AnyElement> = self
            .devices
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let revoke = on_revoke_device.clone();
                let revoke_id = d.id.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(16.0))
                    .when(i > 0, |el| el.border_t_1().border_color(theme.border))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text)
                                            .child(d.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .text_color(theme.text_secondary)
                                            .child(d.detail.clone()),
                                    ),
                            )
                            .when(d.current, |el| {
                                el.child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.success)
                                        .child("This device"),
                                )
                            }),
                    )
                    .child(div().flex().child(button(
                        &theme,
                        ElementId::from(format!("revoke-device-{}", d.id)),
                        "Remove",
                        false,
                        true,
                        move |w, cx| revoke(revoke_id.clone(), w, cx),
                    )))
                    .into_any_element()
            })
            .collect();
        let on_revoke_others = self.on_revoke_others.clone();
        let devices_section = (!self.devices.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(section(
                    &theme,
                    "Devices",
                    card(&theme).children(device_rows),
                ))
                .child(div().flex().child(button(
                    &theme,
                    "revoke-other-devices",
                    "Sign out other devices",
                    false,
                    false,
                    move |w, cx| on_revoke_others(w, cx),
                )))
        });

        let create = self.on_create_code.clone();
        let add = section(
            &theme,
            "Add a server",
            match self.code.clone() {
                None => div()
                    .flex()
                    .child(button(
                        &theme,
                        "create-code",
                        "Create one-time code",
                        true,
                        false,
                        move |w, cx| create(w, cx),
                    ))
                    .into_any_element(),
                Some(code) => card(&theme)
                    .items_center()
                    .gap(px(6.0))
                    .p(px(18.0))
                    .child(
                        div()
                            .text_size(px(28.0))
                            .font_weight(FontWeight::BOLD)
                            .font_family("monospace")
                            .text_color(theme.text)
                            .child(code.code.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(theme.text_secondary)
                            .child(format!(
                                "On the machine run  console login --code {}",
                                code.code
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.text_tertiary)
                            .child(format!("Works once and expires {}.", code.expires)),
                    )
                    .into_any_element(),
            },
        );

        let refresh = self.on_refresh.clone();
        let sign_out = self.on_sign_out.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text)
                                    .child("Console account"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(theme.text_secondary)
                                    .child("Your servers and the machines waiting to join them."),
                            ),
                    )
                    .child(button(
                        &theme,
                        "account-refresh",
                        if self.loading {
                            "Refreshing…"
                        } else {
                            "Refresh"
                        },
                        false,
                        false,
                        move |w, cx| refresh(w, cx),
                    )),
            )
            .child(section(&theme, "Signed in", profile))
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    div()
                        .text_size(px(12.5))
                        .text_color(theme.danger)
                        .child(error),
                )
            })
            .children(pending)
            .children(devices_section)
            .child(servers)
            .child(add)
            .child(div().flex().child(button(
                &theme,
                "account-sign-out",
                "Sign out",
                false,
                true,
                move |w, cx| sign_out(w, cx),
            )))
    }
}
