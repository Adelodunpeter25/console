//! The Console account page: who is signed in, machines waiting for approval,
//! the servers on the account with a live online check, and the signed-in
//! devices. Also the two dialogs it opens: add a server and rename one.

use crate::input::ComposerInput;
use crate::markdown::render::MONO_FAMILY;
use crate::primitives::icons::{IconName, app_icon};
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
}

/// Where one server's update check stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ServerUpdateState {
    #[default]
    Idle,
    Busy,
    UpToDate,
    Available(String),
    Updating,
    Disabled,
    Failed(String),
}

/// The page for one server.
#[derive(Clone)]
pub struct ServerDetail {
    pub row: AccountServerRow,
    pub build: String,
    pub update: ServerUpdateState,
}

impl AccountServerRow {
    fn platform_name(&self) -> &str {
        match self.platform.as_str() {
            "darwin" => "macOS",
            "linux" => "Linux",
            "windows" => "Windows",
            other => other,
        }
    }

    fn status(&self) -> String {
        let platform = self.platform_name();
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
    /// The server whose page is showing, if any.
    pub detail: Option<ServerDetail>,
    pub on_open: OnId,
    pub on_back: OnClick,
    /// The flag is true to install, false to only check.
    pub on_update: OnResolve,
    pub on_rename: OnId,
    pub on_remove: OnId,
    pub on_rename_device: OnId,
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

fn server_row(theme: &Theme, index: usize, s: &AccountServerRow, on_open: &OnId) -> impl IntoElement {
    let dot = match s.live {
        ServerLive::Online => theme.success,
        ServerLive::Offline => theme.text_tertiary,
        ServerLive::Checking => theme.text_ghost,
    };
    let hover = theme.overlay;
    let open = on_open.clone();
    let id = s.id.clone();
    row(theme, index)
        .id(ElementId::from(format!("server-row-{}", s.id)))
        .cursor_pointer()
        .hover(move |el| el.bg(hover))
        .on_click(move |_, window, cx| open(id.clone(), window, cx))
        .child(div().flex_none().size(px(8.0)).rounded_full().bg(dot))
        .child(row_text(
            theme,
            s.name.clone(),
            s.status(),
            theme.text_secondary,
        ))
        .child(app_icon(IconName::ChevronRight, 14.0, theme.text_tertiary))
}

fn fact(theme: &Theme, index: usize, label: &'static str, value: String) -> gpui::Div {
    row(theme, index)
        .justify_between()
        .text_size(px(13.0))
        .child(div().text_color(theme.text_secondary).child(label))
        .child(div().min_w_0().truncate().text_color(theme.text).child(value))
}

fn server_page(theme: &Theme, d: &ServerDetail, page: &AccountPage) -> gpui::Div {
    let s = &d.row;
    let back = page.on_back.clone();
    let header = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .id("server-back")
                .flex_none()
                .p(px(4.0))
                .cursor_pointer()
                .on_click(move |_, window, cx| back(window, cx))
                .child(app_icon(IconName::ArrowLeft, 16.0, theme.text_secondary)),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .child(s.name.clone()),
        );
    let status = match s.live {
        ServerLive::Checking => "Checking…",
        ServerLive::Online => "Online",
        ServerLive::Offline => "Offline",
    };
    let unknown = || "Unknown".to_string();
    let mut facts = card(theme)
        .child(fact(theme, 0, "Status", status.to_string()))
        .child(fact(
            theme,
            1,
            "Platform",
            Some(s.platform_name().to_string())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(unknown),
        ))
        .child(fact(
            theme,
            2,
            "Build",
            Some(d.build.clone()).filter(|b| !b.is_empty()).unwrap_or_else(unknown),
        ));
    if s.live == ServerLive::Offline
        && let Some(seen) = &s.last_seen
    {
        facts = facts.child(fact(theme, 3, "Activity", seen.clone()));
    }

    let (note, label, apply) = match &d.update {
        ServerUpdateState::Idle => (None, "Check for updates", false),
        ServerUpdateState::Busy => (None, "Checking…", false),
        ServerUpdateState::UpToDate => (Some("Up to date".to_string()), "Check for updates", false),
        ServerUpdateState::Available(latest) => {
            (Some(format!("Build {latest} is available")), "Update", true)
        }
        ServerUpdateState::Updating => (Some("Updates when idle".to_string()), "Check again", false),
        ServerUpdateState::Disabled => (
            Some("Updates are turned off on this server".to_string()),
            "Check for updates",
            false,
        ),
        ServerUpdateState::Failed(message) => (Some(message.clone()), "Check for updates", false),
    };
    let enabled = s.live == ServerLive::Online && d.update != ServerUpdateState::Busy;
    let update = page.on_update.clone();
    let update_id = s.id.clone();
    let update_button = if enabled {
        button(theme, "server-update", label, apply, move |w, cx| {
            update(update_id.clone(), apply, w, cx)
        })
        .into_any_element()
    } else {
        div()
            .opacity(0.5)
            .child(button(theme, "server-update", label, apply, |_, _| {}))
            .into_any_element()
    };
    let rename = page.on_rename.clone();
    let rename_id = s.id.clone();
    let remove = page.on_remove.clone();
    let remove_id = s.id.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(header)
        .child(facts)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(update_button)
                .children(note.map(|text| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.5))
                        .text_color(theme.text_secondary)
                        .child(text)
                })),
        )
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(button(theme, "server-rename", "Rename", false, move |w, cx| {
                    rename(rename_id.clone(), w, cx)
                }))
                .child(button(theme, "server-remove", "Remove", false, move |w, cx| {
                    remove(remove_id.clone(), w, cx)
                })),
        )
}

fn device_row(
    theme: &Theme,
    index: usize,
    d: &DeviceRow,
    on_rename: &OnId,
    on_revoke: &OnId,
) -> gpui::Div {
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
    let rename = on_rename.clone();
    let rename_id = d.id.clone();
    row(theme, index)
        .child(app_icon(icon, 18.0, theme.text_secondary))
        .child(row_text(theme, d.name.clone(), line, line_color))
        .child(quiet_button(
            theme,
            ElementId::from(format!("rename-device-{}", d.id)),
            "Rename",
            move |w, cx| rename(rename_id.clone(), w, cx),
        ))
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

        if let Some(detail) = &self.detail {
            return server_page(&theme, detail, &self)
                .when_some(self.error.clone(), |el, error| {
                    el.child(
                        div()
                            .text_size(px(12.5))
                            .text_color(theme.danger)
                            .child(error),
                    )
                })
                .into_any_element();
        }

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
                    server_row(&theme, i, s, &self.on_open).into_any_element()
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
                        .map(|(i, d)| {
                            device_row(
                                &theme,
                                i,
                                d,
                                &self.on_rename_device,
                                &self.on_revoke_device,
                            )
                        }),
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
            .into_any_element()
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
    pub device: bool,
    pub input: Entity<ComposerInput>,
    pub busy: bool,
    pub error: Option<String>,
    pub on_save: OnClick,
    pub on_close: OnClick,
}

impl RenderOnce for RenameServerModal {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let (title, label) = if self.device {
            ("Rename device", "Device name")
        } else {
            ("Rename server", "Server name")
        };
        let content =
            field(&theme, label, self.input).when_some(self.error, |el, error| {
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
            title: title.to_string(),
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
