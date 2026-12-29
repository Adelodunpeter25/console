//! The Console account page: who is signed in, machines waiting for approval,
//! the servers on the account with a live online check, and the signed-in
//! devices. Also the two dialogs it opens: add a server and rename one.

use super::kit::{
    button, card, danger_button, icon_button_labelled, note, page as ui_page, quiet_button, row,
    row_text, section, switch,
};
use crate::input::ComposerInput;
use crate::markdown::render::MONO_FAMILY;
use crate::primitives::icons::{IconName, app_icon};
use crate::primitives::{ContextMenuHandle, MenuAlign, MenuItem, dropdown_menu};
use crate::theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, div, px,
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

/// A server's internet settings as last read from it.
#[derive(Clone, Debug, Default)]
pub struct InternetSettings {
    pub status: Option<console_core::services::EgressStatus>,
    pub busy: bool,
    pub error: Option<String>,
    /// Result of the last test.
    pub test: Option<String>,
    /// Counts requests, so a late quiet read cannot undo a newer change.
    pub revision: u64,
}

/// A change to one server's internet settings, or a test of them.
pub enum InternetAction {
    Share(bool),
    Via(String),
    Fallback(bool),
    Test,
}

type OnInternet = Rc<dyn Fn(String, InternetAction, &mut Window, &mut App) + 'static>;

/// Whether other servers may work on a server, as last read from it.
#[derive(Clone, Debug, Default)]
pub struct RemoteAccess {
    /// The server has answered with this setting. One with the feature off
    /// never does, and shows nothing.
    pub known: bool,
    /// None when the last request left it unclear.
    pub status: Option<console_core::services::RemoteAccessStatus>,
    pub busy: bool,
    /// The running request is a change, which a new read must not overtake.
    pub changing: bool,
    pub error: Option<String>,
    /// Counts requests, so a late reply cannot undo a newer one.
    pub revision: u64,
}

type OnRemoteAccess = Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static>;

/// The page for one server.
#[derive(Clone)]
pub struct ServerDetail {
    pub remote_access: RemoteAccess,
    pub internet: InternetSettings,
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

/// One skill in the account's list.
#[derive(Clone, Debug)]
pub struct SkillRow {
    pub key: String,
    pub name: String,
    pub description: String,
    pub content: String,
    pub version: String,
    pub changed: String,
    /// Whether every server has this version.
    pub synced: bool,
    pub servers: String,
}

/// The skills page: the list, the open skill and what was found at first sync.
#[derive(Clone, Debug, Default)]
pub struct SkillsPage {
    pub skills: Vec<SkillRow>,
    pub selected: Option<String>,
    /// The first-sync pop-up: lines to show, or none.
    pub import: Option<Vec<String>>,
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
    /// The skills page, when it is showing.
    pub skills_page: Option<SkillsPage>,
    pub skills_summary: String,
    pub on_skills: OnClick,
    pub on_skills_back: OnClick,
    pub on_skill_select: OnId,
    pub on_skill_close: OnClick,
    pub on_skill_delete: OnId,
    pub on_skill_import_done: OnClick,
    pub on_open: OnId,
    pub on_back: OnClick,
    /// The flag is true to install, false to only check.
    pub on_update: OnResolve,
    pub on_internet: OnInternet,
    pub on_remote_access: OnRemoteAccess,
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
    on_open: &OnId,
) -> impl IntoElement {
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
        .min_h(px(44.0))
        .justify_between()
        .child(note(theme, label))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .child(value),
        )
}

fn internet_section(
    theme: &Theme,
    d: &ServerDetail,
    page: &AccountPage,
    menu: &ContextMenuHandle,
) -> gpui::Div {
    let s = &d.row;
    let internet = &d.internet;
    let online = s.live == ServerLive::Online;
    let mut body = card(theme);

    if let Some(status) = internet.status.as_ref().filter(|_| online) {
        let enabled = !internet.busy;
        let act = page.on_internet.clone();
        let id = s.id.clone();
        let share = status.share;
        body = body.child(
            row(theme, 0)
                .child(row_text(
                    theme,
                    "Share internet".to_string(),
                    format!("Let your other servers browse through {}", s.name),
                    theme.text_secondary,
                ))
                .child(
                    switch(theme, share)
                        .id("internet-share")
                        .cursor_pointer()
                        .when(!enabled, |el| el.opacity(0.5))
                        .on_click(move |_, window, cx| {
                            if enabled {
                                act(id.clone(), InternetAction::Share(!share), window, cx)
                            }
                        }),
                ),
        );

        let chosen = status.peers.iter().find(|p| p.id == status.via);
        let label = match chosen {
            Some(peer) => peer.name.clone(),
            None if status.via.is_empty() => "Direct".to_string(),
            None => "Removed server".to_string(),
        };
        let trigger = div()
            .id("internet-via")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(7.0))
            .border_1()
            .border_color(theme.border_strong)
            .bg(theme.raised)
            .cursor_pointer()
            .text_size(px(12.5))
            .text_color(theme.text)
            .child(label)
            .child(app_icon(IconName::ChevronDown, 12.0, theme.text_tertiary));
        let act = page.on_internet.clone();
        let id = s.id.clone();
        let via = status.via.clone();
        let peers = status.peers.clone();
        body = body.child(
            row(theme, 1)
                .child(row_text(
                    theme,
                    "Agent browses through".to_string(),
                    format!("The browser the agent uses on {}", s.name),
                    theme.text_secondary,
                ))
                .child(dropdown_menu(
                    trigger,
                    "internet-via-menu",
                    menu,
                    MenuAlign::BelowRight,
                    move |_| {
                        let pick = |to: String, name: String, allowed: bool| {
                            let act = act.clone();
                            let id = id.clone();
                            let selected = via == to;
                            MenuItem::new(name, move |window, cx| {
                                act(id.clone(), InternetAction::Via(to.clone()), window, cx)
                            })
                            .selected(selected)
                            .disabled(!allowed || !enabled)
                        };
                        let mut items = vec![pick(String::new(), "Direct".to_string(), true)];
                        for peer in &peers {
                            let name = if peer.share {
                                peer.name.clone()
                            } else {
                                format!("{} (not sharing)", peer.name)
                            };
                            items.push(pick(peer.id.clone(), name, peer.share));
                        }
                        items
                    },
                )),
        );

        let mut index = 2;
        if let Some(fallback) = status.fallback.filter(|_| !status.via.is_empty()) {
            let name = chosen.map_or("that server", |p| p.name.as_str());
            let line = if status.offline {
                format!("{name} is offline, so {} is going direct for now", s.name)
            } else {
                "Sites may block you while it is direct".to_string()
            };
            let act = page.on_internet.clone();
            let id = s.id.clone();
            body = body.child(
                row(theme, index)
                    .child(row_text(
                        theme,
                        format!("Use direct when {name} is offline"),
                        line,
                        theme.text_secondary,
                    ))
                    .child(
                        switch(theme, fallback)
                            .id("internet-fallback")
                            .cursor_pointer()
                            .when(!enabled, |el| el.opacity(0.5))
                            .on_click(move |_, window, cx| {
                                if enabled {
                                    act(id.clone(), InternetAction::Fallback(!fallback), window, cx)
                                }
                            }),
                    ),
            );
            index += 1;
        }

        let act = page.on_internet.clone();
        let id = s.id.clone();
        body = body.child(
            row(theme, index)
                .child(row_text(
                    theme,
                    "Check the connection".to_string(),
                    internet
                        .test
                        .clone()
                        .unwrap_or_else(|| "See which address websites see".to_string()),
                    theme.text_secondary,
                ))
                .child(button(
                    theme,
                    "internet-test",
                    "Test",
                    false,
                    move |w, cx| {
                        if enabled {
                            act(id.clone(), InternetAction::Test, w, cx)
                        }
                    },
                )),
        );
    } else {
        let note = if !online {
            format!("Bring {} online to change these.", s.name)
        } else if internet.busy {
            "Loading…".to_string()
        } else {
            "These settings could not be loaded.".to_string()
        };
        body = body.child(
            row(theme, 0)
                .text_size(px(13.0))
                .text_color(theme.text_secondary)
                .child(note),
        );
    }

    section(theme, "Internet", None::<gpui::Div>, body).children(
        internet
            .error
            .clone()
            .filter(|_| online)
            .map(|error| note(theme, error)),
    )
}

fn remote_access_section(theme: &Theme, d: &ServerDetail, page: &AccountPage) -> Option<gpui::Div> {
    let s = &d.row;
    let access = &d.remote_access;
    if !access.known {
        return None;
    }
    let online = s.live == ServerLive::Online;
    let body = if let Some(status) = access.status.as_ref().filter(|_| online) {
        let enabled = !access.busy;
        let act = page.on_remote_access.clone();
        let id = s.id.clone();
        let allow = status.allow;
        row(theme, 0)
            .child(
                row_text(
                    theme,
                    "Let my other servers work here",
                    "They can run commands and use the logins saved on this server.",
                    theme.text_secondary,
                )
                .when(!status.protected, |el| {
                    el.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.warning)
                            .child(
                                "This server can't hide its login files, so those commands can read and copy them.",
                            ),
                    )
                }),
            )
            .child(
                switch(theme, allow)
                    .id("remote-access")
                    .cursor_pointer()
                    .when(!enabled, |el| el.opacity(0.5))
                    .on_click(move |_, window, cx| {
                        if enabled {
                            act(id.clone(), !allow, window, cx)
                        }
                    }),
            )
    } else {
        let note = if !online {
            format!("Bring {} online to change this.", s.name)
        } else if access.busy {
            "Loading…".to_string()
        } else {
            "This setting could not be loaded.".to_string()
        };
        row(theme, 0)
            .text_size(px(13.0))
            .text_color(theme.text_secondary)
            .child(note)
    };
    Some(
        section(
            theme,
            "Remote access",
            None::<gpui::Div>,
            card(theme).child(body),
        )
        .children(
            access
                .error
                .clone()
                .filter(|_| online)
                .map(|error| note(theme, error)),
        ),
    )
}

fn server_page(
    theme: &Theme,
    d: &ServerDetail,
    page: &AccountPage,
    menu: &ContextMenuHandle,
) -> gpui::Div {
    let s = &d.row;
    let back = page.on_back.clone();
    let back = icon_button_labelled(
        theme,
        "server-back",
        IconName::ArrowLeft,
        "Account",
        false,
        move |w, cx| back(w, cx),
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
            Some(d.build.clone())
                .filter(|b| !b.is_empty())
                .unwrap_or_else(unknown),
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
        ServerUpdateState::Updating => {
            (Some("Updates when idle".to_string()), "Check again", false)
        }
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
    let update_button = button(theme, "server-update", label, apply, move |w, cx| {
        if enabled {
            update(update_id.clone(), apply, w, cx)
        }
    })
    .when(!enabled, |el| el.opacity(0.5));
    let version = if d.build.is_empty() {
        "Installed build unknown".to_string()
    } else {
        format!("Installed build {}", d.build)
    };
    let software = card(theme).child(
        row(theme, 0)
            .child(row_text(
                theme,
                note.unwrap_or_else(|| "Software update".to_string()),
                version,
                theme.text_secondary,
            ))
            .child(update_button),
    );

    let rename = page.on_rename.clone();
    let rename_id = s.id.clone();
    let remove = page.on_remove.clone();
    let remove_id = s.id.clone();
    let manage = card(theme)
        .child(
            row(theme, 0)
                .child(row_text(
                    theme,
                    "Rename server",
                    "Change how it appears on your devices",
                    theme.text_secondary,
                ))
                .child(button(
                    theme,
                    "server-rename",
                    "Rename",
                    false,
                    move |w, cx| rename(rename_id.clone(), w, cx),
                )),
        )
        .child(
            row(theme, 1)
                .child(row_text(
                    theme,
                    "Remove server",
                    "It stops accepting this account. Run console login on it to add it again.",
                    theme.text_secondary,
                ))
                .child(danger_button(
                    theme,
                    "server-remove",
                    "Remove",
                    move |w, cx| remove(remove_id.clone(), w, cx),
                )),
        );

    ui_page(
        theme,
        s.name.clone(),
        "One of your servers.",
        Some(back.into_any_element()),
    )
    .child(facts)
    .child(internet_section(theme, d, page, menu))
    .children(remote_access_section(theme, d, page))
    .child(section(theme, "Software", None::<gpui::Div>, software))
    .child(section(theme, "Manage", None::<gpui::Div>, manage))
}

fn skills_row(theme: &Theme, summary: &str, open: &OnClick) -> gpui::Div {
    let open = open.clone();
    section(
        theme,
        "Skills",
        None::<gpui::Div>,
        card(theme).child(
            row(theme, 0)
                .id("open-skills")
                .cursor_pointer()
                .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| open(w, cx))
                .child(row_text(
                    theme,
                    "Account skills",
                    summary.to_string(),
                    theme.text_secondary,
                ))
                .child(app_icon(IconName::ChevronRight, 16.0, theme.text_secondary)),
        ),
    )
}

fn skills_page(theme: &Theme, s: &SkillsPage, page: &AccountPage) -> gpui::Div {
    let back = page.on_skills_back.clone();
    let back = icon_button_labelled(
        theme,
        "skills-back",
        IconName::ArrowLeft,
        "Account",
        false,
        move |w, cx| back(w, cx),
    );
    let refresh = page.on_refresh.clone();
    let refresh = quiet_button(
        theme,
        "skills-refresh",
        if page.loading {
            "Refreshing…"
        } else {
            "Refresh"
        },
        move |w, cx| refresh(w, cx),
    );
    let mut list = card(theme);
    for (i, skill) in s.skills.iter().enumerate() {
        let select = page.on_skill_select.clone();
        let key = skill.key.clone();
        let dot = if skill.synced {
            theme.success
        } else {
            theme.warning
        };
        list = list.child(
            row(theme, i)
                .id(ElementId::from(format!("skill-{}", skill.key)))
                .cursor_pointer()
                .when(s.selected.as_deref() == Some(skill.key.as_str()), |el| {
                    el.bg(theme.overlay_strong)
                })
                .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                    select(key.clone(), w, cx)
                })
                .child(row_text(
                    theme,
                    skill.name.clone(),
                    skill.description.clone(),
                    theme.text_secondary,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(dot))
                        .child(skill.servers.clone()),
                ),
        );
    }
    if s.skills.is_empty() {
        list = list.child(
            row(theme, 0)
                .text_size(px(12.5))
                .text_color(theme.text_secondary)
                .child("No skills yet. Add one to ~/.agents/skills on any server."),
        );
    }
    let left = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .flex_1()
        .min_w_0()
        .child(list);
    let fact = |label: &'static str, value: String| {
        div()
            .flex()
            .justify_between()
            .gap(px(12.0))
            .text_size(px(12.0))
            .child(div().text_color(theme.text_tertiary).child(label))
            .child(div().text_color(theme.text).child(value))
    };
    let panel = s
        .selected
        .as_ref()
        .and_then(|k| s.skills.iter().find(|x| &x.key == k))
        .map(|skill| {
            let delete = page.on_skill_delete.clone();
            let close = page.on_skill_close.clone();
            let key = skill.key.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .w(px(300.0))
                .flex_none()
                .p(px(18.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.raised)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text)
                                .child(skill.name.clone()),
                        )
                        .child(
                            div()
                                .id("skill-close")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded(px(8.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.overlay_strong))
                                .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                                    close(w, cx)
                                })
                                .child(app_icon(IconName::X, 14.0, theme.text_secondary)),
                        ),
                )
                .child(note(theme, skill.description.clone()))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .pt(px(14.0))
                        .border_t_1()
                        .border_color(theme.border)
                        .child(fact("Version", skill.version.clone()))
                        .child(fact("Last changed", skill.changed.clone()))
                        .child(fact("On servers", skill.servers.clone())),
                )
                .child(note(
                    theme,
                    "To change a skill, edit its file on any server.",
                ))
                .child(danger_button(
                    theme,
                    "skill-delete",
                    "Delete",
                    move |w, cx| delete(key.clone(), w, cx),
                ))
        });
    let summary = if page.skills_summary.is_empty() {
        String::new()
    } else {
        page.skills_summary.clone()
    };
    let actions = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(back)
        .child(refresh);
    ui_page(theme, "Skills", summary, Some(actions.into_any_element())).child(
        div()
            .flex()
            .items_start()
            .gap(px(20.0))
            .child(left)
            .children(panel),
    )
}

fn skills_import_modal(theme: &Theme, lines: &[String], done: &OnClick) -> gpui::AnyElement {
    let done = done.clone();
    let mut body = div().flex().flex_col().gap(px(8.0));
    for line in lines {
        body = body.child(note(theme, line.clone()));
    }
    super::Modal {
        title: "Found skills on your servers".to_string(),
        width: 420.0,
        content: body.into_any_element(),
        footer: div()
            .flex()
            .justify_end()
            .child(button(theme, "skills-import-done", "Got it", true, {
                let done = done.clone();
                move |w, cx| done(w, cx)
            }))
            .into_any_element(),
        on_close: done,
    }
    .into_any_element()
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);

        if let Some(detail) = &self.detail {
            let menu = window
                .use_keyed_state("internet-via-menu", cx, |_, cx| ContextMenuHandle::new(cx))
                .read(cx)
                .clone();
            return server_page(&theme, detail, &self, &menu)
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

        if let Some(skills) = &self.skills_page {
            let import = skills
                .import
                .as_ref()
                .map(|lines| skills_import_modal(&theme, lines, &self.on_skill_import_done));
            return div()
                .child(skills_page(&theme, skills, &self))
                .children(import)
                .into_any_element();
        }

        let refresh = self.on_refresh.clone();
        let sign_out = self.on_sign_out.clone();
        let skills_section = skills_row(&theme, &self.skills_summary, &self.on_skills);
        let profile = card(&theme).child(
            row(&theme, 0)
                .child(
                    div()
                        .flex_none()
                        .size(px(48.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(theme.overlay_strong)
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text)
                        .child(initials(&self.name)),
                )
                .child(row_text(
                    &theme,
                    self.name.clone(),
                    self.email.clone(),
                    theme.text_secondary,
                ))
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
                )),
        );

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
                .map(|(i, s)| server_row(&theme, i, s, &self.on_open).into_any_element())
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
                card(&theme).children(devices.iter().enumerate().map(|(i, d)| {
                    device_row(&theme, i, d, &self.on_rename_device, &self.on_revoke_device)
                })),
            )
        });

        ui_page(
            &theme,
            "Account",
            "Your profile, servers and signed-in devices.",
            None,
        )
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
        .child(skills_section)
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
        let content = field(&theme, label, self.input).when_some(self.error, |el, error| {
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
