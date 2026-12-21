//! The Console account page: who is signed in, machines waiting for approval,
//! the servers on the account with a live online check, and the signed-in
//! devices. Also the two dialogs it opens: add a server and rename one.

use crate::input::ComposerInput;
use crate::markdown::render::MONO_FAMILY;
use crate::primitives::icons::{IconName, app_icon};
use crate::primitives::menu::{ContextMenuHandle, MenuAlign, MenuItem, dropdown_menu};
use crate::theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, Entity, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::rc::Rc;

type OnClick = Rc<dyn Fn(&mut Window, &mut App) + 'static>;
type OnId = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
type OnResolve = Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static>;

/// Live answer from a direct check of one server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ServerLive {
    /// Being checked.
    #[default]
    Checking,
    Online,
    Offline,
}

#[derive(Clone)]
pub struct AccountServerRow {
    pub id: String,
    pub name: String,
    /// As the server reports it, e.g. "darwin".
    pub platform: String,
    pub live: ServerLive,
    /// Shown for an offline server, e.g. "Last seen 2h ago".
    pub last_seen: Option<String>,
    pub menu: ContextMenuHandle,
}

impl AccountServerRow {
    fn status(&self) -> String {
        let platform = match self.platform.as_str() {
            "darwin" => "macOS",
            "linux" => "Linux",
            "windows" => "Windows",
            other => other,
        };
        match self.live {
            ServerLive::Checking => "Checking…".to_string(),
            ServerLive::Online if platform.is_empty() => "Online".to_string(),
            ServerLive::Online => format!("Online, {platform}"),
            ServerLive::Offline => match &self.last_seen {
                Some(seen) => format!("Offline. {seen}"),
                None => "Offline".to_string(),
            },
        }
    }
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
    pub platform: String,
    pub last_used: String,
    pub current: bool,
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
    pub on_refresh: OnClick,
    pub on_resolve: OnResolve,
    pub on_add_server: OnClick,
    pub on_rename: OnId,
    pub on_remove: OnId,
    pub on_revoke_device: OnId,
    pub on_revoke_others: OnClick,
    pub on_sign_out: OnClick,
}

/// The command that signs a machine in to this account. Without a code the
/// machine asks for the account email and then waits for approval.
pub fn login_command(code: Option<&str>, name: &str) -> String {
    // Pasted into an unknown shell, so only characters that are plain text
    // inside double quotes in all of them are kept.
    let name: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || " ._-'(),&".contains(*c))
        .collect();
    let name = name.trim();
    let mut command = "console login".to_string();
    if let Some(code) = code {
        command.push_str(&format!(" --code {code}"));
    }
    if !name.is_empty() {
        command.push_str(&format!(" --name \"{name}\""));
    }
    command
}

fn initials(name: &str) -> String {
    let mut words = name.split_whitespace().filter_map(|w| w.chars().next());
    let first = words.next();
    let last = words.next_back();
    first
        .into_iter()
        .chain(last)
        .flat_map(char::to_uppercase)
        .collect()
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

fn section(
    theme: &Theme,
    title: &'static str,
    action: Option<impl IntoElement>,
    body: impl IntoElement,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .min_h(px(28.0))
                .px(px(4.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child(title),
                )
                .children(action),
        )
        .child(body)
}

/// A filled button, for the actions a dialog or card exists for.
fn button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: &'static str,
    primary: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (bg, fg, border) = if primary {
        (theme.accent, theme.on_inverse, theme.accent)
    } else {
        (theme.raised, theme.text, theme.border_strong)
    };
    let hover = theme.overlay;
    div()
        .id(id)
        .flex_none()
        .px(px(14.0))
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

/// A text-only button, so actions stay quieter than the rows they act on.
fn quiet_button(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover = theme.text;
    div()
        .id(id)
        .flex_none()
        .px(px(4.0))
        .py(px(6.0))
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.text_secondary)
        .cursor_pointer()
        .hover(move |s| s.text_color(hover))
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(label)
}

fn row(theme: &Theme, index: usize) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(16.0))
        .py(px(11.0))
        .when(index > 0, |el| el.border_t_1().border_color(theme.border))
}

fn row_text(theme: &Theme, title: String, line: String, line_color: gpui::Hsla) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .truncate()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .child(title),
        )
        .child(
            div()
                .truncate()
                .text_size(px(12.5))
                .text_color(line_color)
                .child(line),
        )
}

/// A machine asking to join, shown on the page and in the Add server dialog.
fn pending_card(theme: &Theme, p: &PendingRow, on_resolve: &OnResolve) -> gpui::Div {
    let approve = on_resolve.clone();
    let decline = on_resolve.clone();
    let approve_id = p.id.clone();
    let decline_id = p.id.clone();
    card(theme)
        .border_color(theme.accent.opacity(0.45))
        .p(px(16.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .child(format!("{} wants to join", p.machine_name)),
        )
        .when(!p.detail.is_empty(), |el| {
            el.child(
                div()
                    .mt(px(2.0))
                    .text_size(px(12.5))
                    .text_color(theme.text_secondary)
                    .child(p.detail.clone()),
            )
        })
        .child(
            div()
                .mt(px(2.0))
                .text_size(px(12.5))
                .text_color(theme.text_secondary)
                .child("Approve only if the machine shows this code."),
        )
        .child(
            div()
                .my(px(12.0))
                .text_size(px(26.0))
                .font_weight(FontWeight::MEDIUM)
                .font_family(MONO_FAMILY)
                .text_color(theme.text)
                .child(p.check_code.clone()),
        )
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(button(
                    theme,
                    ElementId::from(format!("approve-{}", p.id)),
                    "Approve",
                    true,
                    move |w, cx| approve(approve_id.clone(), true, w, cx),
                ))
                .child(button(
                    theme,
                    ElementId::from(format!("decline-{}", p.id)),
                    "Decline",
                    false,
                    move |w, cx| decline(decline_id.clone(), false, w, cx),
                )),
        )
}

fn server_row(
    theme: &Theme,
    index: usize,
    s: &AccountServerRow,
    on_rename: &OnId,
    on_remove: &OnId,
) -> gpui::Div {
    let dot = match s.live {
        ServerLive::Online => theme.success,
        ServerLive::Offline => theme.text_tertiary,
        ServerLive::Checking => theme.text_ghost,
    };
    let hover = theme.overlay;
    let trigger = div()
        .id(ElementId::from(format!("server-options-{}", s.id)))
        .flex_none()
        .p(px(5.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |el| el.bg(hover))
        .child(app_icon(IconName::Ellipsis, 16.0, theme.text_secondary));
    let rename = on_rename.clone();
    let remove = on_remove.clone();
    let id = s.id.clone();
    row(theme, index)
        .child(div().flex_none().size(px(8.0)).rounded_full().bg(dot))
        .child(row_text(
            theme,
            s.name.clone(),
            s.status(),
            theme.text_secondary,
        ))
        .child(dropdown_menu(
            trigger,
            ElementId::from(format!("server-menu-{}", s.id)),
            &s.menu,
            MenuAlign::BelowRight,
            move |_| {
                let rename = rename.clone();
                let remove = remove.clone();
                let rename_id = id.clone();
                let remove_id = id.clone();
                vec![
                    MenuItem::new("Rename", move |w, cx| rename(rename_id.clone(), w, cx))
                        .icon(IconName::Pencil.path()),
                    MenuItem::new("Remove", move |w, cx| remove(remove_id.clone(), w, cx))
                        .icon(IconName::TrashBinMinimalistic.path())
                        .destructive(true),
                ]
            },
        ))
}

fn device_row(theme: &Theme, index: usize, d: &DeviceRow, on_revoke: &OnId) -> gpui::Div {
    let icon = match d.platform.as_str() {
        "android" | "ios" => IconName::Smartphone,
        _ => IconName::Laptop,
    };
    let (line, line_color) = if d.current {
        ("This device".to_string(), theme.success)
    } else {
        (d.last_used.clone(), theme.text_secondary)
    };
    let revoke = on_revoke.clone();
    let id = d.id.clone();
    row(theme, index)
        .child(app_icon(icon, 18.0, theme.text_secondary))
        .child(row_text(theme, d.name.clone(), line, line_color))
        .when(!d.current, |el| {
            el.child(quiet_button(
                theme,
                ElementId::from(format!("revoke-device-{}", d.id)),
                "Sign out",
                move |w, cx| revoke(id.clone(), w, cx),
            ))
        })
}

impl RenderOnce for AccountPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);

        let refresh = self.on_refresh.clone();
        let sign_out = self.on_sign_out.clone();
        let profile = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(4.0))
            .child(
                div()
                    .flex_none()
                    .size(px(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(theme.raised)
                    .text_size(px(15.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text)
                    .child(initials(&self.name)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text)
                            .child(self.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(theme.text_secondary)
                            .child(self.email.clone()),
                    ),
            )
            .child(quiet_button(
                &theme,
                "account-refresh",
                if self.loading {
                    "Refreshing…"
                } else {
                    "Refresh"
                },
                move |w, cx| refresh(w, cx),
            ))
            .child(quiet_button(
                &theme,
                "account-sign-out",
                "Sign out",
                move |w, cx| sign_out(w, cx),
            ));

        let server_rows: Vec<gpui::AnyElement> = if self.servers.is_empty() {
            vec![
                row(&theme, 0)
                    .text_size(px(12.5))
                    .text_color(theme.text_secondary)
                    .child(if self.loading {
                        "Loading…"
                    } else {
                        "No servers yet"
                    })
                    .into_any_element(),
            ]
        } else {
            self.servers
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    server_row(&theme, i, s, &self.on_rename, &self.on_remove).into_any_element()
                })
                .collect()
        };
        let add = self.on_add_server.clone();
        let servers = section(
            &theme,
            "Servers",
            Some(quiet_button(
                &theme,
                "add-server",
                "Add server",
                move |w, cx| add(w, cx),
            )),
            card(&theme).children(server_rows),
        );

        let mut devices = self.devices.clone();
        devices.sort_by_key(|d| !d.current);
        let devices_section = (!devices.is_empty()).then(|| {
            let revoke_others = self.on_revoke_others.clone();
            section(
                &theme,
                "Signed-in devices",
                devices.iter().any(|d| !d.current).then(|| {
                    quiet_button(
                        &theme,
                        "revoke-other-devices",
                        "Sign out others",
                        move |w, cx| revoke_others(w, cx),
                    )
                }),
                card(&theme).children(
                    devices
                        .iter()
                        .enumerate()
                        .map(|(i, d)| device_row(&theme, i, d, &self.on_revoke_device)),
                ),
            )
        });

        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(profile)
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    div()
                        .px(px(4.0))
                        .text_size(px(12.5))
                        .text_color(theme.danger)
                        .child(error),
                )
            })
            .children(
                self.pending
                    .iter()
                    .map(|p| pending_card(&theme, p, &self.on_resolve)),
            )
            .child(servers)
            .children(devices_section)
    }
}

fn field(theme: &Theme, label: &'static str, input: Entity<ComposerInput>) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_secondary)
                .child(label),
        )
        .child(
            div()
                .p(px(6.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.canvas)
                .child(input),
        )
}

fn note(theme: &Theme, text: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.5))
        .text_color(theme.text_secondary)
        .child(text.into())
}

/// Add a server: a command with a one-time code that joins straight away, or a
/// plain sign-in on the machine that is approved here.
#[derive(IntoElement)]
pub struct AddServerModal {
    pub name_input: Entity<ComposerInput>,
    /// None while the code is being created.
    pub command: Option<String>,
    /// The same sign-in without a code.
    pub approval_command: String,
    pub expires: String,
    pub copied: bool,
    pub error: Option<String>,
    /// Names of the machines that joined while the dialog was open.
    pub joined: Vec<String>,
    pub pending: Vec<PendingRow>,
    pub on_copy: OnClick,
    pub on_new_code: OnClick,
    pub on_resolve: OnResolve,
    pub on_close: OnClick,
}

impl RenderOnce for AddServerModal {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let new_code = self.on_new_code.clone();
        let has_command = self.command.is_some();
        let command = match (self.command, self.error) {
            (Some(command), _) => div().text_color(theme.text).child(command),
            (None, Some(error)) => div().text_color(theme.danger).child(error),
            (None, None) => div()
                .text_color(theme.text_tertiary)
                .child("Creating a code…"),
        };

        let content = div()
            .id("add-server-scroll")
            .max_h(px(440.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(12.0))
            // First, so Approve and Decline are never below the fold.
            .children(
                self.pending
                    .iter()
                    .map(|p| pending_card(&theme, p, &self.on_resolve).flex_none()),
            )
            .children(self.joined.iter().map(|name| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(12.5))
                    .text_color(theme.success)
                    .child(app_icon(IconName::Check, 13.0, theme.success))
                    .child(format!("{name} was added"))
            }))
            .child(field(&theme, "Name (optional)", self.name_input))
            .child(note(
                &theme,
                "Run this on the new machine. It joins right away:",
            ))
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(7.0))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.canvas)
                    .text_size(px(12.5))
                    .font_family(MONO_FAMILY)
                    .child(command),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(note(&theme, self.expires).flex_1())
                    .child(quiet_button(
                        &theme,
                        "add-server-new-code",
                        "New code",
                        move |w, cx| new_code(w, cx),
                    ))
                    .when(has_command, |el| {
                        let copy = self.on_copy.clone();
                        el.child(button(
                            &theme,
                            "add-server-copy",
                            if self.copied { "Copied" } else { "Copy" },
                            false,
                            move |w, cx| copy(w, cx),
                        ))
                    }),
            )
            .child(div().h(px(1.0)).flex_none().bg(theme.border))
            .child(note(
                &theme,
                format!(
                    "Or run {} there and enter your account email. The machine then appears here for you to approve.",
                    self.approval_command
                ),
            ));

        let close = self.on_close.clone();
        super::Modal {
            title: "Add server".to_string(),
            width: 440.0,
            content: content.into_any_element(),
            footer: div()
                .flex()
                .justify_end()
                .child(button(
                    &theme,
                    "add-server-done",
                    "Done",
                    false,
                    move |w, cx| close(w, cx),
                ))
                .into_any_element(),
            on_close: self.on_close,
        }
    }
}

#[derive(IntoElement)]
pub struct RenameServerModal {
    pub input: Entity<ComposerInput>,
    pub busy: bool,
    pub error: Option<String>,
    pub on_save: OnClick,
    pub on_close: OnClick,
}

impl RenderOnce for RenameServerModal {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let content =
            field(&theme, "Server name", self.input).when_some(self.error, |el, error| {
                el.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme.danger)
                        .child(error),
                )
            });
        let save = self.on_save.clone();
        let cancel = self.on_close.clone();
        super::Modal {
            title: "Rename server".to_string(),
            width: 360.0,
            content: content.into_any_element(),
            footer: div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(button(
                    &theme,
                    "rename-server-cancel",
                    "Cancel",
                    false,
                    move |w, cx| cancel(w, cx),
                ))
                .child(button(
                    &theme,
                    "rename-server-save",
                    if self.busy { "Renaming…" } else { "Save" },
                    true,
                    move |w, cx| save(w, cx),
                ))
                .into_any_element(),
            on_close: self.on_close,
        }
    }
}
