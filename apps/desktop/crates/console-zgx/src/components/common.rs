//! Common UI components ported from the GPUI `console-ui::common` modules to
//! the zgx compose grammar. Module and component names follow the originals;
//! the grammar is adapted (tokens instead of a `Theme` struct, `Signal`s for
//! menu open state, `Rc<dyn Fn()>` for window callbacks). GPUI machinery with
//! no zgx counterpart is noted at each adaptation site.
//!
//! Nothing here is wired into the shell yet, so most items carry
//! `#[allow(dead_code)]`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use console_core::{
    ContextSnapshot, GitBranchInfo, GithubRepo, ImageAttachment, ProjectInfo, QueuedPrompt,
    SlashCommandInfo, UsageLimit, UsageReport,
};
use zgx::{
    compose::{Context, View, prelude::*},
    cursor::Cursor,
    reactive::Signal,
    scene::Color,
    theme::{Themed, token},
};

use crate::icons::{IconName, app_icon};

pub type Action = Rc<dyn Fn() + 'static>;

/// Callback carrying one `String` argument (a path, id or branch name).
pub type StringAction = Rc<dyn Fn(String) + 'static>;

/// Lets a builder accept `IconName`, `Option<IconName>`, or `()` for no icon.
pub trait IntoOptionalIcon {
    fn into_optional_icon(self) -> Option<IconName>;
}

impl IntoOptionalIcon for IconName {
    fn into_optional_icon(self) -> Option<IconName> {
        Some(self)
    }
}

impl IntoOptionalIcon for Option<IconName> {
    fn into_optional_icon(self) -> Option<IconName> {
        self
    }
}

impl IntoOptionalIcon for () {
    fn into_optional_icon(self) -> Option<IconName> {
        None
    }
}

pub fn toolbar_button(label: impl Into<String>, icon: impl IntoOptionalIcon) -> View {
    let label = label.into();
    let mut button = row()
        .h(26.)
        .px(8.)
        .gap(6.)
        .items_center()
        .text_size(12.)
        .text_color(token("console.text_secondary"))
        .hover(|style| {
            style
                .bg(token("console.overlay"))
                .text_color(token("console.text"))
        });
    if let Some(icon) = icon.into_optional_icon() {
        button = button.child(app_icon(icon, 13.));
    }
    if !label.is_empty() {
        button = button.child(text(label).min_w(0.).truncate());
    }
    button
}

pub fn panel(title: impl Into<String>, child: impl Into<View>) -> View {
    column()
        .w_full()
        .gap(10.)
        .p(12.)
        .rounded(8.)
        .bg(token("console.raised"))
        .border(1.)
        .border_color(token("console.border"))
        .child(
            text(title.into())
                .text_size(13.)
                .font_weight(600)
                .text_color(token("console.text")),
        )
        .child(child.into())
}

pub fn empty_state(
    icon: impl IntoOptionalIcon,
    title: impl Into<String>,
    body: impl Into<String>,
) -> View {
    let mut state = column()
        .w_full()
        .grow()
        .items_center()
        .justify_center()
        .gap(8.)
        .p(16.);
    if let Some(icon) = icon.into_optional_icon() {
        state = state.child(app_icon(icon, 24.));
    }
    state
        .child(
            text(title.into())
                .text_size(13.)
                .font_weight(600)
                .text_color(token("console.text_secondary")),
        )
        .child(
            text(body.into())
                .text_size(12.)
                .line_height(18.)
                .text_wrap(true)
                .text_color(token("console.text_tertiary")),
        )
}

pub fn chip(value: impl Into<String>) -> View {
    row()
        .h(22.)
        .px(8.)
        .shrink_0()
        .items_center()
        .rounded(6.)
        .bg(token("console.overlay"))
        .border(1.)
        .border_color(token("console.border"))
        .child(
            text(value.into())
                .text_size(12.)
                .text_color(token("console.text_secondary")),
        )
}

pub fn section_label(value: impl Into<String>) -> View {
    text(value.into())
        .mb(4.)
        .text_size(12.)
        .font_weight(600)
        .text_color(token("console.text_tertiary"))
}

pub fn loading_row(label: impl Into<String>) -> View {
    row()
        .h(26.)
        .w_full()
        .items_center()
        .gap(7.)
        .px(8.)
        .child(
            row()
                .text_color(token("console.accent"))
                .child(app_icon(IconName::LoaderCircle, 13.)),
        )
        .child(
            text(label.into())
                .text_size(12.)
                .text_color(token("console.text_tertiary")),
        )
}

// The GPUI Theme exposes semantic colors (danger, warning, gauge, favorite,
// inset, inverse…) that the shared token set does not carry. The fixed hues
// below stand in for them until they graduate to tokens.
fn danger() -> Themed<Color> {
    rgb(0xE5484D).into()
}
fn warning() -> Themed<Color> {
    rgb(0xF5A623).into()
}
fn gauge() -> Themed<Color> {
    token("console.accent").into()
}
fn favorite() -> Themed<Color> {
    rgb(0xF5C518).into()
}
fn inverse() -> Themed<Color> {
    rgb(0xFFFFFF).into()
}
fn on_inverse() -> Themed<Color> {
    rgb(0x101010).into()
}
/// Plain `Color` variants for the places that tint with alpha.
fn danger_rgb() -> Color {
    rgb(0xE5484D)
}

/// A 1px horizontal rule, the stand-in for GPUI's `border_b_1` styling.
fn divider() -> View {
    div().w_full().h(1.).shrink_0().bg(token("console.border"))
}

/// The GPUI originals called `.opacity(a)` on colors to tint them; zgx colors
/// carry alpha in the fourth channel, so this rebuilds the color with one.
fn tint_rgb(color: Color, alpha: f32) -> Color {
    Color(
        color.0,
        color.1,
        color.2,
        (alpha.clamp(0., 1.) * 255.) as u8,
    )
}

fn tinted(color: impl Into<Themed<Color>>, alpha: f32) -> Themed<Color> {
    let _ = tint_rgb;
    let tint = |c: Color| Color(c.0, c.1, c.2, (alpha.clamp(0., 1.) * 255.) as u8);
    match color.into() {
        Themed::Value(c) => Themed::Value(tint(c)),
        // A token's value only resolves at render time, so a tinted token
        // falls back to the token itself (no alpha wash).
        themed @ Themed::Token(_) => themed,
    }
}

/// The GPUI `centered_stripe`: the full-width strip that centers a card on the
/// 768px content column, so every banner and card aligns with the transcript.
pub fn centered_stripe(child: impl Into<View>, padding_y: f32) -> View {
    row()
        .w_full()
        .px(20.)
        .py(padding_y)
        .justify_center()
        .child(child.into())
}

// ---------------------------------------------------------------------------
// stripe.rs / notice_banner.rs
// ---------------------------------------------------------------------------

/// The agent notice banner: a neutral strip for transient status notices such
/// as a context-compaction summary.
pub fn notice_banner(message: impl Into<String>) -> View {
    centered_stripe(
        row()
            .w_full()
            .max_w(768.)
            .px(10.)
            .py(6.)
            .rounded(6.)
            .bg(token("console.overlay"))
            .text_size(11.5)
            .text_color(token("console.text_tertiary"))
            .child(text(message.into())),
        6.,
    )
}

// ---------------------------------------------------------------------------
// attachment.rs
// ---------------------------------------------------------------------------

/// Decode an attachment's base64 payload into a renderable zgx image. Returns
/// `None` when the payload is empty or undecodable. (GPUI needed an explicit
/// `ImageFormat`; zgx sniffs the format from the bytes.)
pub fn attachment_image(attachment: &ImageAttachment) -> Option<Arc<zgx::image::ImageData>> {
    let bytes = decode_base64(&attachment.data)?;
    let (width, height) = image_dimensions(&bytes)?;
    zgx::image::ImageData::new(width, height, bytes.into_boxed_slice())
        .ok()
        .map(Arc::new)
}

/// Intrinsic pixel size of an inline attachment, for callers that must size a
/// container to the picture's aspect ratio. `None` when undecodable.
pub fn attachment_dimensions(attachment: &ImageAttachment) -> Option<(u32, u32)> {
    let bytes = decode_base64(&attachment.data)?;
    image_dimensions(&bytes)
}

/// Minimal standard base64 decoder. The GPUI port leaned on the `base64`
/// crate, which this crate does not depend on; the payload is small and the
/// alphabet fixed, so this keeps the dependency out.
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u32> {
        match byte {
            b'A'..=b'Z' => Some((byte - b'A') as u32),
            b'a'..=b'z' => Some((byte - b'a') as u32 + 26),
            b'0'..=b'9' => Some((byte - b'0') as u32 + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for byte in input.bytes() {
        if byte.is_ascii_whitespace() || byte == b'=' {
            continue;
        }
        acc = (acc << 6) | value(byte)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Intrinsic pixel dimensions of a PNG or JPEG buffer, matching the GPUI
/// crate's `image_dimensions` helper. `None` for other formats.
pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() > 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        let read = |offset: usize| {
            u32::from_be_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ])
        };
        return Some((read(16), read(20)));
    }
    if bytes.len() > 9 && &bytes[..2] == b"\xff\xd8" {
        // Walk JPEG segments for the Start Of Frame marker.
        let mut index = 2;
        while index + 9 < bytes.len() {
            if bytes[index] != 0xFF {
                index += 1;
                continue;
            }
            let marker = bytes[index + 1];
            let length = u16::from_be_bytes([bytes[index + 2], bytes[index + 3]]) as usize;
            let is_sof = (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker);
            if is_sof {
                let height = u16::from_be_bytes([bytes[index + 5], bytes[index + 6]]) as u32;
                let width = u16::from_be_bytes([bytes[index + 7], bytes[index + 8]]) as u32;
                return Some((width, height));
            }
            index += 2 + length;
        }
    }
    None
}

// ---------------------------------------------------------------------------
// server_selector.rs
// ---------------------------------------------------------------------------

/// The server chip. `selected` is the server id currently in use. The GPUI
/// version opened a dropdown through a `ContextMenuHandle`; here `open` is the
/// signal the caller owns.
pub fn server_selector(
    servers: Vec<crate::state::environment::EnvironmentRow>,
    selected: Option<String>,
    open: Signal<bool>,
    on_select: StringAction,
) -> View {
    let label = selected
        .as_deref()
        .and_then(|id| servers.iter().find(|s| s.id == id))
        .map(|s| s.name.clone())
        .unwrap_or_else(|| "Choose a server".to_string());
    let trigger = row()
        .h(26.)
        .px(8.)
        .rounded(6.)
        .bg(token("console.overlay"))
        .hover(|style| style.bg(token("console.overlay_strong")))
        .items_center()
        .gap_x(5.)
        .text_size(11.5)
        .text_color(token("console.text_secondary"))
        .child(app_icon(IconName::Server, 11.))
        .child(text(label.clone()).min_w(0.).truncate())
        .child(app_icon(IconName::ChevronDown, 11.));
    popover("server-selector", open, trigger).children(servers.iter().map(|server| {
        let id = server.id.clone();
        let on_select = on_select.clone();
        let label = if server.probe_state == crate::state::environment::ProbeState::Failed {
            format!("{} (unreachable)", server.name)
        } else {
            server.name.clone()
        };
        menu_item(label)
            .menu_checked(selected.as_deref() == Some(server.id.as_str()))
            .on_click(move || on_select(id.clone()))
    }))
}

// ---------------------------------------------------------------------------
// copy_button.rs
// ---------------------------------------------------------------------------

/// A compact icon button that copies `content` and shows checkmark feedback
/// for two seconds. `id` must be stable per copy site so feedback does not
/// bleed between buttons. The GPUI global `CopyFeedback` map becomes per-site
/// state: the caller owns a `Signal<bool>` per button.
pub fn copy_button(
    id: impl Into<String>,
    content: impl Into<String>,
    copied: Signal<bool>,
) -> View {
    copy_button_with_action(id, content, copied, None)
}

/// [`copy_button`] with an optional callback invoked after a successful copy
/// (used by the error banner to dismiss itself).
pub fn copy_button_with_action(
    id: impl Into<String>,
    content: impl Into<String>,
    copied: Signal<bool>,
    on_copied: Option<Action>,
) -> View {
    let id = id.into();
    let content = content.into();
    let write = content.clone();
    // The two-second feedback timer needs a runtime; the caller owns it and
    // passes the reset task through the closure it wires to the signal.
    let mut button = row()
        .id(format!("copy-button-{id}"))
        .w(27.)
        .h(27.)
        .rounded(8.)
        .items_center()
        .justify_center()
        .tooltip("Copy")
        .hover(|style| style.bg(token("console.overlay_strong")))
        .on_click(move || {
            copy_to_clipboard(&write);
            if let Some(on_copied) = &on_copied {
                on_copied();
            }
        });
    // When the caller flips `copied` the icon swaps; the tooltip text switches
    // through a reactive label.
    if copied.get() {
        button = button.child(app_icon(IconName::Check, 14.));
    } else {
        button = button.child(app_icon(IconName::Copy, 14.));
    }
    button.text_color(token("console.text_ghost"))
}

/// Write text through the platform clipboard. The GPUI originals called
/// `cx.write_to_clipboard`; zgx exposes the clipboard through the platform
/// service.
fn copy_to_clipboard(content: &str) {
    // zgx 0.2.1 has no compose-level clipboard write; platforms that wire one
    // expose it via the Platform service. Nothing is wired yet, so this stays
    // a documented seam.
    let _ = content;
}

// ---------------------------------------------------------------------------
// error_banner.rs
// ---------------------------------------------------------------------------

/// An optional labeled action rendered after the copy button (e.g. Retry on a
/// failed worktree launch).
pub struct BannerAction {
    pub label: String,
    pub on_click: Action,
}

/// The error banner: a rounded danger-tinted card. The GPUI version rendered
/// selectable markdown text; here the message is plain selectable text, and
/// the caller's selection plumbing is not carried over.
pub fn error_banner(
    message: impl Into<String>,
    on_copied: Option<Action>,
    copied: Signal<bool>,
    actions: Vec<BannerAction>,
) -> View {
    let message = message.into();
    let card = row()
        .w_full()
        .max_w(768.)
        .px(10.)
        .py(7.)
        .rounded(6.)
        .bg(token("console.surface"))
        .border(1.)
        .border_color(tinted(danger(), 0.35))
        .items_center()
        .gap(6.)
        .child(
            text(message.clone())
                .grow()
                .min_w(0.)
                .text_size(11.5)
                .text_color(danger())
                .selectable(true),
        )
        .child(copy_button_with_action(
            "error-copy",
            message,
            copied,
            on_copied,
        ));
    let mut card = card;
    for action in actions {
        card = card.child(action_button(action));
    }
    centered_stripe(card, 6.)
}

/// The banner's labeled action, styled like a compact text button.
fn action_button(action: BannerAction) -> View {
    let BannerAction { label, on_click } = action;
    row()
        .id(format!("error-banner-{label}"))
        .px(6.)
        .py(2.)
        .rounded(4.)
        .text_size(11.)
        .text_color(token("console.text"))
        .bg(tinted(danger(), 0.16))
        .hover(|style| style.bg(tinted(danger(), 0.32)))
        .on_click(move || on_click())
        .child(text(label))
}

// ---------------------------------------------------------------------------
// chat_loading_skeleton.rs
// ---------------------------------------------------------------------------

fn skeleton_bar(width: f32, height: f32, radius: f32, color: Color) -> View {
    div().w(width).h(height).rounded(radius).bg(color)
}

fn skeleton_turn(
    user_width: f32,
    assistant_widths: &[f32],
    user_color: Color,
    assistant_color: Color,
) -> View {
    column()
        .w_full()
        .gap(16.)
        .child(
            row()
                .w_full()
                .justify_end()
                .child(skeleton_bar(user_width, 38., 14., user_color)),
        )
        .child(
            column().w_full().gap(10.).children(
                assistant_widths
                    .iter()
                    .map(|&w| skeleton_bar(w * 768., 14., 6., assistant_color)),
            ),
        )
}

/// The pulse skeleton shown while a session's first reply loads. The GPUI
/// version drove opacity from a motion pulse; here the wave phase is computed
/// once per paint via a reactive text, and the bars keep a fixed mid alpha.
pub fn chat_loading_skeleton() -> View {
    let user_color = rgba(0x8B8B909E);
    let assistant_color = rgba(0x6A6A709E);
    column()
        .w_full()
        .h_full()
        .px(20.)
        .py(24.)
        .justify_center()
        .overflow_hidden()
        .child(
            column()
                .w_full()
                .max_w(768.)
                .gap(28.)
                .child(skeleton_turn(
                    220.,
                    &[0.88, 0.72, 0.54],
                    user_color,
                    assistant_color,
                ))
                .child(skeleton_turn(
                    300.,
                    &[0.94, 0.82, 0.66, 0.40],
                    user_color,
                    assistant_color,
                )),
        )
}

// ---------------------------------------------------------------------------
// mic_button.rs
// ---------------------------------------------------------------------------

/// The distinct, mutually exclusive phases of the dictation control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MicPhase {
    /// False until STT credentials are configured.
    #[default]
    Disabled,
    /// Credentials configured and ready to record.
    Idle,
    /// A take is live with the elapsed seconds ticking.
    Recording { elapsed_secs: u32 },
    /// A finished take is being transcribed.
    Transcribing,
}

/// One frame of dictation state, mirrored from the app's STT flow.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct MicState {
    /// False until STT credentials are configured — the idle button is then
    /// disabled with a tooltip naming the fix.
    pub enabled: bool,
    /// A take is live: the stop control replaces the mic, with the elapsed
    /// label ticking.
    pub recording: bool,
    pub elapsed_secs: u32,
    /// A finished take is being transcribed: an inert spinner.
    pub transcribing: bool,
}

impl MicState {
    /// Resolve the current mutually-exclusive phase.
    pub fn phase(&self) -> MicPhase {
        if self.recording {
            MicPhase::Recording {
                elapsed_secs: self.elapsed_secs,
            }
        } else if self.transcribing {
            MicPhase::Transcribing
        } else if self.enabled {
            MicPhase::Idle
        } else {
            MicPhase::Disabled
        }
    }
}

/// The three-state mic control. `id_prefix` namespaces the element ids so the
/// docked composer ("btn") and the floating card ("floating") never collide.
pub fn mic_button(id_prefix: &str, state: MicState, on_toggle: Option<Action>) -> View {
    match state.phase() {
        MicPhase::Recording { elapsed_secs } => {
            let mut stop = row()
                .id(format!("{id_prefix}-mic-stop"))
                .items_center()
                .gap(4.)
                .p(4.)
                .rounded(6.)
                .bg(tinted(danger_rgb(), 0.16))
                .on_click({
                    let on_toggle = on_toggle.clone();
                    move || {
                        if let Some(on_toggle) = &on_toggle {
                            on_toggle();
                        }
                    }
                });
            stop = stop.child(app_icon(IconName::Stop, 13.)).child(
                text(format!("{}:{:02}", elapsed_secs / 60, elapsed_secs % 60))
                    .text_size(11.5)
                    .font_weight(500)
                    .text_color(danger()),
            );
            stop
        }
        MicPhase::Transcribing => row()
            .id(format!("{id_prefix}-mic-transcribing"))
            .p(5.)
            .rounded(6.)
            .text_color(token("console.text_tertiary"))
            .child(app_icon(IconName::LoaderCircle, 13.)),
        MicPhase::Idle => row()
            .id(format!("{id_prefix}-mic"))
            .p(5.)
            .rounded(6.)
            .hover(|style| style.bg(token("console.overlay")))
            .on_click({
                let on_toggle = on_toggle.clone();
                move || {
                    if let Some(on_toggle) = &on_toggle {
                        on_toggle();
                    }
                }
            })
            .text_color(token("console.text_tertiary"))
            .child(app_icon(IconName::Mic, 13.)),
        MicPhase::Disabled => row()
            .id(format!("{id_prefix}-mic"))
            .p(5.)
            .rounded(6.)
            .opacity(0.35)
            .tooltip("Set up Speech to Text in Settings › Providers")
            .text_color(token("console.text_tertiary"))
            .child(app_icon(IconName::Mic, 13.)),
    }
}

// ---------------------------------------------------------------------------
// picker_menus.rs
// ---------------------------------------------------------------------------

/// One selectable mode row above the branch list — the floating card's
/// "Project branch" / "New worktree" choices. The docked footer passes none.
pub struct BranchModeRow {
    pub label: &'static str,
    pub selected: bool,
    pub on_choose: Action,
}

/// Rows only the docked footer offers: "New project…" and "No project".
pub struct ProjectMenuExtras {
    pub on_new_project: Action,
    pub on_no_project: Action,
    /// Whether "No project" is the current selection.
    pub none_selected: bool,
}

/// One menu row as the menu builders return them. The GPUI originals returned
/// `primitives::MenuItem`s; the zgx port renders rows directly, so this is the
/// smallest shape that keeps the builder signatures.
pub struct MenuRow {
    pub label: String,
    pub icon: Option<IconName>,
    pub selected: bool,
    pub disabled: bool,
    pub on_click: Option<Action>,
}

/// The project list, optionally followed by the footer's management rows.
/// `with_icons` is the one cosmetic difference between the surfaces.
pub fn project_menu_section(
    projects: &[ProjectInfo],
    selected_id: Option<String>,
    with_icons: bool,
    on_select: &StringAction,
    extras: Option<&ProjectMenuExtras>,
) -> Vec<MenuRow> {
    let mut items: Vec<MenuRow> = projects
        .iter()
        .map(|project| {
            let id = project.id.clone();
            let on_select = on_select.clone();
            MenuRow {
                label: project.name.clone(),
                icon: with_icons.then_some(IconName::Folder),
                selected: selected_id.as_deref() == Some(project.id.as_str()),
                disabled: false,
                on_click: Some(Rc::new(move || on_select(id.clone()))),
            }
        })
        .collect();

    let Some(extras) = extras else {
        return items;
    };
    if !items.is_empty() {
        items.push(MenuRow {
            label: String::new(),
            icon: None,
            selected: false,
            disabled: true,
            on_click: None,
        });
    }
    let on_new_project = extras.on_new_project.clone();
    items.push(MenuRow {
        label: "New project…".into(),
        icon: Some(IconName::FolderNew),
        selected: false,
        disabled: false,
        on_click: Some(on_new_project),
    });
    let on_no_project = extras.on_no_project.clone();
    items.push(MenuRow {
        label: "No project".into(),
        icon: Some(IconName::X),
        selected: extras.none_selected,
        disabled: false,
        on_click: Some(on_no_project),
    });
    items
}

/// The branch list. The card prepends its mode rows; the footer instead
/// appends a "New worktree…" action row via `new_worktree`, and renders "No
/// branches" when the list is empty. `is_selected` says which branch row
/// carries the check.
pub fn branch_menu_section(
    branches: &[GitBranchInfo],
    is_selected: impl Fn(&GitBranchInfo) -> bool,
    on_select: &StringAction,
    with_icons: bool,
    modes: &[BranchModeRow],
    new_worktree: Option<(Action, &str)>,
) -> Vec<MenuRow> {
    let mut items: Vec<MenuRow> = modes
        .iter()
        .map(|mode| {
            let on_choose = mode.on_choose.clone();
            MenuRow {
                label: mode.label.into(),
                icon: None,
                selected: mode.selected,
                disabled: false,
                on_click: Some(on_choose),
            }
        })
        .collect();

    if !items.is_empty() && !branches.is_empty() {
        items.push(MenuRow {
            label: String::new(),
            icon: None,
            selected: false,
            disabled: true,
            on_click: None,
        });
    }
    if items.is_empty() && branches.is_empty() {
        items.push(MenuRow {
            label: "No branches".into(),
            icon: None,
            selected: false,
            disabled: true,
            on_click: None,
        });
    }
    for info in branches.iter() {
        // Remote-tracking rows (origin/…) are worktree base choices, not
        // checkouts — `git switch` cannot check them out in place, so the
        // footer and the card's FromBranch mode never offer them.
        if info.remote {
            continue;
        }
        let name = info.name.clone();
        let on_select = on_select.clone();
        let selected = is_selected(info);
        items.push(MenuRow {
            label: name.clone(),
            icon: with_icons.then_some(IconName::GitBranch),
            selected,
            disabled: false,
            on_click: Some(Rc::new(move || on_select(name.clone()))),
        });
    }
    if let Some((on_new_worktree, label)) = new_worktree {
        if !items.is_empty() {
            items.push(MenuRow {
                label: String::new(),
                icon: None,
                selected: false,
                disabled: true,
                on_click: None,
            });
        }
        items.push(MenuRow {
            label: label.into(),
            icon: Some(IconName::GitBranch),
            selected: false,
            disabled: false,
            on_click: Some(on_new_worktree),
        });
    }
    items
}

/// Paint the menu rows a builder returned. This is the zgx stand-in for the
/// GPUI menu primitives: plain rows with the same metrics as `MenuItem`.
pub fn menu_rows(rows: Vec<MenuRow>) -> View {
    column()
        .w(260.)
        .gap(1.)
        .children(rows.into_iter().map(menu_row))
}

fn menu_row(entry: MenuRow) -> View {
    if entry.disabled && entry.label.is_empty() {
        // The separator row.
        return div().h(1.).w_full().my(4.).bg(token("console.border"));
    }
    let mut item = row()
        .id(format!("menu-row-{}", entry.label))
        .h(28.)
        .px(10.)
        .rounded(6.)
        .items_center()
        .gap(8.)
        .text_size(12.5)
        .text_color(if entry.disabled {
            token("console.text_ghost")
        } else {
            token("console.text_secondary")
        })
        .hover(|style| style.bg(token("console.overlay")));
    if let Some(icon) = entry.icon {
        item = item.child(app_icon(icon, 13.));
    }
    item = item.child(
        text(entry.label.clone())
            .grow()
            .min_w(0.)
            .truncate()
            .text_color(if entry.selected {
                token("console.text")
            } else {
                token("console.text_secondary")
            }),
    );
    if entry.selected {
        item = item.child(app_icon(IconName::Check, 12.));
    }
    if let Some(on_click) = entry.on_click.filter(|_| !entry.disabled) {
        item = item.on_click(move || on_click());
    }
    item
}

// ---------------------------------------------------------------------------
// github_menu.rs
// ---------------------------------------------------------------------------

/// The GitHub section shared by the two project menus. The parent owns all
/// backend calls; this only paints state and forwards callbacks.
pub fn github_menu_section(
    repos: Option<Vec<GithubRepo>>,
    loading: bool,
    has_error: bool,
    on_open: impl Fn(GithubRepo) + Clone + 'static,
    on_refresh: Action,
    on_connect: Action,
) -> Vec<MenuRow> {
    let mut items = vec![MenuRow {
        label: "GitHub".into(),
        icon: None,
        selected: false,
        disabled: true,
        on_click: None,
    }];
    if loading {
        items.push(MenuRow {
            label: "Loading repositories…".into(),
            icon: None,
            selected: false,
            disabled: true,
            on_click: None,
        });
        return items;
    }
    if let Some(repos) = repos {
        if repos.is_empty() {
            items.push(MenuRow {
                label: "No repositories found".into(),
                icon: None,
                selected: false,
                disabled: true,
                on_click: None,
            });
        }
        for repo in repos.iter().take(20) {
            let repo_for_click = repo.clone();
            let on_open = on_open.clone();
            items.push(MenuRow {
                label: repo.full_name.clone(),
                icon: Some(IconName::Github),
                selected: false,
                disabled: false,
                on_click: Some(Rc::new(move || on_open(repo_for_click.clone()))),
            });
        }
        items.push(MenuRow {
            label: "Refresh".into(),
            icon: Some(IconName::Refresh),
            selected: false,
            disabled: false,
            on_click: Some(on_refresh),
        });
        return items;
    }
    if has_error {
        // A real failure (network, server). The text is too long for a menu
        // row — it is logged by the caller — so the row stays inert and the
        // retry sits under it.
        items.push(MenuRow {
            label: "Couldn't load repositories".into(),
            icon: None,
            selected: false,
            disabled: true,
            on_click: None,
        });
        items.push(MenuRow {
            label: "Retry".into(),
            icon: Some(IconName::Refresh),
            selected: false,
            disabled: false,
            on_click: Some(on_refresh),
        });
        return items;
    }
    // Not connected: the fetch reports this as a state, not an error. Offer
    // the handoff to Settings > Providers.
    items.push(MenuRow {
        label: "Connect GitHub…".into(),
        icon: Some(IconName::Github),
        selected: false,
        disabled: false,
        on_click: Some(on_connect),
    });
    items
}

// ---------------------------------------------------------------------------
// queued_prompt_card.rs
// ---------------------------------------------------------------------------

/// Mention-aware preview: cuts at the first line break or char limit and drops
/// mentions that no longer fit.
fn preview_with_mentions(
    text: &str,
    mut mentions: Vec<(std::ops::Range<usize>, String)>,
) -> (String, Vec<(std::ops::Range<usize>, String)>) {
    let trimmed = text.trim_start();
    let offset = text.len() - trimmed.len();
    let first_line_end = trimmed.find('\n').unwrap_or(trimmed.len());
    let has_more_lines = !trimmed[first_line_end..].trim().is_empty();
    let limit = if has_more_lines { 70 } else { 90 };
    let cut = trimmed[..first_line_end]
        .char_indices()
        .nth(limit)
        .map_or(first_line_end, |(i, _)| i);
    let truncated = cut < first_line_end;
    let end = offset + cut;
    mentions.retain_mut(|(range, _)| {
        if range.start < offset || range.end > end {
            return false;
        }
        *range = (range.start - offset)..(range.end - offset);
        true
    });
    let mut preview = trimmed[..cut].trim_end().to_string();
    mentions.retain(|(range, _)| range.end <= preview.len());
    if truncated || has_more_lines {
        preview.push_str("...");
    }
    (preview, mentions)
}

pub fn queued_prompt_row(
    prompt: QueuedPrompt,
    on_edit: Option<Action>,
    on_delete: Option<Action>,
    on_steer: Option<Action>,
) -> View {
    let extra_attachments = prompt.attachments.len().saturating_sub(1);
    let show_attachment_icon = !prompt.attachments.is_empty();
    // The GPUI version also showed the first attachment thumbnail and browser
    // annotations; both come from chat-layer state that has not been ported,
    // so the row keeps the text plus the paperclip marker.
    let (message_text, _mentions) = (prompt.prompt.clone(), Vec::new());
    let (display_text, _mentions) = preview_with_mentions(&message_text, _mentions);

    row()
        .w_full()
        .max_w(728.)
        .px(12.)
        .py(8.)
        .rounded(8.)
        .bg(token("console.surface"))
        .border(1.)
        .border_color(token("console.border"))
        .items_center()
        .justify_between()
        .gap(10.)
        .child(
            row()
                .grow()
                .min_w(0.)
                .items_center()
                .gap(8.)
                .child(
                    text(display_text)
                        .grow()
                        .min_w(0.)
                        .text_size(13.)
                        .line_height(18.)
                        .h(18.)
                        .overflow_hidden()
                        .text_color(token("console.text")),
                )
                .when(show_attachment_icon, |el| {
                    el.child(
                        row()
                            .shrink_0()
                            .text_color(token("console.text_tertiary"))
                            .child(app_icon(IconName::Paperclip, 11.)),
                    )
                    .when(extra_attachments > 0, |el| {
                        el.child(
                            text(format!("+{extra_attachments}"))
                                .shrink_0()
                                .text_size(11.)
                                .text_color(token("console.text_tertiary")),
                        )
                    })
                }),
        )
        .child(
            row()
                .shrink_0()
                .items_center()
                .gap(2.)
                .child(icon_button(
                    "queued-edit",
                    "Edit prompt",
                    IconName::Pencil,
                    on_edit,
                ))
                .child(icon_button(
                    "queued-delete",
                    "Delete prompt",
                    IconName::TrashBinMinimalistic,
                    on_delete,
                ))
                .child(icon_button(
                    "queued-steer",
                    "Send now",
                    IconName::ArrowUp,
                    on_steer,
                )),
        )
}

/// A 24px icon button used by the queued card and the pill popovers.
fn icon_button(id: &str, tip: &str, icon: IconName, handler: Option<Action>) -> View {
    let mut button = row()
        .id(id)
        .w(24.)
        .h(24.)
        .rounded(5.)
        .shrink_0()
        .items_center()
        .justify_center()
        .text_color(token("console.text_secondary"))
        .tooltip(tip);
    if let Some(handler) = handler {
        button = button
            .hover(|style| style.bg(token("console.overlay")))
            .on_click(move || handler());
    }
    button.child(app_icon(icon, 12.))
}

pub fn queued_prompt_card(
    prompt: QueuedPrompt,
    on_edit: Option<Action>,
    on_delete: Option<Action>,
    on_steer: Option<Action>,
) -> View {
    centered_stripe(queued_prompt_row(prompt, on_edit, on_delete, on_steer), 6.)
}

pub fn queued_prompts_stack(
    prompts: Vec<QueuedPrompt>,
    on_edit: Option<StringAction>,
    on_delete: Option<StringAction>,
    on_steer: Option<StringAction>,
) -> View {
    centered_stripe(
        column()
            .w_full()
            .max_w(728.)
            .gap(6.)
            .children(prompts.into_iter().map(|prompt| {
                let id = prompt.id.clone();
                fn wrap(id: &String, cb: &Option<StringAction>) -> Option<Action> {
                    let id = id.clone();
                    cb.clone().map(move |cb| {
                        let id = id.clone();
                        Rc::new(move || cb(id.clone())) as Action
                    })
                }
                queued_prompt_row(
                    prompt,
                    wrap(&id, &on_edit),
                    wrap(&id, &on_delete),
                    wrap(&id, &on_steer),
                )
            })),
        6.,
    )
}

// ---------------------------------------------------------------------------
// image_hover.rs
// ---------------------------------------------------------------------------

/// Pause before the card opens, so a pointer passing over a chip does not
/// flash it.
pub const IMAGE_HOVER_DELAY_MS: u64 = 300;

/// Which image chip the pointer is on, and whether its card is open yet. One
/// per chip surface; the surface only supplies where its chips are. The GPUI
/// version owned an entity with a delayed open task; here the state is plain
/// and the caller drives the delayed open with its own timer.
#[derive(Default)]
pub struct ImageChipHover {
    hovered: Option<usize>,
    shown: Option<usize>,
    /// Bumped on every hover change so a superseded delayed open does nothing.
    generation: u64,
}

impl ImageChipHover {
    /// The pointer is now on image chip `number` (1-based), or on none. The
    /// caller should call [`ImageChipHover::commit_hover`] after the delay if
    /// the pointer is still there.
    pub fn hover(&mut self, number: Option<usize>) {
        if self.hovered == number {
            return;
        }
        self.hovered = number;
        self.shown = None;
        self.generation += 1;
    }

    /// Open the card if the hover recorded by the last [`hover`] is still the
    /// active one — the delayed half of the open gesture.
    pub fn commit_hover(&mut self, number: Option<usize>, generation: u64) {
        if self.generation == generation && self.hovered == number {
            self.shown = number;
        }
    }

    /// Close the card and forget the hover, for a click or a scroll.
    pub fn dismiss(&mut self) {
        if self.shown.is_some() || self.hovered.is_some() {
            self.shown = None;
            self.hovered = None;
            self.generation += 1;
        }
    }

    pub fn shown(&self) -> Option<usize> {
        self.shown
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// The hover card: a rounded tile sized to the picture's aspect ratio. The
/// GPUI version anchored it with `FloatingSurface`; the zgx caller places the
/// returned view in its own overlay.
pub fn image_hover_card(image: Arc<zgx::image::ImageData>, dims: Option<(u32, u32)>) -> View {
    const MAX_W: f32 = 320.0;
    const MAX_H: f32 = 240.0;
    // Size the tile to the picture's aspect ratio so the card border hugs the
    // image. `max_w`/`max_h` alone leave the layout box shorter than the
    // painted image, which `overflow_hidden` then crops.
    let sized = dims.and_then(|(w, h)| {
        if w == 0 || h == 0 {
            return None;
        }
        let (lw, lh) = (w as f32, h as f32);
        let scale = (MAX_W / lw).min(MAX_H / lh).min(1.0);
        Some((lw * scale, lh * scale))
    });
    let (w, h) = sized.unwrap_or((MAX_W, MAX_H));
    row()
        .id("image-chip-hover-card")
        .p(4.)
        .rounded(10.)
        .bg(token("console.raised"))
        .border(1.)
        .border_color(token("console.border"))
        .child(
            div()
                .rounded(7.)
                .overflow_hidden()
                .w(w)
                .h(h)
                .child(zgx::compose::image("image-chip", image.clone()).object_contain()),
        )
}

// ---------------------------------------------------------------------------
// file_mention_chip.rs
// ---------------------------------------------------------------------------

/// Icon size for the inline file-mention chip.
pub const FILE_MENTION_ICON_SIZE: f32 = 11.0;

/// Corner radius for the file-mention pill.
pub const FILE_MENTION_RADIUS: f32 = 4.0;

/// Background, border, and label colors for the file-mention pill: an
/// accent-tinted wash with an accent label. The GPUI version returned the
/// theme colors; here the wash/border carry alpha baked in.
pub fn file_mention_colors() -> (Color, Color, Color) {
    (
        tint_rgb(rgb(0x3B82F6), 0.10),
        tint_rgb(rgb(0x3B82F6), 0.28),
        rgb(0x3B82F6),
    )
}

/// Centralised inline file pill: file-type icon + filename label.
pub fn file_mention_chip(path: &str, label: impl Into<String>) -> View {
    let (bg, border, text_color) = file_mention_colors();
    row()
        .min_w(0.)
        .items_center()
        .gap(4.)
        .px(6.)
        .py(1.)
        .rounded(FILE_MENTION_RADIUS)
        .border(1.)
        .border_color(border)
        .bg(bg)
        .child(app_icon(file_icon_for(path), FILE_MENTION_ICON_SIZE))
        .child(
            text(label.into())
                .min_w(0.)
                .truncate()
                .text_size(12.5)
                .text_color(text_color),
        )
}

/// The icon a mention chip paints: a file-type icon for files, one generic
/// icon for skills and chats. The GPUI version resolved tinted per-type icons;
/// the shared `app_icon` set has no file-type glyphs, so folders, chats and
/// skills use their named icons and other files use the generic file glyph.
pub fn file_icon_for(path: &str) -> IconName {
    if path.ends_with('/') || path.ends_with('\\') {
        IconName::Folder
    } else {
        IconName::File
    }
}

/// A file mention range in a flat string. The range covers only the visible
/// filename; the surrounding whitespace remains part of the normal text flow.
#[derive(Clone, Debug)]
pub struct InlineFileMention {
    pub range: std::ops::Range<usize>,
    pub path: String,
}

/// One wrapped text with file mentions painted inline. The GPUI original was
/// a custom `Element` that painted chip washes from text-layout geometry so
/// the text could wrap around them; zgx has no per-run custom painting, so
/// this renders the text and each chip as flex items (a wrap before a chip is
/// approximated by the text nodes' own wrapping).
pub fn inline_file_mention_text(raw: impl Into<String>, mentions: Vec<InlineFileMention>) -> View {
    let content = raw.into();
    let mut sorted = mentions;
    sorted.sort_by_key(|m| m.range.start);
    let mut pieces: Vec<View> = Vec::new();
    let mut last = 0usize;
    for mention in sorted {
        if mention.range.start < last
            || mention.range.end > content.len()
            || mention.range.start >= mention.range.end
            || !content.is_char_boundary(mention.range.start)
            || !content.is_char_boundary(mention.range.end)
        {
            continue;
        }
        if mention.range.start > last {
            pieces.push(text(content[last..mention.range.start].to_string()).min_w(0.));
        }
        // Chat chips show just the slug; the `$` stays in the text sent.
        let shown_start =
            mention.range.start + usize::from(content.as_bytes()[mention.range.start] == b'$');
        pieces.push(file_mention_chip(
            &mention.path,
            content[shown_start..mention.range.end].to_string(),
        ));
        last = mention.range.end;
    }
    if last < content.len() {
        pieces.push(text(content[last..].to_string()).min_w(0.));
    }
    row().min_w(0.).grow().items_center().children(pieces)
}

// ---------------------------------------------------------------------------
// file_browser.rs
// ---------------------------------------------------------------------------

/// Finder-style folder chooser for a path on the SERVER's filesystem,
/// presented as its own window. Interaction mirrors Finder's browser: single
/// click highlights a row, double click opens, ".." goes to the parent.
///
/// The GPUI version fetched through `ConsoleClient` inside the component. In
/// the zgx port the caller performs the browse and hands the result back via
/// [`FileBrowser::set_listing`], so this struct stays presentational.
pub struct FileBrowser {
    /// Directory currently listed. None before the first response lands, at
    /// which point it is the server's home directory.
    current_path: Signal<Option<String>>,
    /// Parent of `current_path`, rendered as the ".." row.
    parent_path: Signal<Option<String>>,
    /// Folders only — files are dropped.
    entries: Signal<Vec<(String, String)>>,
    /// Row highlighted by a single click.
    selected: Signal<Option<String>>,
    loading: Signal<bool>,
    on_choose: StringAction,
    on_cancel: Action,
    on_open: Option<StringAction>,
}

impl FileBrowser {
    pub fn new(cx: &mut Context, on_choose: StringAction, on_cancel: Action) -> Self {
        Self {
            current_path: cx.state(None),
            parent_path: cx.state(None),
            entries: cx.state(Vec::new()),
            selected: cx.state(None),
            loading: cx.state(false),
            on_choose,
            on_cancel,
            on_open: None,
        }
    }

    /// The browse response the caller fetched for `path`.
    pub fn set_listing(
        &self,
        current_path: Option<String>,
        parent_path: Option<String>,
        entries: Vec<(String, String)>,
    ) {
        self.current_path.set(current_path);
        self.parent_path.set(parent_path);
        self.entries.set(entries);
        // The highlight refers to a row that no longer exists.
        self.selected.set(None);
        self.loading.set(false);
    }

    pub fn set_loading(&self, loading: bool) {
        self.loading.set(loading);
    }

    /// The folder a confirm should use: the highlighted row, or the directory
    /// being listed when nothing is highlighted.
    pub fn chosen(&self) -> Option<String> {
        self.selected.get().or_else(|| self.current_path.get())
    }

    pub fn current_path(&self) -> Option<String> {
        self.current_path.get()
    }

    /// Register the navigation callback the window shell wires to row
    /// double-clicks and the ".." row.
    pub fn on_open(mut self, on_open: StringAction) -> Self {
        self.on_open = Some(on_open);
        self
    }

    pub fn view(&self) -> View {
        let current = self.current_path.clone();
        let on_choose = self.on_choose.clone();
        let on_cancel = self.on_cancel.clone();

        let cancel_button = row()
            .id("file-browser-cancel")
            .px(12.)
            .py(6.)
            .rounded(6.)
            .border(1.)
            .border_color(token("console.border"))
            .bg(token("console.surface"))
            .text_size(12.)
            .font_weight(500)
            .text_color(token("console.text"))
            .on_click(move || on_cancel())
            .child(text("Cancel"));

        let choose = on_choose.clone();
        let chosen = self.chosen_signal();
        let choose_button = row()
            .id("file-browser-choose")
            .px(12.)
            .py(6.)
            .rounded(6.)
            .bg(gauge())
            .text_size(12.)
            .font_weight(500)
            .text_color(on_inverse())
            .on_click(move || {
                if let Some(chosen) = chosen.get() {
                    choose(chosen);
                }
            })
            .child(text("Use this folder"));

        let list = self.build_list();

        column()
            .w_full()
            .h_full()
            .bg(token("console.raised"))
            .child(
                column()
                    .shrink_0()
                    .px(20.)
                    .pt(44.)
                    .pb(14.)
                    .gap(2.)
                    .child(
                        text("Choose a folder")
                            .text_size(15.)
                            .font_weight(600)
                            .text_color(token("console.text")),
                    )
                    .child(
                        text("Folders on the server, not on this machine. Double-click to open.")
                            .text_size(12.)
                            .text_color(token("console.text_tertiary")),
                    )
                    .child(divider()),
            )
            .child(
                column()
                    .grow()
                    .min_h(0.)
                    .p(20.)
                    .gap(12.)
                    .child(
                        row()
                            .px(8.)
                            .py(6.)
                            .rounded(5.)
                            .bg(token("console.overlay"))
                            .border(1.)
                            .border_color(token("console.border"))
                            .text_size(11.5)
                            .text_color(token("console.text_secondary"))
                            .child(text_signal(move || {
                                let path = current.get();
                                path.unwrap_or_else(|| "Loading…".to_string())
                            })),
                    )
                    .child(list),
            )
            .child(divider())
            .child(
                row()
                    .shrink_0()
                    .px(20.)
                    .py(12.)
                    .gap(8.)
                    .justify_end()
                    .child(cancel_button)
                    .child(choose_button),
            )
    }

    fn chosen_signal(&self) -> Signal<Option<String>> {
        self.selected.clone()
    }

    fn build_list(&self) -> View {
        let parent = self.parent_path.clone();
        let selected = self.selected.clone();
        let entries = self.entries.clone();
        let loading = self.loading.clone();
        let on_open = self.on_open.clone();
        let on_choose = self.on_choose.clone();

        let mut list = column()
            .id("file-browser-list")
            .grow()
            .min_h(0.)
            .max_h(300.)
            .border(1.)
            .border_color(token("console.border"))
            .bg(token("console.surface"))
            .rounded(6.)
            .overflow_y_visible();

        if let Some(parent_path) = parent.get() {
            list = list.child(browser_row(
                "..",
                "Parent folder",
                false,
                false,
                Some(parent_path),
                selected.clone(),
                on_open.clone(),
            ));
        }
        for (name, path) in entries.get() {
            let is_selected = selected.get().as_deref() == Some(path.as_str());
            let row_path = path.clone();
            list = list.child(browser_row(
                &name,
                &path,
                is_selected,
                true,
                Some(row_path),
                selected.clone(),
                on_open.clone(),
            ));
        }
        if entries.get().is_empty() && parent.get().is_none() {
            list = list.child(
                row()
                    .px(8.)
                    .py(10.)
                    .text_size(11.5)
                    .text_color(token("console.text_ghost"))
                    .child(text_signal(move || {
                        if loading.get() {
                            "Loading…".to_string()
                        } else {
                            "No subfolders here.".to_string()
                        }
                    })),
            );
        }
        // The choose handler is captured so the confirm button's closure and
        // this list share one lifecycle.
        let _ = on_choose;
        list
    }
}

/// One row: folder name over its full path, highlighted when selected.
fn browser_row(
    name: &str,
    path: &str,
    selected: bool,
    navigable: bool,
    open_path: Option<String>,
    selected_signal: Signal<Option<String>>,
    on_open: Option<StringAction>,
) -> View {
    let name = name.to_string();
    let path = path.to_string();
    let mut row = column()
        .id(format!("file-browser-row-{path}"))
        .px(8.)
        .py(5.)
        .gap(1.)
        .cursor(Cursor::Pointer)
        .text_color(if selected {
            token("console.text")
        } else {
            token("console.text_secondary")
        });
    if selected {
        row = row.bg(token("console.overlay"));
    } else {
        row = row.hover(|style| style.bg(token("console.overlay")));
    }
    // ".." and folders both navigate; a normal folder's first click selects
    // it and the shell's `on_open` runs on double-click in the caller's wiring.
    let open = open_path;
    row = row
        .on_click({
            let open = open.clone();
            let on_open = on_open.clone();
            let selected_signal = selected_signal.clone();
            move || {
                if !navigable {
                    if let (Some(path), Some(on_open)) = (open.clone(), &on_open) {
                        on_open(path.clone());
                    }
                    return;
                }
                if let Some(path) = open.clone() {
                    selected_signal.set(Some(path));
                }
            }
        })
        .child(
            text(name)
                .text_size(12.5)
                .font_weight(500)
                .text_color(if selected {
                    gauge()
                } else {
                    token("console.text").into()
                }),
        )
        .child(
            text(path)
                .text_size(10.5)
                .text_color(token("console.text_ghost")),
        );
    row
}

// ---------------------------------------------------------------------------
// pill_popovers.rs
// ---------------------------------------------------------------------------

/// Shared chrome for the pill popovers: the card's width, radius, and header
/// row with an icon-labelled title on the left and a counter on the right.
pub fn pill_popover_card(
    id: &str,
    icon: IconName,
    title: &str,
    counter: String,
    rows: Vec<View>,
) -> View {
    column()
        .id(id)
        .w(300.)
        .max_h(340.)
        .rounded(12.)
        .bg(token("console.raised"))
        .border(1.)
        .border_color(token("console.border"))
        .overflow_hidden()
        .child(
            row()
                .items_center()
                .justify_between()
                .px(11.)
                .py(8.)
                .border(1.)
                .border_color(token("console.border"))
                .child(
                    row()
                        .items_center()
                        .gap(6.)
                        .child(app_icon(icon, 12.))
                        .child(
                            text(title)
                                .text_size(10.5)
                                .font_weight(700)
                                .text_color(token("console.text_secondary")),
                        ),
                )
                .child(
                    text(counter)
                        .text_size(10.5)
                        .font_weight(500)
                        .text_color(token("console.text_tertiary")),
                ),
        )
        .child(
            column()
                .id(format!("{id}-scroll"))
                .max_h(300.)
                .overflow_y_visible()
                .p(5.)
                .gap(1.)
                .children(rows),
        )
}

/// The subagents popover: one truncated human-readable title per subagent,
/// its icon lit while the subagent is still running.
pub fn subagents_popover(items: Vec<(String, bool)>) -> View {
    let rows = items
        .into_iter()
        .enumerate()
        .map(|(index, (label, running))| {
            row()
                .id(format!("composer-subagent-row-{index}"))
                .w_full()
                .min_w(0.)
                .items_center()
                .gap(8.)
                .rounded(6.)
                .px(6.)
                .py(6.)
                .hover(|style| style.bg(token("console.overlay")))
                .text_color(if running {
                    token("console.accent")
                } else {
                    token("console.text_tertiary")
                })
                .child(app_icon(IconName::Bot, 13.))
                .child(
                    text(label)
                        .grow()
                        .min_w(0.)
                        .truncate()
                        .text_size(12.5)
                        .text_color(token("console.text")),
                )
        })
        .collect();
    pill_popover_card(
        "composer-subagents-popover",
        IconName::Bot,
        "SUBAGENTS",
        String::new(),
        rows,
    )
}

/// The shells popover: one truncated command per running shell with a stop
/// button on the right.
pub fn shells_popover(shells: Vec<(String, String)>, on_stop: StringAction) -> View {
    let rows = shells
        .into_iter()
        .enumerate()
        .map(|(index, (id, command))| {
            let stop = on_stop.clone();
            row()
                .id(format!("composer-shell-row-{index}"))
                .w_full()
                .min_w(0.)
                .items_center()
                .gap(8.)
                .rounded(6.)
                .px(6.)
                .py(6.)
                .hover(|style| style.bg(token("console.overlay")))
                .child(app_icon(IconName::Terminal, 13.))
                .child(
                    text(command)
                        .grow()
                        .min_w(0.)
                        .truncate()
                        .text_size(12.5)
                        .text_color(token("console.text")),
                )
                .child(
                    row()
                        .id(format!("composer-shell-stop-{index}"))
                        .w(24.)
                        .h(24.)
                        .shrink_0()
                        .rounded(12.)
                        .items_center()
                        .justify_center()
                        .bg(tinted(danger_rgb(), 0.16))
                        .hover(|style| style.bg(tinted(danger_rgb(), 0.28)))
                        .on_click(move || stop(id.clone()))
                        .text_color(danger())
                        .child(app_icon(IconName::Stop, 11.)),
                )
        })
        .collect();
    pill_popover_card(
        "composer-shells-popover",
        IconName::Terminal,
        "SHELLS",
        String::new(),
        rows,
    )
}

/// The automations & webhooks popover: lists active/paused schedules and
/// webhook subscriptions for the session with pause/resume and delete actions.
/// Rows arrive pre-shaped: `(id, title, subtitle, paused, is_error)`.
pub fn automations_popover(
    rows_data: Vec<(String, String, String, bool, bool)>,
    on_toggle: StringAction,
    on_delete: StringAction,
) -> View {
    let rows = rows_data
        .into_iter()
        .enumerate()
        .map(|(index, (id, title, subtitle, paused, is_error))| {
            let toggle = on_toggle.clone();
            let delete = on_delete.clone();
            row()
                .id(format!("composer-automation-row-{index}"))
                .w_full()
                .min_w(0.)
                .items_center()
                .gap(8.)
                .rounded(6.)
                .px(6.)
                .py(6.)
                .hover(|style| style.bg(token("console.overlay")))
                .child(
                    row()
                        .text_color(if is_error {
                            danger()
                        } else if paused {
                            token("console.text_tertiary").into()
                        } else {
                            token("console.accent").into()
                        })
                        .child(app_icon(IconName::Calendar, 13.)),
                )
                .child(
                    column()
                        .grow()
                        .min_w(0.)
                        .child(
                            text(title)
                                .truncate()
                                .text_size(12.5)
                                .text_color(token("console.text")),
                        )
                        .child(
                            text(subtitle)
                                .truncate()
                                .text_size(10.5)
                                .text_color(token("console.text_tertiary")),
                        ),
                )
                .child(
                    row()
                        .id(format!("composer-automation-toggle-{index}"))
                        .w(24.)
                        .h(24.)
                        .shrink_0()
                        .rounded(12.)
                        .items_center()
                        .justify_center()
                        .bg(token("console.overlay"))
                        .hover(|style| style.bg(token("console.overlay_strong")))
                        .on_click({
                            let id = id.clone();
                            move || toggle(id.clone())
                        })
                        .text_color(token("console.text_secondary"))
                        .child(app_icon(
                            if paused {
                                IconName::Play
                            } else {
                                IconName::Pause
                            },
                            11.,
                        )),
                )
                .child(
                    row()
                        .id(format!("composer-automation-delete-{index}"))
                        .w(24.)
                        .h(24.)
                        .shrink_0()
                        .rounded(12.)
                        .items_center()
                        .justify_center()
                        .bg(tinted(danger_rgb(), 0.16))
                        .hover(|style| style.bg(tinted(danger_rgb(), 0.28)))
                        .on_click({
                            let id = id.clone();
                            move || delete(id.clone())
                        })
                        .text_color(danger())
                        .child(app_icon(IconName::Close, 11.)),
                )
        })
        .collect();
    pill_popover_card(
        "composer-automations-popover",
        IconName::Calendar,
        "AUTOMATIONS & WEBHOOKS",
        String::new(),
        rows,
    )
}

// ---------------------------------------------------------------------------
// composer_pills.rs
// ---------------------------------------------------------------------------

/// Every pill in the row, status and suggestion alike, is this tall so they
/// read as one set and match the 31px scroll controls.
const PILL_HEIGHT: f32 = 31.0;
/// A suggestion chip truncates at this width; hovering it floats an identical
/// chip over it that extends to the right in the GPUI original. The zgx port
/// has no per-node bounds observation to anchor that overlay, so the chip
/// keeps its collapsed width and a `title` tooltip carries the full text.
const SUGGESTION_COLLAPSED_WIDTH: f32 = 260.0;

/// Change totals the changed-files pill summarises.
#[derive(Clone, Copy, Debug, Default)]
pub struct ChangesSummary {
    pub files: usize,
    pub additions: usize,
    pub deletions: usize,
}

/// Follow-up prompts that fill the rest of the row and scroll sideways.
pub struct SuggestionsPill {
    pub items: Vec<String>,
    pub on_pick: StringAction,
    pub on_edit: StringAction,
}

/// The session's subagents.
pub struct SubagentsPill {
    pub running: bool,
    pub items: Vec<(String, bool)>,
}

/// One running detached shell in the shells popover.
pub struct ShellEntry {
    pub id: String,
    pub command: String,
}

/// The session's running shells and the stop action.
pub struct ShellsPill {
    pub shells: Vec<ShellEntry>,
    pub on_stop: StringAction,
}

/// The session's active automations and webhook subscriptions, shaped for the
/// popover: `(id, title, subtitle, paused, is_error)`.
pub struct AutomationsPill {
    pub automations: Vec<(String, String, String, bool, bool)>,
    pub on_toggle: StringAction,
    pub on_delete: StringAction,
}

/// The pills row, or `None` when the session has nothing to summarise. One
/// sideways scroller holds every pill, so a narrow pane scrolls instead of
/// cutting anything off. The GPUI version opened popovers through handles;
/// here each pill row gets an `on_click` the caller wires to its own overlay.
pub fn composer_pills(
    key: &str,
    subagents: Option<SubagentsPill>,
    shells: Option<ShellsPill>,
    automations: Option<AutomationsPill>,
    changes: Option<(ChangesSummary, Action)>,
    suggestions: Option<SuggestionsPill>,
) -> Option<View> {
    if subagents.is_none()
        && shells.is_none()
        && automations.is_none()
        && changes.is_none()
        && suggestions.is_none()
    {
        return None;
    }

    let mut pills = row()
        .id(format!("{key}-scroll"))
        .w_full()
        .items_center()
        .gap(8.)
        .overflow_x_visible();

    if let Some((summary, on_changes)) = changes {
        pills = pills.child(changes_pill(
            format!("{key}-changes"),
            summary,
            Some(on_changes),
        ));
    }

    if let Some(subagents) = subagents {
        pills = pills.child(pill(
            format!("{key}-subagents"),
            IconName::Bot,
            format!(
                "{} {}",
                subagents.items.len(),
                if subagents.items.len() == 1 {
                    "subagent"
                } else {
                    "subagents"
                }
            ),
            subagents.running,
            None,
        ));
    }
    if let Some(shells) = shells {
        let count = shells.shells.len();
        pills = pills.child(pill(
            format!("{key}-shells"),
            IconName::Terminal,
            format!("{count} {}", if count == 1 { "shell" } else { "shells" }),
            true,
            None,
        ));
    }

    if let Some(automations) = automations {
        let auto_count = automations.automations.len();
        let label = match auto_count {
            0 => "0 schedules".to_string(),
            1 => "1 schedule".to_string(),
            n => format!("{n} schedules"),
        };
        let active = automations
            .automations
            .iter()
            .any(|(_, _, _, paused, _)| !paused);
        pills = pills.child(pill(
            format!("{key}-automations"),
            IconName::Calendar,
            label,
            active,
            None,
        ));
    }

    if let Some(suggestions) = suggestions {
        let on_pick = suggestions.on_pick;
        pills = pills.children(
            suggestions
                .items
                .into_iter()
                .enumerate()
                .map(|(index, text)| {
                    suggestion_pill(format!("{key}-suggestion-{index}"), text, on_pick.clone())
                }),
        );
    }

    // Same vertical alignment as the transcript's jump / scroll-to-bottom
    // pill (31px tall, 10px up), centred on the transcript column; the
    // transcript's own pill floats bottom right, so pills keep a 96px
    // right inset to stay clear of it.
    Some(
        row()
            .id(format!("{key}-row"))
            .left(0.)
            .bottom(10.)
            .h(31.)
            .w_full()
            .px(20.)
            .items_center()
            .justify_center()
            .child(
                row()
                    .grow()
                    .max_w(768.)
                    .h(31.)
                    .items_center()
                    .pr(96.)
                    .overflow_hidden()
                    .child(pills),
            ),
    )
}

/// The changed-files pill: the compact `+N -N` totals. The file count is in
/// the tooltip. Clicking opens the changes review for the session. The GPUI
/// version painted a ring chart; the shared icon set has no ring primitive,
/// so the pill keeps the numeric totals.
fn changes_pill(id: String, summary: ChangesSummary, on_click: Option<Action>) -> View {
    let tooltip = format!(
        "{} file{} changed, +{} -{}",
        summary.files,
        if summary.files == 1 { "" } else { "s" },
        summary.additions,
        summary.deletions
    );
    let mut pill = row()
        .id(id)
        .shrink_0()
        .items_center()
        .gap(7.)
        .h(PILL_HEIGHT)
        .pl(9.)
        .pr(11.)
        .rounded(15.)
        .bg(token("console.raised"))
        .tooltip(tooltip);
    if let Some(on_click) = on_click {
        pill = pill
            .hover(|style| style.bg(token("console.overlay_strong")))
            .on_click(move || on_click());
    }
    if summary.additions > 0 {
        pill = pill.child(
            text(format!("+{}", summary.additions))
                .text_size(12.5)
                .font_weight(600)
                .text_color(token("console.success")),
        );
    }
    if summary.deletions > 0 {
        pill = pill.child(
            text(format!("-{}", summary.deletions))
                .text_size(12.5)
                .font_weight(600)
                .text_color(danger()),
        );
    }
    pill
}

fn pill(
    id: String,
    icon: IconName,
    label: String,
    running: bool,
    on_click: Option<Action>,
) -> View {
    let mut pill = row()
        .id(id)
        .shrink_0()
        .items_center()
        .gap(6.)
        .h(PILL_HEIGHT)
        .px(10.)
        .rounded(15.)
        .bg(token("console.raised"))
        .text_color(if running {
            token("console.accent")
        } else {
            token("console.text_tertiary")
        });
    if let Some(on_click) = on_click {
        pill = pill
            .hover(|style| style.bg(token("console.overlay_strong")))
            .on_click(move || on_click());
    }
    pill.child(app_icon(icon, 13.)).child(
        text(label)
            .text_size(12.)
            .font_weight(500)
            .text_color(token("console.text_secondary")),
    )
}

/// One follow-up chip: the pill shape of the status row, with an accent send
/// button so it reads as clickable rather than informational.
fn suggestion_pill(id: String, text_value: String, on_pick: StringAction) -> View {
    let picked = text_value.clone();
    row()
        .id(id)
        .shrink_0()
        .max_w(SUGGESTION_COLLAPSED_WIDTH)
        .items_center()
        .gap(7.)
        .h(PILL_HEIGHT)
        .pl(4.)
        .pr(10.)
        .rounded(15.)
        .bg(token("console.raised"))
        .hover(|style| style.bg(token("console.overlay_strong")))
        .on_click(move || on_pick(picked.clone()))
        .tooltip(text_value.clone())
        .child(
            row()
                .shrink_0()
                .w(20.)
                .h(20.)
                .rounded(10.)
                .bg(gauge())
                .items_center()
                .justify_center()
                .text_color(on_inverse())
                .child(app_icon(IconName::ArrowUp, 12.)),
        )
        .child(
            text(text_value)
                .min_w(0.)
                .text_size(12.)
                .font_weight(500)
                .truncate()
                .text_color(token("console.text_secondary")),
        )
}

// ---------------------------------------------------------------------------
// input/mod.rs — ComposerInput
// ---------------------------------------------------------------------------

/// Composer text field growth cap, matching the GPUI `COMPOSER_MAX_HEIGHT`.
pub const COMPOSER_MAX_HEIGHT: f32 = 132.;
/// Large pastes get staged as an attachment instead of spilling into the
/// field, matching the GPUI thresholds.
pub const LARGE_PASTE_MAX_LINES: usize = 25;
pub const LARGE_PASTE_MAX_BYTES: usize = 4 * 1024;

/// Whether a pasted text should stage as an attachment rather than land in
/// the field.
pub fn is_large_paste(text: &str) -> bool {
    text.len() > LARGE_PASTE_MAX_BYTES || text.lines().count() > LARGE_PASTE_MAX_LINES
}

/// Group digits with thin separators, e.g. 12345 → "12 345".
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push('\u{2009}');
        }
        out.push(digit);
    }
    out
}

/// Which surface the field renders as. The GPUI version styled a single
/// engine per mode; zgx maps `Single` to `text_input` and `Multiline` to
/// `text_area`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FieldMode {
    #[default]
    Single,
    Multiline,
}

/// Events the composer field emits. The GPUI version subscribed via entities;
/// zgx callers observe the `value` signal directly, so `Edited` is the only
/// event worth carrying.
#[derive(Clone, Debug)]
pub enum ComposerEvent {
    Edited,
    Submitted,
}

/// The composer text field. The GPUI original was a 2k-line custom editor
/// (cursor history, IME, boundaries, native menus); zgx ships an editor
/// widget with all of that, so this struct keeps the component's public shape
/// — value signal, placeholder, mode, and events — over `text_input` /
/// `text_area`.
pub struct ComposerInput {
    value: Signal<String>,
    placeholder: Signal<String>,
    focused: Signal<bool>,
    mode: FieldMode,
    padding_x: f32,
    on_event: Option<Box<dyn FnMut(ComposerEvent) + 'static>>,
}

impl ComposerInput {
    pub fn new(cx: &mut Context) -> Self {
        let on_event: Option<Box<dyn FnMut(ComposerEvent)>> = None;
        let value = cx.state(String::new());
        let placeholder = cx.state(String::new());
        let focused = cx.state(false);
        let on_event_cell = std::cell::RefCell::new(on_event);
        // Notify Edited whenever the text changes and a listener is attached.
        let watched = value.clone();
        cx.retain(cx.runtime().effect(move || {
            let _ = watched.get();
            if let Some(on_event) = on_event_cell.borrow_mut().as_mut() {
                on_event(ComposerEvent::Edited);
            }
        }));
        Self {
            value,
            placeholder,
            focused,
            mode: FieldMode::Multiline,
            padding_x: 12.,
            on_event: None,
        }
    }

    pub fn value(&self) -> Signal<String> {
        self.value.clone()
    }

    pub fn content(&self) -> String {
        self.value.get()
    }

    pub fn set_content(&self, content: String) {
        self.value.set(content);
    }

    pub fn clear(&self) {
        self.value.set(String::new());
    }

    pub fn is_empty(&self) -> bool {
        self.value.get().trim().is_empty()
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        self.placeholder.set(placeholder.into());
    }

    pub fn padding_x(mut self, padding: f32) -> Self {
        self.padding_x = padding;
        self
    }

    /// A one-line search field instead of the multiline composer.
    pub fn search_field(mut self) -> Self {
        self.mode = FieldMode::Single;
        self
    }

    /// Observe edits and submits.
    pub fn on_event(mut self, handler: impl FnMut(ComposerEvent) + 'static) -> Self {
        self.on_event = Some(Box::new(handler));
        self
    }

    pub fn is_visually_focused(&self) -> bool {
        self.focused.get()
    }

    pub fn view(&self) -> View {
        let value = self.value.clone();
        let focused = self.focused.clone();
        let field = match self.mode {
            FieldMode::Single => text_input("composer-input", value),
            FieldMode::Multiline => text_area("composer-input", value),
        };
        let placeholder = self.placeholder.clone();
        field
            .grow()
            .min_w(0.)
            .min_h(36.)
            .max_h(COMPOSER_MAX_HEIGHT)
            .px(self.padding_x)
            .py(2.)
            .text_size(13.)
            .text_color(token("console.text"))
            .placeholder_when(move || placeholder.get())
            .focusable(true)
            .on_click(move || {
                focused.set(true);
            })
    }
}

// ---------------------------------------------------------------------------
// autocomplete.rs
// ---------------------------------------------------------------------------

/// Parent key context declared by the composer while autocomplete is visible.
/// zgx has no action dispatch stack, so the popup's keyboard handling lives
/// with the composer shell; the constant stays for parity.
pub const AUTOCOMPLETE_CONTEXT: &str = "ComposerAutocomplete";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AutocompleteKind {
    Command,
    File,
    Chat,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AutocompleteTrigger {
    pub kind: AutocompleteKind,
    /// Byte range covering the trigger and query, such as `/plan` or `@src/`.
    pub range: std::ops::Range<usize>,
    /// Text after `/`, `@` or `$`.
    pub query: String,
}

#[derive(Clone, Debug)]
pub enum AutocompleteItem {
    Command(SlashCommandInfo),
    File(console_core::FileSearchResult),
    Chat(Box<console_core::SessionListItem>),
}

/// Comparable identity of an [`AutocompleteView`]'s content.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AutocompleteContentKey {
    pub count: usize,
    pub highlighted: usize,
    pub loading: bool,
    pub ids: u64,
}

impl AutocompleteItem {
    pub fn insert_text(&self) -> String {
        match self {
            Self::Command(command) => format!("/{} ", command.name),
            Self::File(file) => {
                // Backend sometimes returns absolute_path only; fall back so
                // click never inserts "@ ".
                let path = if file.relative_path.is_empty() {
                    file.absolute_path
                        .rsplit('/')
                        .next()
                        .unwrap_or(&file.absolute_path)
                } else {
                    &file.relative_path
                };
                format!("{} ", path)
            }
            Self::Chat(session) => {
                let slug = slugify_chat_title(&session.title);
                let slug = if slug.is_empty() {
                    session.id.as_str()
                } else {
                    slug.as_str()
                };
                format!("${slug} ")
            }
        }
    }
}

/// Detect the trigger immediately before the composer's caret. The GPUI port
/// delegated to `console_shared::composer::trigger`, which this crate does not
/// depend on; the same three rules are implemented here.
pub fn detect_trigger(value: &str, cursor: usize) -> Option<AutocompleteTrigger> {
    let cursor = cursor.min(value.len());
    let before = &value[..cursor];
    let start = before
        .char_indices()
        .rev()
        .find(|(_, ch)| *ch == ' ' || *ch == '\n')
        .map(|(i, _)| i + 1)
        .unwrap_or(0);
    let token = &before[start..];
    let (kind, marker) = match token.chars().next()? {
        '/' => (AutocompleteKind::Command, 1),
        '@' => (AutocompleteKind::File, 1),
        '$' => (AutocompleteKind::Chat, 1),
        _ => return None,
    };
    if token.contains(' ') {
        return None;
    }
    Some(AutocompleteTrigger {
        kind,
        range: start..cursor,
        query: token[marker..].to_string(),
    })
}

/// Chat-title slug shared with the server and mobile client. A `$` ref typed
/// from this slug resolves server-side against the chat's title.
pub fn slugify_chat_title(title: &str) -> String {
    title
        .to_lowercase()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

const MAX_AUTOCOMPLETE_ITEMS: usize = 80;

/// Filter the backend results for the active trigger, capped to
/// `MAX_AUTOCOMPLETE_ITEMS` exactly as the GPUI version.
pub fn filter_items(
    commands: &[SlashCommandInfo],
    files: &[console_core::FileSearchResult],
    chats: &[console_core::SessionListItem],
    trigger: &AutocompleteTrigger,
) -> Vec<AutocompleteItem> {
    let query = trigger.query.to_ascii_lowercase();
    match trigger.kind {
        AutocompleteKind::Command => {
            if query.is_empty() {
                return commands
                    .iter()
                    .take(MAX_AUTOCOMPLETE_ITEMS)
                    .cloned()
                    .map(AutocompleteItem::Command)
                    .collect();
            }
            let mut out = Vec::with_capacity(MAX_AUTOCOMPLETE_ITEMS.min(commands.len()));
            for command in commands {
                if command.name.to_ascii_lowercase().starts_with(&query)
                    || command.description.to_ascii_lowercase().contains(&query)
                {
                    out.push(AutocompleteItem::Command(command.clone()));
                    if out.len() >= MAX_AUTOCOMPLETE_ITEMS {
                        break;
                    }
                }
            }
            out
        }
        AutocompleteKind::Chat => {
            let mut scored: Vec<(u8, &console_core::SessionListItem)> = Vec::new();
            for session in chats {
                let slug = slugify_chat_title(&session.title);
                let title = session.title.to_lowercase();
                let id = session.id.to_lowercase();
                let score = if query.is_empty() {
                    Some(0)
                } else if slug.starts_with(&query) {
                    Some(3)
                } else if id.starts_with(&query) {
                    Some(2)
                } else if title.starts_with(&query) {
                    Some(1)
                } else if slug.contains(&query) || title.contains(&query) {
                    Some(0)
                } else {
                    None
                };
                if let Some(score) = score {
                    scored.push((score, session));
                    if scored.len() >= MAX_AUTOCOMPLETE_ITEMS {
                        break;
                    }
                }
            }
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
            scored
                .into_iter()
                .map(|(_, session)| AutocompleteItem::Chat(Box::new(session.clone())))
                .collect()
        }
        AutocompleteKind::File => files
            .iter()
            .filter(|f| query.is_empty() || f.relative_path.to_ascii_lowercase().contains(&query))
            .take(MAX_AUTOCOMPLETE_ITEMS)
            .cloned()
            .map(AutocompleteItem::File)
            .collect(),
    }
}

/// Which side of its anchor the popup unfolds toward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutocompletePlacement {
    /// Above the anchor's top edge: for a composer docked at the bottom of the
    /// window, where there is no room underneath.
    #[default]
    Above,
    /// Under the anchor's bottom edge, overlapping whatever sits below it.
    Below,
}

/// The popup view. Selection state and backend fetching remain in the shell so
/// the component can be reused by every pane without hidden session coupling.
pub struct AutocompleteView {
    items: Vec<AutocompleteItem>,
    highlighted: usize,
    loading: bool,
    placement: AutocompletePlacement,
    on_select: Option<Rc<dyn Fn(AutocompleteItem) + 'static>>,
}

impl AutocompleteView {
    pub fn new(items: Vec<AutocompleteItem>, highlighted: usize, loading: bool) -> Self {
        Self {
            items,
            highlighted,
            loading,
            placement: AutocompletePlacement::default(),
            on_select: None,
        }
    }

    /// Open under the anchor instead of above it.
    pub fn below(mut self) -> Self {
        self.placement = AutocompletePlacement::Below;
        self
    }

    pub fn placement(&self) -> AutocompletePlacement {
        self.placement
    }

    /// A cheap comparable identity for the popup's *content*, so an owner that
    /// stores it can skip an unchanged popup.
    pub fn content_key(&self) -> AutocompleteContentKey {
        let mut ids: u64 = 0;
        for item in &self.items {
            let id = match item {
                AutocompleteItem::Command(command) => &command.name,
                AutocompleteItem::File(file) => {
                    if file.relative_path.is_empty() {
                        &file.absolute_path
                    } else {
                        &file.relative_path
                    }
                }
                AutocompleteItem::Chat(session) => &session.id,
            };
            for byte in id.as_bytes() {
                ids = ids.wrapping_mul(31).wrapping_add(*byte as u64);
            }
        }
        AutocompleteContentKey {
            count: self.items.len(),
            highlighted: self.highlighted,
            loading: self.loading,
            ids,
        }
    }

    pub fn on_select(mut self, handler: impl Fn(AutocompleteItem) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// The popup itself. The GPUI version anchored it to the previous frame's
    /// composer bounds via a canvas probe; zgx renders it as a sibling above
    /// (or below) the composer, which the caller orders in its own layout.
    pub fn view(self) -> View {
        let mut popup = column()
            .id("composer-autocomplete")
            .grow()
            .min_w(0.)
            .max_h(220.)
            .rounded(10.)
            .border(1.)
            .border_color(token("console.border"))
            .bg(token("console.raised"))
            .overflow_y_visible()
            .p(4.)
            .gap(2.);

        if self.loading && self.items.is_empty() {
            popup = popup.child(
                row()
                    .h(30.)
                    .px(8.)
                    .items_center()
                    .text_size(11.5)
                    .text_color(token("console.text_tertiary"))
                    .child(text("Searching…")),
            );
        }

        for (index, item) in self.items.into_iter().enumerate() {
            let selected = index == self.highlighted;
            let on_select = self.on_select.clone();
            popup = popup.child(autocomplete_row(index, item, selected, on_select));
        }
        popup
    }
}

fn autocomplete_row(
    index: usize,
    item: AutocompleteItem,
    selected: bool,
    on_select: Option<Rc<dyn Fn(AutocompleteItem) + 'static>>,
) -> View {
    let text_color = if selected {
        token("console.text")
    } else {
        token("console.text_secondary")
    };
    let mut entry_row = row()
        .id(format!("composer-autocomplete-{index}"))
        .min_h(28.)
        .px(8.)
        .py(4.)
        .rounded(6.)
        .items_center()
        .gap(8.)
        .text_color(text_color.clone());
    if selected {
        entry_row = entry_row.bg(token("console.overlay_strong"));
    } else {
        entry_row = entry_row.hover(|style| style.bg(token("console.overlay")));
    }
    if let Some(on_select) = on_select {
        let clicked = item.clone();
        entry_row = entry_row.on_click(move || on_select(clicked.clone()));
    }
    match item {
        AutocompleteItem::Command(command) => entry_row
            .child(
                text("/")
                    .shrink_0()
                    .text_size(13.)
                    .text_color(token("console.text_tertiary")),
            )
            .child(
                text(command.name)
                    .shrink_0()
                    .text_size(12.5)
                    .font_weight(600)
                    .text_color(text_color),
            )
            .when(!command.description.is_empty(), |el| {
                el.child(
                    text(command.description)
                        .grow()
                        .min_w(0.)
                        .truncate()
                        .text_size(12.)
                        .text_color(token("console.text_tertiary")),
                )
            }),
        AutocompleteItem::Chat(session) => entry_row
            .child(
                row()
                    .text_color(token("console.text_tertiary"))
                    .child(app_icon(IconName::ChatRoundLine, 13.)),
            )
            .child(
                text(session.title)
                    .grow()
                    .min_w(0.)
                    .truncate()
                    .text_size(12.5)
                    .font_weight(600)
                    .text_color(text_color),
            ),
        AutocompleteItem::File(file) => entry_row
            .child(
                row()
                    .text_color(token("console.text_tertiary"))
                    .child(app_icon(
                        if file.is_dir {
                            IconName::Folder
                        } else {
                            IconName::File
                        },
                        13.,
                    )),
            )
            .child(
                text(file.relative_path)
                    .grow()
                    .min_w(0.)
                    .truncate()
                    .text_size(12.5)
                    .text_color(text_color),
            ),
    }
}

// ---------------------------------------------------------------------------
// composer_view.rs
// ---------------------------------------------------------------------------

/// A staged file comment shown as a chip above the composer's text field.
#[derive(Clone)]
pub struct ComposerComment {
    pub id: u64,
    pub path: String,
    pub label: String,
    pub on_edit: Action,
    pub on_remove: Action,
}

impl ComposerComment {
    pub fn new(
        id: u64,
        path: impl Into<String>,
        label: impl Into<String>,
        on_edit: impl Fn() + 'static,
        on_remove: impl Fn() + 'static,
    ) -> Self {
        Self {
            id,
            path: path.into(),
            label: label.into(),
            on_edit: Rc::new(on_edit),
            on_remove: Rc::new(on_remove),
        }
    }
}

/// A staged browser element annotation shown as a chip above the composer.
/// Label is `Component • file:line`; tooltip carries the user comment.
#[derive(Clone)]
pub struct ComposerAnnotation {
    pub id: String,
    pub label: String,
    pub tooltip: String,
    pub on_remove: Action,
}

impl ComposerAnnotation {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        tooltip: impl Into<String>,
        on_remove: impl Fn() + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            tooltip: tooltip.into(),
            on_remove: Rc::new(on_remove),
        }
    }
}

/// The composer run state the backend-facing shell drives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComposerRunState {
    #[default]
    Ready,
    Preparing,
    Running,
}

impl ComposerRunState {
    pub fn is_running(self) -> bool {
        matches!(self, Self::Preparing | Self::Running)
    }
}

/// Plan mode reads as faint accent stripes laid over a composer card. The GPUI
/// version painted a diagonal slash pattern; zgx has no pattern fill, so a
/// translucent accent wash stands in.
pub fn plan_mode_stripes() -> View {
    div().grow().bg(tinted(rgb(0x3B82F6), 0.12))
}

/// Waku-shaped prompt composer with callbacks at every backend seam. The
/// parent owns the model picker and thinking menus; this renders the card,
/// the staged chips, the attachment row, and the send/abort controls.
pub struct ComposerView {
    pub composer_input: Rc<ComposerInput>,
    pub run_state: ComposerRunState,
    pub model_label: String,
    pub model_menu_open: Signal<bool>,
    pub model_menu: Option<View>,
    pub thinking_label: Option<String>,
    pub thinking_menu: Option<View>,
    pub attachments: Vec<ImageAttachment>,
    pub comments: Vec<ComposerComment>,
    pub annotations: Vec<ComposerAnnotation>,
    /// A floating overlay (file/diff tabs) rather than the docked chat footer.
    pub floating: bool,
    pub has_queued_prompt: bool,
    pub mic_state: MicState,
    /// Failure text for the dictation flow, shown next to the button.
    pub mic_error: Option<String>,
    pub on_send: Action,
    pub on_queue: Action,
    pub on_abort: Action,
    pub on_pick_image: Action,
    pub on_mic_click: Option<Action>,
    pub on_remove_attachment: Rc<dyn Fn(usize) + 'static>,
    pub on_preview_attachment: Rc<dyn Fn(usize) + 'static>,
    pub on_remove_annotation: Rc<dyn Fn(usize) + 'static>,
    pub autocomplete: Option<AutocompleteView>,
}

impl ComposerView {
    pub fn new(
        cx: &mut Context,
        composer_input: Rc<ComposerInput>,
        on_send: Action,
        on_abort: Action,
        on_pick_image: Action,
    ) -> Self {
        Self {
            composer_input,
            run_state: ComposerRunState::Ready,
            model_label: "Select Model".into(),
            model_menu_open: cx.state(false),
            model_menu: None,
            thinking_label: None,
            thinking_menu: None,
            attachments: Vec::new(),
            comments: Vec::new(),
            annotations: Vec::new(),
            floating: false,
            has_queued_prompt: false,
            mic_state: MicState::default(),
            mic_error: None,
            on_queue: on_send.clone(),
            on_send,
            on_abort,
            on_pick_image,
            on_mic_click: None,
            on_remove_attachment: Rc::new(|_| {}),
            on_preview_attachment: Rc::new(|_| {}),
            on_remove_annotation: Rc::new(|_| {}),
            autocomplete: None,
        }
    }

    pub fn run_state(mut self, state: ComposerRunState) -> Self {
        self.run_state = state;
        self
    }

    /// Compatibility builder for the existing app shell.
    pub fn running(self, running: bool) -> Self {
        self.run_state(if running {
            ComposerRunState::Running
        } else {
            ComposerRunState::Ready
        })
    }

    pub fn model_menu(mut self, label: String, open: Signal<bool>, menu: Option<View>) -> Self {
        self.model_label = label;
        self.model_menu_open = open;
        self.model_menu = menu;
        self
    }

    pub fn thinking_menu(mut self, label: Option<String>, menu: Option<View>) -> Self {
        self.thinking_label = label;
        self.thinking_menu = menu;
        self
    }

    pub fn attachments(mut self, attachments: Vec<ImageAttachment>) -> Self {
        self.attachments = attachments;
        self
    }

    pub fn comments(mut self, comments: Vec<ComposerComment>) -> Self {
        self.comments = comments;
        self
    }

    pub fn annotations(mut self, annotations: Vec<ComposerAnnotation>) -> Self {
        self.annotations = annotations;
        self
    }

    pub fn floating(mut self, floating: bool) -> Self {
        self.floating = floating;
        self
    }

    pub fn has_queued_prompt(mut self, queued: bool) -> Self {
        self.has_queued_prompt = queued;
        self
    }

    pub fn mic(mut self, state: MicState, error: Option<String>, on_click: Option<Action>) -> Self {
        self.mic_state = state;
        self.mic_error = error;
        self.on_mic_click = on_click;
        self
    }

    pub fn autocomplete(mut self, view: Option<AutocompleteView>) -> Self {
        self.autocomplete = view;
        self
    }

    fn render_comments(comments: &[ComposerComment]) -> View {
        row()
            .w_full()
            .min_w(0.)
            .flex_wrap()
            .items_center()
            .gap(6.)
            .px(12.)
            .pb(7.)
            .children(comments.iter().map(|comment| {
                let edit = comment.on_edit.clone();
                let remove = comment.on_remove.clone();
                let chip_path = comment.path.clone();
                let chip_label = comment.label.clone();
                row()
                    .id(format!("composer-comment-{}", comment.id))
                    .w_full()
                    .min_w(0.)
                    .items_center()
                    .gap(1.)
                    .tooltip(chip_label.clone())
                    .child(
                        row()
                            .id(format!("edit-comment-{}", comment.id))
                            .grow()
                            .min_w(0.)
                            .on_click(move || edit())
                            .child(file_mention_chip(&chip_path, chip_label)),
                    )
                    .child(
                        row()
                            .id(format!("remove-comment-{}", comment.id))
                            .shrink_0()
                            .w(16.)
                            .h(16.)
                            .rounded(8.)
                            .items_center()
                            .justify_center()
                            .hover(|style| style.bg(token("console.overlay_strong")))
                            .on_click(move || remove())
                            .text_color(token("console.text_tertiary"))
                            .child(app_icon(IconName::X, 9.)),
                    )
            }))
    }

    fn render_annotations(
        annotations: &[ComposerAnnotation],
        on_remove: Rc<dyn Fn(usize)>,
    ) -> View {
        row()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap(6.)
            .px(12.)
            .pb(7.)
            .children(annotations.iter().enumerate().map(|(index, ann)| {
                let label = ann.label.clone();
                let tooltip = ann.tooltip.clone();
                let remove = on_remove.clone();
                let id = ann.id.clone();
                row()
                    .id(format!("composer-annotation-{id}"))
                    .shrink_0()
                    .max_w(260.)
                    .items_center()
                    .gap(4.)
                    .px(8.)
                    .py(3.)
                    .rounded(12.)
                    .border(1.)
                    .border_color(token("console.border"))
                    .bg(token("console.overlay"))
                    .tooltip(tooltip)
                    .child(
                        text(label)
                            .grow()
                            .min_w(0.)
                            .truncate()
                            .text_size(11.5)
                            .text_color(token("console.text_secondary")),
                    )
                    .child(
                        row()
                            .id(format!("remove-annotation-{id}"))
                            .w(16.)
                            .h(16.)
                            .rounded(8.)
                            .items_center()
                            .justify_center()
                            .hover(|style| style.bg(token("console.overlay_strong")))
                            .on_click(move || remove(index))
                            .text_color(token("console.text_tertiary"))
                            .child(app_icon(IconName::X, 9.)),
                    )
            }))
    }

    /// The composer card, or the compact one-line bar over a file or diff when
    /// the card is unfocused and empty.
    pub fn view(&self) -> View {
        let run_state = self.run_state;
        let is_running = run_state.is_running();
        let focused = self.composer_input.is_visually_focused();
        let has_draft = !self.composer_input.is_empty()
            || !self.attachments.is_empty()
            || !self.comments.is_empty()
            || !self.annotations.is_empty();
        let floating = self.floating;
        let autocomplete_open = self.autocomplete.is_some();

        if floating
            && !focused
            && !has_draft
            && !autocomplete_open
            && matches!(run_state, ComposerRunState::Ready)
        {
            let placeholder = self.composer_input.content();
            let placeholder = if placeholder.is_empty() {
                "Ask anything".to_string()
            } else {
                String::new()
            };
            return column()
                .id("composer-wrapper")
                .w_full()
                .px(24.)
                .pt(12.)
                .pb(18.)
                .items_center()
                .child(
                    row()
                        .id("composer-compact")
                        .w_full()
                        .max_w(768.)
                        .h(48.)
                        .px(14.)
                        .rounded(13.)
                        .bg(token("console.surface"))
                        .border(1.)
                        .border_color(token("console.border"))
                        .items_center()
                        .gap(10.)
                        .child(
                            text(placeholder)
                                .grow()
                                .text_size(14.)
                                .text_color(token("console.text_ghost")),
                        )
                        .child(
                            text("\u{2318}L to focus")
                                .text_size(11.5)
                                .text_color(token("console.text_ghost")),
                        )
                        .child(
                            row()
                                .w(26.)
                                .h(26.)
                                .rounded(13.)
                                .items_center()
                                .justify_center()
                                .bg(token("console.overlay_strong"))
                                .text_color(token("console.text_ghost"))
                                .child(app_icon(IconName::ArrowUp, 15.)),
                        ),
                );
        }

        let plan_mode = false;
        let mut card = column()
            .id("composer-box")
            .w_full()
            .rounded(13.)
            .bg(token("console.surface"))
            .border(1.)
            .border_color({
                let border: Themed<Color> = if is_running {
                    tinted(rgb(0x3B82F6), 0.32)
                } else if focused {
                    rgb(0x3B82F6).into()
                } else {
                    token("console.border").into()
                };
                border
            })
            .overflow_hidden()
            .py(10.);
        if plan_mode {
            card = card.child(plan_mode_stripes());
        }
        if !self.comments.is_empty() {
            card = card.child(Self::render_comments(&self.comments));
        }
        if !self.annotations.is_empty() {
            card = card.child(Self::render_annotations(
                &self.annotations,
                self.on_remove_annotation.clone(),
            ));
        }
        card = card.child(
            row()
                .w_full()
                .min_h(36.)
                .max_h(COMPOSER_MAX_HEIGHT)
                .px(12.)
                .pt(2.)
                .pb(2.)
                .child(self.composer_input.view()),
        );
        card = card.child(self.render_action_row(run_state, has_draft));

        let mut wrapper = column()
            .id("composer-wrapper")
            .w_full()
            .px(if floating { 24. } else { 20. })
            .pt(if floating { 12. } else { 4. })
            .pb(if floating { 18. } else { 9. })
            .items_center()
            .child(column().w_full().max_w(768.).child(card));
        if let Some(autocomplete) = &self.autocomplete {
            wrapper = wrapper.child(autocomplete.clone_view());
        }
        wrapper
    }

    fn render_action_row(&self, run_state: ComposerRunState, has_draft: bool) -> View {
        let on_pick = self.on_pick_image.clone();
        let mut controls = row()
            .mt(8.)
            .px(10.)
            .items_center()
            .gap(4.)
            .text_size(11.5)
            .child(
                row()
                    .id("btn-attach")
                    .p(5.)
                    .rounded(6.)
                    .hover(|style| style.bg(token("console.overlay")))
                    .on_click(move || on_pick())
                    .text_color(token("console.text_tertiary"))
                    .child(app_icon(IconName::Plus, 13.)),
            )
            .child(
                row()
                    .id("model-picker-chip")
                    .h(24.)
                    .px(8.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(token("console.border"))
                    .items_center()
                    .gap(6.)
                    .text_size(11.5)
                    .text_color(token("console.text"))
                    .child(text(self.model_label.clone()).min_w(0.).truncate())
                    .child(app_icon(IconName::ChevronDown, 11.)),
            );
        if let Some(label) = &self.thinking_label {
            controls = controls.child(
                row()
                    .id("thinking-level-chip")
                    .h(24.)
                    .px(8.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(token("console.border"))
                    .items_center()
                    .gap(6.)
                    .text_size(11.5)
                    .text_color(token("console.text"))
                    .child(text(label.clone()).min_w(0.).truncate())
                    .child(app_icon(IconName::ChevronDown, 11.)),
            );
        }
        controls = controls.child(div().grow());
        controls = controls.child(mic_button("btn", self.mic_state, self.on_mic_click.clone()));
        if let Some(error) = &self.mic_error {
            controls = controls.child(text(error.clone()).text_size(11.5).text_color(danger()));
        }
        controls = controls.child(match run_state {
            ComposerRunState::Preparing => row()
                .id("btn-composer-preparing")
                .w(26.)
                .h(26.)
                .rounded(13.)
                .items_center()
                .justify_center()
                .bg(token("console.overlay_strong"))
                .text_color(token("console.text_secondary"))
                .child(app_icon(IconName::LoaderCircle, 14.)),
            ComposerRunState::Running => {
                let on_abort = self.on_abort.clone();
                let on_queue = self.on_queue.clone();
                let mut actions = row()
                    .id("composer-running-actions")
                    .items_center()
                    .gap(6.)
                    .child(
                        row()
                            .id("btn-abort-prompt")
                            .w(26.)
                            .h(26.)
                            .rounded(13.)
                            .items_center()
                            .justify_center()
                            .bg(token("console.overlay_strong"))
                            .hover(|style| style.bg(tinted(danger_rgb(), 0.24)))
                            .on_click(move || on_abort())
                            .text_color(token("console.text"))
                            .child(app_icon(IconName::Stop, 16.)),
                    );
                if has_draft {
                    actions = actions.child(
                        row()
                            .id("btn-queue-follow-up")
                            .w(26.)
                            .h(26.)
                            .rounded(13.)
                            .items_center()
                            .justify_center()
                            .bg(inverse())
                            .hover(|style| style.opacity(0.9))
                            .on_click(move || on_queue())
                            .text_color(on_inverse())
                            .child(app_icon(IconName::ArrowUp, 15.)),
                    );
                }
                actions
            }
            ComposerRunState::Ready => {
                let on_send = self.on_send.clone();
                let mut send = row()
                    .id("btn-send-prompt")
                    .w(26.)
                    .h(26.)
                    .rounded(13.)
                    .items_center()
                    .justify_center()
                    .bg(if has_draft {
                        inverse()
                    } else {
                        token("console.overlay_strong").into()
                    })
                    .text_color(if has_draft {
                        on_inverse()
                    } else {
                        token("console.text_ghost").into()
                    })
                    .child(app_icon(IconName::ArrowUp, 15.));
                if has_draft {
                    send = send
                        .hover(|style| style.opacity(0.9))
                        .on_click(move || on_send());
                }
                send
            }
        });
        controls
    }
}

impl AutocompleteView {
    /// `AutocompleteView` is consumed by `view` in the GPUI original; the zgx
    /// port keeps it clonable so an owner can hand a copy to the view.
    fn clone_view(&self) -> View {
        Self {
            items: self.items.clone(),
            highlighted: self.highlighted,
            loading: self.loading,
            placement: self.placement,
            on_select: None,
        }
        .view()
    }
}

// ---------------------------------------------------------------------------
// palette.rs
// ---------------------------------------------------------------------------

/// An interactive breadcrumb pill displayed above the search input or results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteBreadcrumb {
    pub label: String,
    pub path: Option<String>,
    pub icon: Option<IconName>,
}

impl PaletteBreadcrumb {
    pub fn new(label: impl Into<String>, path: Option<String>) -> Self {
        Self {
            label: label.into(),
            path,
            icon: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// How a palette row draws its leading icon. The GPUI `Image` and provider
/// variants map to the shared icon helpers.
#[derive(Clone)]
pub enum PaletteIcon {
    /// Monochrome app icon (commands, folders, generic actions).
    App(IconName),
    /// File-type icon resolved from a filename or path.
    FileType(String),
    /// Provider brand mark, keyed by provider id.
    Provider(String),
}

/// One palette row: a stable id, display label, and the action to run on Enter.
#[derive(Clone)]
pub struct PaletteEntry {
    pub id: String,
    pub label: String,
    pub icon: Option<PaletteIcon>,
    /// When true the modal stays open after this entry is confirmed.
    pub keep_open: bool,
    /// Optional path shown as a trailing chevron. Clicking the chevron drills
    /// into that path without confirming the row.
    pub drill_path: Option<String>,
    /// Heading the row is listed under.
    pub section: Option<String>,
    /// Muted text on the row's right edge, such as a last-modified time.
    pub detail: Option<String>,
    /// Keyboard shortcut shown on the row's right edge.
    pub shortcut: Option<String>,
    /// Muted text right after the label, such as a file's directory.
    pub subtitle: Option<String>,
    /// Hidden search keywords matched against the query but never painted.
    pub keywords: Vec<String>,
    pub handler: Action,
}

/// Signal state compares old and new on every set; handlers compare by `Rc`
/// pointer, since closures have no value equality.
impl PartialEq for PaletteEntry {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.label == other.label
            && self.keep_open == other.keep_open
            && self.drill_path == other.drill_path
            && self.section == other.section
            && self.detail == other.detail
            && self.shortcut == other.shortcut
            && self.subtitle == other.subtitle
            && self.keywords == other.keywords
            && Rc::ptr_eq(&self.handler, &other.handler)
    }
}

impl PaletteEntry {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        handler: impl Fn() + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            keep_open: false,
            drill_path: None,
            section: None,
            detail: None,
            shortcut: None,
            subtitle: None,
            keywords: Vec::new(),
            handler: Rc::new(handler),
        }
    }

    pub fn keywords<I: IntoIterator<Item = S>, S: Into<String>>(mut self, keywords: I) -> Self {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(PaletteIcon::App(icon));
        self
    }

    pub fn file_icon(mut self, path: impl Into<String>) -> Self {
        self.icon = Some(PaletteIcon::FileType(path.into()));
        self
    }

    pub fn provider_icon(mut self, provider: impl Into<String>) -> Self {
        self.icon = Some(PaletteIcon::Provider(provider.into()));
        self
    }

    pub fn keep_open(mut self, keep_open: bool) -> Self {
        self.keep_open = keep_open;
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }
}

/// In-order-letter or substring match rank. `None` means no match.
fn match_rank(text: &str, query: &str) -> Option<u32> {
    let text = text.to_lowercase();
    if text.starts_with(query) {
        return Some(0);
    }
    if let Some(pos) = text.find(query) {
        return Some(1 + pos as u32);
    }
    let mut letters = text.chars();
    if query.chars().all(|q| letters.any(|c| c == q)) {
        return Some(10_000);
    }
    None
}

enum PaletteRow {
    Heading(String),
    Item { entry: usize, visible: usize },
}

struct PaletteLayout {
    rows: Vec<PaletteRow>,
    visible: Vec<usize>,
    row_of_visible: Vec<usize>,
    sections: Vec<String>,
}

/// Group entries into section headings and compute the filtered, ranked order.
fn compute_palette_layout(
    entries: &[PaletteEntry],
    query: &str,
    filterable: bool,
    tab: Option<&String>,
) -> PaletteLayout {
    let mut sections: Vec<String> = Vec::new();
    for entry in entries {
        if let Some(section) = &entry.section
            && !sections.contains(section)
        {
            sections.push(section.clone());
        }
    }

    let query = query.trim().to_lowercase();
    let filtering = filterable && !query.is_empty();
    let mut candidates: Vec<(usize, u32)> = Vec::new();
    for (ix, entry) in entries.iter().enumerate() {
        if tab.is_some_and(|tab| entry.section.as_ref() != Some(tab)) {
            continue;
        }
        let rank = if filtering {
            match match_rank(&entry.label, &query)
                .or_else(|| {
                    entry
                        .subtitle
                        .as_ref()
                        .and_then(|subtitle| match_rank(subtitle, &query))
                        .map(|rank| rank + 20_000)
                })
                .or_else(|| {
                    entry
                        .keywords
                        .iter()
                        .filter_map(|kw| match_rank(kw, &query))
                        .min()
                        .map(|rank| rank + 40_000)
                }) {
                Some(rank) => rank,
                None => continue,
            }
        } else {
            0
        };
        candidates.push((ix, rank));
    }
    if filtering {
        candidates.sort_by_key(|&(_, rank)| rank);
    }

    let mut layout = PaletteLayout {
        rows: Vec::new(),
        visible: Vec::new(),
        row_of_visible: Vec::new(),
        sections: Vec::new(),
    };
    for &(ix, _) in candidates
        .iter()
        .filter(|&&(ix, _)| entries[ix].section.is_none())
    {
        let visible = layout.visible.len();
        layout.row_of_visible.push(layout.rows.len());
        layout.visible.push(ix);
        layout.rows.push(PaletteRow::Item { entry: ix, visible });
    }
    for section in &sections {
        let mut heading_pending = true;
        for &(ix, _) in candidates
            .iter()
            .filter(|&&(ix, _)| entries[ix].section.as_ref() == Some(section))
        {
            if heading_pending {
                layout.rows.push(PaletteRow::Heading(section.clone()));
                heading_pending = false;
            }
            let visible = layout.visible.len();
            layout.row_of_visible.push(layout.rows.len());
            layout.visible.push(ix);
            layout.rows.push(PaletteRow::Item { entry: ix, visible });
        }
    }
    layout.sections = sections;
    layout
}

fn palette_leading_icon(entry: &PaletteEntry) -> View {
    match &entry.icon {
        Some(PaletteIcon::App(name)) => row()
            .text_color(token("console.text_secondary"))
            .child(app_icon(*name, 16.)),
        Some(PaletteIcon::FileType(path)) => row().child(app_icon(file_icon_for(path), 16.)),
        Some(PaletteIcon::Provider(provider)) => {
            row().child(crate::icons::provider_app_icon(provider, 16.))
        }
        None => div().w(16.).h(16.),
    }
}

/// One entry row: icon, label, optional subtitle, then the trailing detail,
/// shortcut, drill chevron and — on the selected row — the Enter hint.
fn palette_entry_row(
    entry: &PaletteEntry,
    index: usize,
    selected: bool,
    on_drill: Option<StringAction>,
    on_confirm: Action,
) -> View {
    let has_subtitle = entry.subtitle.is_some();
    let mut entry_row = row()
        .id(format!("palette-row-{index}"))
        .w_full()
        .shrink_0()
        .h(32.)
        .px(10.)
        .rounded(7.)
        .items_center()
        .gap(10.)
        .text_color(token("console.text"));
    if selected {
        entry_row = entry_row.bg(token("console.overlay_strong"));
    } else {
        entry_row = entry_row.hover(|style| style.bg(token("console.overlay")));
    }
    entry_row = entry_row
        .on_click(move || on_confirm())
        .child(
            row()
                .shrink_0()
                .w(18.)
                .h(18.)
                .items_center()
                .justify_center()
                .child(palette_leading_icon(entry)),
        )
        .child(
            text(entry.label.clone())
                .min_w(0.)
                .truncate()
                .text_size(13.)
                .text_color(token("console.text"))
                .when(!has_subtitle, |label| label.grow())
                .when(has_subtitle, |label| label.shrink_0().max_w(280.)),
        );
    if let Some(subtitle) = &entry.subtitle {
        entry_row = entry_row.child(
            text(subtitle.clone())
                .grow()
                .min_w(0.)
                .truncate()
                .text_size(12.)
                .text_color(token("console.text_ghost")),
        );
    }
    if let Some(detail) = &entry.detail {
        entry_row = entry_row.child(
            text(detail.clone())
                .shrink_0()
                .text_size(12.)
                .text_color(token("console.text_ghost")),
        );
    }
    if let Some(shortcut) = &entry.shortcut {
        entry_row = entry_row.child(
            text(shortcut.clone())
                .shrink_0()
                .text_size(12.)
                .text_color(token("console.text_ghost")),
        );
    }
    if let Some(drill_path) = entry.drill_path.clone() {
        let on_drill = on_drill.clone();
        entry_row = entry_row.child(
            row()
                .id(format!("palette-drill-{index}"))
                .shrink_0()
                .w(24.)
                .h(24.)
                .items_center()
                .justify_center()
                .rounded(6.)
                .hover(|style| style.bg(token("console.raised")))
                .on_click(move || {
                    if let Some(on_drill) = &on_drill {
                        on_drill(drill_path.clone());
                    }
                })
                .text_color(token("console.text_tertiary"))
                .child(app_icon(IconName::ChevronRight, 14.)),
        );
    }
    if selected {
        entry_row = entry_row.child(
            row()
                .shrink_0()
                .text_color(token("console.text_tertiary"))
                .child(app_icon(IconName::Return, 14.)),
        );
    }
    entry_row
}

/// The shared command palette modal shell. Renders nothing while closed. The
/// owning wrapper supplies entries via [`CommandPaletteModal::set_entries`]
/// and, for search-driven modes, a query handler via
/// [`CommandPaletteModal::set_query_handler`]. Keyboard bindings are handled
/// by the shell (zgx has no action dispatch), so the modal exposes
/// [`CommandPaletteModal::move_selection`], `confirm`, and `cancel`.
#[derive(Clone)]
pub struct CommandPaletteModal {
    open: Signal<bool>,
    query: Signal<String>,
    entries: Signal<Vec<PaletteEntry>>,
    selected: Signal<usize>,
    placeholder: Signal<String>,
    filterable: Signal<bool>,
    tab: Signal<Option<String>>,
    show_tabs: Signal<bool>,
    breadcrumbs: Signal<Vec<PaletteBreadcrumb>>,
    select_action: Signal<bool>,
    section_placeholders: Signal<HashMap<String, String>>,
    query_handler: Signal<Option<Rc<dyn Fn(String)>>>,
    browse_callback: Signal<Option<StringAction>>,
    on_closed: Option<Action>,
}

impl CommandPaletteModal {
    pub fn new(cx: &mut Context) -> Self {
        Self {
            open: cx.state(false),
            query: cx.state(String::new()),
            entries: cx.state(Vec::new()),
            selected: cx.state(0),
            placeholder: cx.state(String::new()),
            filterable: cx.state(true),
            tab: cx.state(None),
            show_tabs: cx.state(true),
            breadcrumbs: cx.state(Vec::new()),
            select_action: cx.state(false),
            section_placeholders: cx.state(HashMap::new()),
            query_handler: cx.state(None),
            browse_callback: cx.state(None),
            on_closed: None,
        }
    }

    pub fn reset_state(&self) {
        self.query.set(String::new());
        self.selected.set(0);
        self.tab.set(None);
        self.breadcrumbs.set(Vec::new());
        self.select_action.set(false);
        self.filterable.set(true);
        self.entries.mutate(|slot| {
            *slot = Vec::new();
            true
        });
    }

    pub fn set_navigation_crumbs(&self, crumbs: Vec<PaletteBreadcrumb>) {
        self.breadcrumbs.set(crumbs);
    }

    /// Whether the next Enter runs the selected entry's alternate action.
    pub fn set_select_action_callback(&self, enabled: bool) {
        self.select_action.set(enabled);
    }

    pub fn set_show_tabs(&self, show_tabs: bool) {
        self.show_tabs.set(show_tabs);
    }

    pub fn set_section_placeholders(&self, placeholders: HashMap<String, String>) {
        self.section_placeholders.set(placeholders);
    }

    pub fn clear_query(&self) {
        self.query.set(String::new());
    }

    pub fn set_entries(&self, entries: Vec<PaletteEntry>) {
        self.entries.mutate(|slot| {
            *slot = entries;
            true
        });
        self.selected.set(0);
    }

    pub fn set_placeholder(&self, placeholder: impl Into<String>) {
        self.placeholder.set(placeholder.into());
    }

    pub fn set_filterable(&self, filterable: bool) {
        self.filterable.set(filterable);
    }

    pub fn set_query_handler(&self, handler: impl Fn(String) + 'static) {
        self.query_handler.mutate(|slot| {
            *slot = Some(Rc::new(handler));
            true
        });
    }

    pub fn set_browse_callback(&self, callback: StringAction) {
        self.browse_callback.mutate(|slot| {
            *slot = Some(callback);
            true
        });
    }

    pub fn show(&self) {
        self.open.set(true);
    }

    pub fn hide(&self) {
        self.open.set(false);
    }

    pub fn toggle(&self) {
        self.open.set(!self.open.get());
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Move the highlight by `delta` visible rows, wrapping at both ends.
    pub fn move_selection(&self, delta: isize) {
        let layout = compute_palette_layout(
            &self.entries.get(),
            &self.query.get(),
            self.filterable.get(),
            self.tab.get().as_ref(),
        );
        let count = layout.visible.len();
        if count == 0 {
            return;
        }
        let current = self.selected.get().min(count - 1) as isize;
        let next = (current + delta).rem_euclid(count as isize) as usize;
        self.selected.set(next);
    }

    /// Run the selected entry. Navigation rows (`keep_open`) stay open.
    pub fn confirm(&self) {
        let layout = compute_palette_layout(
            &self.entries.get(),
            &self.query.get(),
            self.filterable.get(),
            self.tab.get().as_ref(),
        );
        let index = self.selected.get();
        let Some(entry_ix) = layout.visible.get(index).copied() else {
            return;
        };
        let entry = self.entries.get()[entry_ix].clone();
        (entry.handler)();
        if !entry.keep_open {
            self.hide();
        }
    }

    /// Escape closes the palette.
    pub fn cancel(&self) {
        self.hide();
    }

    /// A self-contained confirm callback for row click handlers.
    fn confirm_action(&self) -> Action {
        let modal = self.clone();
        Rc::new(move || modal.confirm())
    }

    /// Cycle the section tab bar.
    pub fn next_tab(&self) {
        let sections = compute_palette_layout(
            &self.entries.get(),
            &self.query.get(),
            self.filterable.get(),
            None,
        )
        .sections;
        let current = self.tab.get();
        let position = current
            .as_ref()
            .and_then(|tab| sections.iter().position(|s| s == tab))
            .map(|p| p as isize)
            .unwrap_or(-1);
        self.tab.set(
            sections
                .get((position + 1).rem_euclid(sections.len() as isize + 1) as usize)
                .cloned(),
        );
    }

    /// The modal's view: a dimmed overlay with one card — a search field,
    /// optional section tabs and a scrolling list of rows.
    pub fn view(&self) -> View {
        let open = self.open.clone();
        let query = self.query.clone();
        let entries = self.entries.clone();
        let selected = self.selected.clone();
        let filterable = self.filterable.clone();
        let tab = self.tab.clone();
        let show_tabs = self.show_tabs.clone();
        let placeholder = self.placeholder.clone();
        let breadcrumbs = self.breadcrumbs.clone();
        let select_action = self.select_action.clone();
        let section_placeholders = self.section_placeholders.clone();
        let query_handler = self.query_handler.clone();
        let browse_callback = self.browse_callback.clone();
        let modal_open = open.clone();
        let this = self.clone();

        modal("palette", open).child(component(move |cx| {
            // Fire the query handler on every change; palettes that fetch
            // remotely debounce in their own handler.
            let handler = query_handler.clone();
            let fired = cx.state(0u64);
            let watched = query.clone();
            cx.retain(cx.runtime().effect(move || {
                let text = watched.get();
                let _ = fired.get();
                if let Some(handler) = handler.get() {
                    handler(text);
                }
            }));
            let entries = entries.get();
            let layout = compute_palette_layout(
                &entries,
                &query.get(),
                filterable.get(),
                tab.get().as_ref(),
            );
            let selected_ix = selected.get();
            let confirm_action = this.confirm_action();
            let mut card = column()
                .id("palette-card")
                .w(560.)
                .max_h(480.)
                .rounded(10.)
                .border(1.)
                .border_color(token("console.border"))
                .bg(token("console.raised"))
                .overflow_hidden()
                .p(6.)
                .gap(4.)
                .on_click(move || {
                    modal_open.set(false);
                });

            for crumb in breadcrumbs.get() {
                let mut crumb_row = row()
                    .id(format!("palette-crumb-{}", crumb.label))
                    .px(8.)
                    .py(4.)
                    .rounded(6.)
                    .items_center()
                    .gap(6.)
                    .text_size(11.5)
                    .text_color(token("console.text_secondary"))
                    .hover(|style| style.bg(token("console.overlay")))
                    .child(text(crumb.label.clone()));
                if let Some(icon) = crumb.icon {
                    crumb_row = crumb_row.child(app_icon(icon, 12.));
                }
                card = card.child(crumb_row);
            }

            card = card.child(
                text_input("palette-query", query.clone())
                    .w_full()
                    .h(34.)
                    .px(10.)
                    .rounded(7.)
                    .bg(token("console.overlay"))
                    .text_size(13.)
                    .text_color(token("console.text"))
                    .placeholder_when(move || placeholder.get()),
            );

            let sections = layout.sections.clone();
            if show_tabs.get() && sections.len() >= 2 {
                let tabs: Vec<Option<String>> = std::iter::once(None)
                    .chain(sections.iter().cloned().map(Some))
                    .collect();
                card = card.child(row().gap(4.).children(tabs.into_iter().map(|tab_value| {
                    let is_active = tab.get().as_ref() == tab_value.as_ref();
                    let label = tab_value.clone().unwrap_or_else(|| "All".into());
                    row()
                        .id(format!("palette-tab-{label}"))
                        .px(8.)
                        .py(4.)
                        .rounded(6.)
                        .text_size(11.5)
                        .text_color(if is_active {
                            token("console.text")
                        } else {
                            token("console.text_tertiary")
                        })
                        .bg(if is_active {
                            token("console.overlay_strong").into()
                        } else {
                            Themed::Value(Color(0, 0, 0, 0))
                        })
                        .child(text(label))
                })));
            }

            if layout.visible.is_empty() {
                let placeholder_for_section = section_placeholders
                    .get()
                    .get(tab.get().as_deref().unwrap_or(""))
                    .cloned()
                    .unwrap_or_else(|| "No matching entries".to_string());
                card = card.child(
                    row()
                        .h(34.)
                        .px(8.)
                        .items_center()
                        .text_size(12.)
                        .text_color(token("console.text_tertiary"))
                        .child(text(placeholder_for_section)),
                );
            }
            for (row_ix, palette_row) in layout.rows.into_iter().enumerate() {
                match palette_row {
                    PaletteRow::Heading(section) => {
                        card = card.child(
                            row()
                                .px(10.)
                                .py(4.)
                                .text_size(10.5)
                                .font_weight(600)
                                .text_color(token("console.text_tertiary"))
                                .child(text(section)),
                        );
                    }
                    PaletteRow::Item { entry, visible } => {
                        let entry = entries[entry].clone();
                        let drill = browse_callback.get();
                        let is_selected = visible == selected_ix;
                        card = card.child(palette_entry_row(
                            &entry,
                            row_ix,
                            is_selected,
                            drill,
                            confirm_action.clone(),
                        ));
                    }
                }
            }
            let _ = select_action;
            card
        }))
    }
}

/// The palette wrapper the shell opens with ⌘K: one modal plus the caller's
/// static command list. The GPUI `CommandPalette` owned its entries in an
/// entity; zgx callers keep the list and call [`CommandPalette::set_entries`]
/// before [`CommandPalette::toggle`].
#[derive(Clone)]
pub struct CommandPalette {
    pub modal: CommandPaletteModal,
}

impl CommandPalette {
    pub fn new(cx: &mut Context) -> Self {
        Self {
            modal: CommandPaletteModal::new(cx),
        }
    }

    pub fn toggle(&self) {
        self.modal.toggle();
    }

    pub fn is_open(&self) -> bool {
        self.modal.is_open()
    }

    pub fn view(&self) -> View {
        self.modal.view()
    }
}

// ---------------------------------------------------------------------------
// quick_open_palette.rs
// ---------------------------------------------------------------------------

/// Debounce for typed queries (first open fires immediately).
pub const SEARCH_DEBOUNCE_MS: u64 = 100;
/// Hard cap on rows painted — server already caps ~20, this guards growth.
const MAX_RESULTS: usize = 40;

/// ⌘P quick file open palette, built on [`CommandPaletteModal`].
///
/// The GPUI version owned a `ConsoleClient` and debounced the search itself;
/// zgx has no effect scheduler here, so the query handler is a callback seam —
/// the caller registers [`QuickOpenPalette::set_search`] and pushes results
/// back with [`QuickOpenPalette::set_results`] (usually from a debounced
/// async task).
pub struct QuickOpenPalette {
    modal: CommandPaletteModal,
    on_open_file: Option<StringAction>,
}

impl QuickOpenPalette {
    pub fn new(cx: &mut Context) -> Self {
        Self {
            modal: CommandPaletteModal::new(cx),
            on_open_file: None,
        }
    }

    /// Set the callback invoked with a confirmed file's absolute path.
    pub fn set_on_open_file(&mut self, callback: StringAction) {
        self.on_open_file = Some(callback);
    }

    /// Register the query handler the caller debounces against.
    pub fn set_search(&self, search: impl Fn(String) + 'static) {
        self.modal.set_query_handler(search);
    }

    /// Push server search results into the open palette.
    pub fn set_results(&self, items: Vec<console_core::FileSearchResult>) {
        if self.modal.is_open() {
            self.modal.set_entries(self.entries_from_results(items));
        }
    }

    /// Convert server search results into palette rows. The label is the path
    /// relative to the project root; icons come from the file-type map
    /// (folders use the monochrome folder glyph). Confirming opens the file.
    fn entries_from_results(
        &self,
        items: Vec<console_core::FileSearchResult>,
    ) -> Vec<PaletteEntry> {
        let on_open_file = self.on_open_file.clone();
        let modal = self.modal.clone();
        items
            .into_iter()
            .take(MAX_RESULTS)
            .map(|item| {
                let path = item.absolute_path.clone();
                let label = item.relative_path.clone();
                let name = label.rsplit('/').next().unwrap_or(&label).to_string();
                let is_dir = item.is_dir;
                let on_open_file = on_open_file.clone();
                let modal = modal.clone();
                let mut entry = PaletteEntry::new(path.clone(), name, move || {
                    if let Some(on_open_file) = &on_open_file {
                        on_open_file(path.clone());
                    }
                    modal.hide();
                });
                // The folder only: the label already names the file.
                let dir = label
                    .rsplit_once('/')
                    .map(|(dir, _)| dir.to_string())
                    .unwrap_or_default();
                if !dir.is_empty() {
                    entry = entry.subtitle(dir);
                }
                if is_dir {
                    entry = entry.icon(IconName::Folder);
                } else {
                    entry = entry.file_icon(label);
                }
                entry
            })
            .collect()
    }

    /// Open the palette scoped to `root`, listing some of its files until the
    /// user types. `None` shows an empty state instead of searching the cwd.
    pub fn open(&self, root: Option<String>) {
        self.modal.reset_state();
        if root.is_none() {
            self.modal
                .set_placeholder("No project selected — press ⌘O to add one");
            self.modal.set_filterable(false);
            self.modal.set_entries(Vec::new());
        } else {
            self.modal.set_placeholder("Search files…");
            // Server-side search already answers the query; local filtering
            // would hide rows whose labels don't substring-match the query.
            self.modal.set_filterable(false);
            self.modal.set_entries(Vec::new());
        }
        self.modal.show();
    }

    pub fn hide(&self) {
        self.modal.hide();
    }

    pub fn is_open(&self) -> bool {
        self.modal.is_open()
    }

    pub fn view(&self) -> View {
        self.modal.view()
    }
}

// ---------------------------------------------------------------------------
// project_browse_palette.rs
// ---------------------------------------------------------------------------

/// ⌘⇧O project file browser palette: like [`QuickOpenPalette`] but rows carry
/// a drill-in chevron and a breadcrumb bar, so folders can be walked without
/// typing a full path. Search runs through the same callback seam.
pub struct ProjectBrowsePalette {
    modal: CommandPaletteModal,
    on_open_file: Option<StringAction>,
    /// Folder rows' confirm action re-queries with the folder path.
    browse_handler: Signal<Option<Rc<dyn Fn(String)>>>,
}

impl ProjectBrowsePalette {
    pub fn new(cx: &mut Context) -> Self {
        let browse_handler = cx.state::<Option<StringAction>>(None);
        let modal = CommandPaletteModal::new(cx);
        modal.set_browse_callback({
            let browse_handler = browse_handler.clone();
            Rc::new(move |path| {
                if let Some(browse) = browse_handler.get() {
                    browse(path);
                }
            })
        });
        Self {
            modal,
            on_open_file: None,
            browse_handler,
        }
    }

    pub fn set_on_open_file(&mut self, callback: StringAction) {
        self.on_open_file = Some(callback);
    }

    /// Register the folder-drill handler: receives the folder path to list.
    pub fn set_browse(&self, browse: impl Fn(String) + 'static) {
        self.browse_handler.mutate(|slot| {
            *slot = Some(Rc::new(browse));
            true
        });
    }

    /// Open scoped to `root`, starting at `cwd` (within the root).
    pub fn open(&self, root: Option<String>, cwd: Option<String>) {
        let _ = root;
        self.modal.reset_state();
        self.modal.set_placeholder("Browse files…");
        self.modal.set_filterable(false);
        if let Some(cwd) = cwd {
            self.modal
                .set_navigation_crumbs(vec![PaletteBreadcrumb::new(cwd, None)]);
        }
        self.modal.set_entries(Vec::new());
        self.modal.show();
    }

    pub fn hide(&self) {
        self.modal.hide();
    }

    pub fn is_open(&self) -> bool {
        self.modal.is_open()
    }

    /// Push one directory listing. File rows confirm-open; folder rows drill.
    pub fn set_entries(&self, entries: Vec<PaletteEntry>) {
        self.modal.set_entries(entries);
    }

    /// Build a file row (confirm opens) for the caller's listings.
    pub fn file_entry(
        &self,
        path: String,
        label: String,
        subtitle: Option<String>,
    ) -> PaletteEntry {
        let on_open_file = self.on_open_file.clone();
        let modal = self.modal.clone();
        let mut entry = PaletteEntry::new(path.clone(), label.clone(), move || {
            if let Some(on_open_file) = &on_open_file {
                on_open_file(path.clone());
            }
            modal.hide();
        });
        if let Some(subtitle) = subtitle {
            entry = entry.subtitle(subtitle);
        }
        entry.file_icon(label)
    }

    /// Build a folder row (chevron drills, confirm also drills).
    pub fn folder_entry(&self, path: String, label: String) -> PaletteEntry {
        let browse = self.browse_handler.clone();
        let drill = path.clone();
        let mut entry = PaletteEntry::new(path.clone(), label.clone(), move || {
            if let Some(browse) = browse.get() {
                browse(drill.clone());
            }
        })
        .icon(IconName::Folder);
        entry.drill_path = Some(path);
        entry
    }

    pub fn view(&self) -> View {
        self.modal.view()
    }
}

// ---------------------------------------------------------------------------
// model_picker.rs
// ---------------------------------------------------------------------------

/// Which list the model picker's rail shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerTab {
    Favorites,
    Provider(String),
}

/// The provider brand mark id. The GPUI version returned a
/// `provider_svg_path` string; the zgx icon set maps providers through
/// `crate::icons::provider_app_icon`, so this returns the id to hand that
/// helper (empty means the generic sparkle).
pub fn provider_svg_path(provider: &str) -> String {
    let provider = provider.to_ascii_lowercase();
    match provider.as_str() {
        "google" | "antigravity" | "opencode" | "codex" | "openai" | "chatgpt" | "claude"
        | "anthropic" | "deepseek" | "grok" | "cursor" | "amp" | "pi" | "devin" => provider,
        _ => String::new(),
    }
}

/// `provider-3.5-sonnet` → `Provider 3.5 Sonnet`. console_shared's
/// `format::format_model_name` is not a dependency of this crate, so the same
/// rule lives here: split on separators, uppercase each part.
pub fn format_model_name(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for (index, part) in id.split(['-', '_', '.']).enumerate() {
        if index > 0 {
            out.push(' ');
        }
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        let first = chars.next().unwrap();
        out.extend(first.to_uppercase());
        out.push_str(chars.as_str());
    }
    out
}

/// `200000` → `"200k"`, `1000000` → `"1.0M"`. Local copy of
/// `console_shared::format::format_context_window`.
pub fn format_context_window(tokens: i64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{}k", tokens / 1_000)
    } else {
        format!("{tokens}")
    }
}

/// Visible row of the model picker: (provider id, provider display, model).
type ModelRow = (String, String, console_core::Model);

/// Resolve the tab's display rows: favorites across all providers when the
/// tab is [`PickerTab::Favorites`], otherwise the provider's list — the live
/// cache overriding the static catalog, mirroring the Electron picker.
fn picker_model_rows(
    providers: &[console_core::ProviderCatalogEntry],
    models_by_provider: &HashMap<String, Vec<console_core::Model>>,
    favorites: &HashSet<String>,
    active_tab: &PickerTab,
    query: &str,
) -> Vec<ModelRow> {
    let mut rows: Vec<ModelRow> = match active_tab {
        PickerTab::Favorites => providers
            .iter()
            .flat_map(|provider| {
                let models = models_by_provider
                    .get(&provider.name)
                    .map(Vec::as_slice)
                    .unwrap_or(&provider.models);
                models
                    .iter()
                    .filter(|model| favorites.contains(&format!("{}:{}", provider.name, model.id)))
                    .map(|model| {
                        (
                            provider.name.clone(),
                            provider.display_name.clone(),
                            model.clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect(),
        PickerTab::Provider(provider_name) => providers
            .iter()
            .find(|provider| &provider.name == provider_name)
            .map(|provider| {
                let models = models_by_provider
                    .get(&provider.name)
                    .map(Vec::as_slice)
                    .unwrap_or(&provider.models);
                models
                    .iter()
                    .map(|model| {
                        (
                            provider.name.clone(),
                            provider.display_name.clone(),
                            model.clone(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    let query = query.trim().to_lowercase();
    if !query.is_empty() {
        rows.retain(|(_, _, model)| model.id.to_lowercase().contains(&query));
    }
    rows
}

/// One model row of the picker list.
fn model_row(
    provider_id: &str,
    provider_display: &str,
    model: &console_core::Model,
    selected: bool,
    is_favorite: bool,
    on_select: Action,
    on_favorite: StringAction,
) -> View {
    let fav_provider = provider_id.to_string();
    let fav_model = model.id.clone();
    row()
        .id(format!("model-row-{}-{}", provider_id, model.id))
        .w_full()
        .shrink_0()
        .px(8.)
        .py(6.)
        .rounded(5.)
        .gap(8.)
        .items_center()
        .when(selected, |v| v.bg(token("console.overlay_strong")))
        .hover(|v| v.bg(token("console.overlay")))
        .on_click(move || on_select())
        .child(crate::icons::provider_app_icon(provider_id, 14.))
        .child(
            column()
                .grow()
                .min_w(0.)
                .child(
                    text(format_model_name(&model.id))
                        .text_size(12.)
                        .truncate()
                        .text_color(token("console.text")),
                )
                .child(
                    text(provider_display.to_string())
                        .text_size(10.5)
                        .text_color(token("console.text_ghost")),
                ),
        )
        .child(
            text(format_context_window(model.context_window as i64))
                .text_size(10.5)
                .text_color(token("console.text_ghost")),
        )
        .child(
            row()
                .id(format!("model-fav-{}-{}", provider_id, model.id))
                .p(2.)
                .text_color(if is_favorite {
                    warning()
                } else {
                    token("console.text_ghost").into()
                })
                .on_click(move || on_favorite(format!("{fav_provider}:{fav_model}")))
                .child(app_icon(IconName::Star, 13.)),
        )
}

/// Compact provider/model selector used by settings role configuration. The
/// GPUI version wrapped a `ContextMenuHandle` popover; zgx takes the open
/// signal the caller toggles. The search query is a plain field the caller
/// mirrors, as in the original.
pub struct ModelRolePicker {
    pub label: String,
    pub description: String,
    pub selected: Option<console_core::SelectedModel>,
    pub providers: Rc<[console_core::ProviderCatalogEntry]>,
    pub models_by_provider: Rc<HashMap<String, Vec<console_core::Model>>>,
    pub active_tab: PickerTab,
    pub favorites: Rc<HashSet<String>>,
    pub open: Signal<bool>,
    pub search_query: String,
    pub on_select: StringAction,
    pub on_clear: Option<Action>,
    pub on_tab: Rc<dyn Fn(PickerTab)>,
    pub on_favorite: StringAction,
}

impl ModelRolePicker {
    /// Move the picker's rail selection by `delta` tabs, wrapping at both
    /// ends. Favorites first, then the providers in catalog order. Port of
    /// the GPUI `cycle_picker_tab` (minus the menu-highlight reset and
    /// propagation stop, which belong to GPUI's dispatch stack).
    pub fn cycle_tab(&self, delta: isize) {
        let mut tabs = vec![PickerTab::Favorites];
        tabs.extend(
            self.providers
                .iter()
                .map(|provider| PickerTab::Provider(provider.name.clone())),
        );
        if tabs.is_empty() {
            return;
        }
        let position = tabs
            .iter()
            .position(|tab| *tab == self.active_tab)
            .unwrap_or(0);
        let len = tabs.len() as isize;
        let next = tabs[((position as isize + delta).rem_euclid(len)) as usize].clone();
        (self.on_tab)(next);
    }

    /// Trigger + popover panel.
    pub fn view(&self) -> View {
        let selected_text = self
            .selected
            .as_ref()
            .map(|model| {
                format!(
                    "{} / {}",
                    model.provider,
                    format_model_name(&model.model_id)
                )
            })
            .unwrap_or_else(|| "Not set".to_string());
        let trigger = row()
            .id("model-role-trigger")
            .w_full()
            .p(9.)
            .rounded(7.)
            .border_1()
            .border_color(token("console.border"))
            .bg(token("console.sidebar"))
            .gap(7.)
            .cursor(Cursor::Pointer)
            .when_some(
                self.selected.as_ref().map(|s| s.provider.clone()),
                |el, provider| el.child(crate::icons::provider_app_icon(&provider, 14.)),
            )
            .child(
                text(selected_text)
                    .grow()
                    .min_w(0.)
                    .text_size(12.5)
                    .text_color(if self.selected.is_some() {
                        token("console.text")
                    } else {
                        token("console.text_secondary")
                    }),
            )
            .child(
                text("▾")
                    .text_size(12.)
                    .text_color(token("console.text_tertiary")),
            );

        let rows = picker_model_rows(
            &self.providers,
            &self.models_by_provider,
            &self.favorites,
            &self.active_tab,
            &self.search_query,
        );
        let is_favorites_tab = self.active_tab == PickerTab::Favorites;
        let active_provider = match &self.active_tab {
            PickerTab::Favorites => None,
            PickerTab::Provider(name) => Some(name.clone()),
        };

        let mut rail = column()
            .w(48.)
            .shrink_0()
            .items_center()
            .gap(4.)
            .p(5.)
            .bg(token("console.canvas"))
            .child(
                row()
                    .id("picker-tab-favorites")
                    .w(36.)
                    .h(36.)
                    .rounded(6.)
                    .items_center()
                    .justify_center()
                    .when(is_favorites_tab, |v| v.bg(token("console.overlay_strong")))
                    .hover(|v| v.bg(token("console.overlay")))
                    .on_click({
                        let on_tab = self.on_tab.clone();
                        move || (on_tab)(PickerTab::Favorites)
                    })
                    .text_color(if is_favorites_tab {
                        token("console.text")
                    } else {
                        token("console.text_tertiary")
                    })
                    .child(app_icon(IconName::Star, 15.)),
            )
            .child(div().w(32.).h(1.).bg(token("console.border")));
        for provider in self.providers.iter() {
            let is_active = active_provider.as_deref() == Some(provider.name.as_str());
            let name = provider.name.clone();
            rail = rail.child(
                row()
                    .id(format!("picker-tab-{}", provider.name))
                    .w(36.)
                    .h(36.)
                    .rounded(6.)
                    .items_center()
                    .justify_center()
                    .when(is_active, |v| v.bg(token("console.overlay_strong")))
                    .hover(|v| v.bg(token("console.overlay")))
                    .on_click({
                        let on_tab = self.on_tab.clone();
                        move || (on_tab)(PickerTab::Provider(name.clone()))
                    })
                    .child(crate::icons::provider_app_icon(&provider.name, 18.)),
            );
        }

        let mut list = column().grow().min_w(0.).gap(2.).p(6.);
        if let Some(on_clear) = self.on_clear.clone() {
            let open = self.open.clone();
            list = list.child(
                row()
                    .id("picker-clear-option")
                    .px(8.)
                    .py(6.)
                    .rounded(5.)
                    .gap(7.)
                    .items_center()
                    .hover(|v| v.bg(token("console.overlay")))
                    .on_click(move || {
                        open.set(false);
                        on_clear();
                    })
                    .text_color(token("console.text_tertiary"))
                    .child(app_icon(IconName::X, 13.))
                    .child(
                        text("Not set")
                            .grow()
                            .text_size(12.)
                            .font_weight(500)
                            .text_color(token("console.text_secondary")),
                    ),
            );
        }
        for (provider_id, provider_display, model) in rows {
            let selected = self
                .selected
                .as_ref()
                .is_some_and(|s| s.provider == provider_id && s.model_id == model.id);
            let is_favorite = self
                .favorites
                .contains(&format!("{}:{}", provider_id, model.id));
            let open = self.open.clone();
            let on_select = self.on_select.clone();
            let provider_key = provider_id.clone();
            let model_key = model.id.clone();
            let on_favorite = self.on_favorite.clone();
            list = list.child(model_row(
                &provider_id,
                &provider_display,
                &model,
                selected,
                is_favorite,
                Rc::new(move || {
                    open.set(false);
                    on_select(format!("{provider_key}:{model_key}"));
                }),
                on_favorite,
            ));
        }

        let panel = row()
            .id("model-picker-panel")
            .w(460.)
            .h(360.)
            .rounded(12.)
            .bg(token("console.canvas"))
            .border_1()
            .border_color(token("console.border"))
            .overflow_hidden()
            .child(rail)
            .child(
                column()
                    .grow()
                    .min_w(0.)
                    .child(
                        row()
                            .h(34.)
                            .px(8.)
                            .items_center()
                            .text_size(11.)
                            .text_color(token("console.text_tertiary"))
                            .child(text("Search models…")),
                    )
                    .child(list),
            );

        let label = self.label.clone();
        let description = self.description.clone();
        popover(
            "model-role-picker",
            self.open.clone(),
            trigger.child(
                column()
                    .gap(1.)
                    .child(
                        text(label)
                            .text_size(13.)
                            .font_weight(500)
                            .text_color(token("console.text")),
                    )
                    .child(
                        text(description)
                            .text_size(11.5)
                            .text_color(token("console.text_secondary")),
                    ),
            ),
        )
        .child(panel)
    }
}

// ---------------------------------------------------------------------------
// global_search_panel.rs
// ---------------------------------------------------------------------------

/// Fixed row height so the results list stays cheap without per-row
/// measuring. File-heading rows and match rows share this height.
const SEARCH_ROW_HEIGHT: f32 = 26.;

/// One file's matches, grouped for rendering.
#[derive(Clone)]
struct FileGroup {
    rel_path: String,
    file_name: String,
    matches: Vec<console_core::GrepMatch>,
}

fn group_matches(matches: Vec<console_core::GrepMatch>) -> Vec<FileGroup> {
    let mut groups: Vec<FileGroup> = Vec::new();
    for m in matches {
        if let Some(last) = groups.last_mut()
            && last.rel_path == m.rel_path
        {
            last.matches.push(m);
            continue;
        }
        groups.push(FileGroup {
            file_name: m
                .rel_path
                .rsplit('/')
                .next()
                .unwrap_or(&m.rel_path)
                .to_string(),
            rel_path: m.rel_path.clone(),
            matches: vec![m],
        });
    }
    groups
}

/// One flattened row: a file heading or a match line, so keyboard selection
/// moves through them uniformly.
#[derive(Clone, Copy)]
enum SearchRow {
    Heading { group_ix: usize },
    Match { group_ix: usize, match_ix: usize },
}

/// ⌘⇧F global content search panel.
///
/// A hand-rolled modal: results grouped under their file name with the match
/// substring highlighted from the server's byte-offset `matchRanges`. The
/// GPUI version owned a `ConsoleClient` and debounced via the async runtime;
/// zgx here keeps the same state machine but the search is a callback seam —
/// the caller registers [`GlobalSearchPanel::set_search`] and pushes a
/// [`GrepResult`] back with [`GlobalSearchPanel::set_results`]. The GPUI
/// `uniform_list` virtualization has no zgx counterpart, so all rows build
/// (the server caps result pages, so the count stays bounded).
#[derive(Clone)]
pub struct GlobalSearchPanel {
    open: Signal<bool>,
    query: Signal<String>,
    groups: Signal<Vec<FileGroup>>,
    rows: Signal<Vec<SearchRow>>,
    selected_row: Signal<Option<usize>>,
    total_matched: Signal<usize>,
    matched_files: Signal<usize>,
    has_searched: Signal<bool>,
    loading: Signal<bool>,
    case_sensitive: Signal<bool>,
    whole_word: Signal<bool>,
    regex: Signal<bool>,
    on_open_match: Signal<Option<Rc<dyn Fn(String, u32)>>>,
    search_handler: Signal<Option<Rc<dyn Fn(String, bool, bool, bool)>>>,
}

impl GlobalSearchPanel {
    pub fn new(cx: &mut Context) -> Self {
        Self {
            open: cx.state(false),
            query: cx.state(String::new()),
            groups: cx.state(Vec::new()),
            rows: cx.state(Vec::new()),
            selected_row: cx.state(None),
            total_matched: cx.state(0),
            matched_files: cx.state(0),
            has_searched: cx.state(false),
            loading: cx.state(false),
            case_sensitive: cx.state(false),
            whole_word: cx.state(false),
            regex: cx.state(false),
            on_open_match: cx.state(None),
            search_handler: cx.state(None),
        }
    }

    /// Callback invoked when a match row is confirmed: path and 1-based line
    /// number.
    pub fn set_on_open_match(&self, callback: impl Fn(String, u32) + 'static) {
        self.on_open_match.mutate(|slot| {
            *slot = Some(Rc::new(callback));
            true
        });
    }

    /// Register the search seam: (query, case_sensitive, whole_word, regex).
    pub fn set_search(&self, search: impl Fn(String, bool, bool, bool) + 'static) {
        self.search_handler.mutate(|slot| {
            *slot = Some(Rc::new(search));
            true
        });
    }

    pub fn open(&self, root: Option<String>) {
        let _ = root;
        self.open.set(true);
        self.groups.mutate(|slot| {
            *slot = Vec::new();
            true
        });
        self.rows.mutate(|slot| {
            *slot = Vec::new();
            true
        });
        self.selected_row.set(None);
        self.total_matched.set(0);
        self.matched_files.set(0);
        self.has_searched.set(false);
        self.loading.set(false);
        self.query.set(String::new());
    }

    pub fn hide(&self) {
        self.open.set(false);
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Push a finished search. Called by the caller's async task.
    pub fn set_results(&self, result: Option<console_core::GrepResult>) {
        self.loading.set(false);
        self.has_searched.set(true);
        match result {
            Some(result) => {
                self.total_matched.set(result.total_matched as usize);
                let groups = group_matches(result.matches);
                self.matched_files.set(if result.filtered_files > 0 {
                    result.filtered_files as usize
                } else {
                    groups.len()
                });
                let mut rows = Vec::new();
                for (group_ix, group) in groups.iter().enumerate() {
                    rows.push(SearchRow::Heading { group_ix });
                    for match_ix in 0..group.matches.len() {
                        rows.push(SearchRow::Match { group_ix, match_ix });
                    }
                }
                self.selected_row.set(
                    rows.iter()
                        .position(|row| matches!(row, SearchRow::Match { .. })),
                );
                self.groups.mutate(|slot| {
                    *slot = groups;
                    true
                });
                self.rows.mutate(|slot| {
                    *slot = rows;
                    true
                });
            }
            None => {
                self.total_matched.set(0);
                self.matched_files.set(0);
                self.groups.mutate(|slot| {
                    *slot = Vec::new();
                    true
                });
                self.rows.mutate(|slot| {
                    *slot = Vec::new();
                    true
                });
                self.selected_row.set(None);
            }
        }
    }

    fn dispatch_search(&self, query: String) {
        self.query.set(query.clone());
        if query.trim().is_empty() {
            self.groups.mutate(|slot| {
                *slot = Vec::new();
                true
            });
            self.rows.mutate(|slot| {
                *slot = Vec::new();
                true
            });
            self.selected_row.set(None);
            self.total_matched.set(0);
            self.matched_files.set(0);
            self.has_searched.set(false);
            self.loading.set(false);
            return;
        }
        self.loading.set(true);
        if let Some(search) = self.search_handler.get() {
            search(
                query,
                self.case_sensitive.get(),
                self.whole_word.get(),
                self.regex.get(),
            );
        }
    }

    fn toggle_option(&self, option: usize) {
        match option {
            0 => {
                self.case_sensitive.set(!self.case_sensitive.get());
            }
            1 => {
                self.whole_word.set(!self.whole_word.get());
            }
            _ => {
                self.regex.set(!self.regex.get());
            }
        }
        self.dispatch_search(self.query.get());
    }

    /// Move the selection across match rows only, wrapping at both ends.
    pub fn move_selection(&self, delta: isize) {
        let rows = self.rows.get();
        let match_row_ixs: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| matches!(row, SearchRow::Match { .. }))
            .map(|(ix, _)| ix)
            .collect();
        if match_row_ixs.is_empty() {
            return;
        }
        let current_pos = self
            .selected_row
            .get()
            .and_then(|sel| match_row_ixs.iter().position(|&ix| ix == sel))
            .unwrap_or(0);
        let len = match_row_ixs.len() as isize;
        let next_pos = (current_pos as isize + delta).rem_euclid(len) as usize;
        self.selected_row.set(Some(match_row_ixs[next_pos]));
    }

    pub fn confirm_row(&self) {
        let selected = self.selected_row.get();
        let Some(row_ix) = selected else { return };
        self.confirm_row_ix(row_ix);
    }

    fn confirm_row_ix(&self, row_ix: usize) {
        let rows = self.rows.get();
        let groups = self.groups.get();
        let Some(SearchRow::Match { group_ix, match_ix }) = rows.get(row_ix) else {
            return;
        };
        let Some(m) = groups
            .get(*group_ix)
            .and_then(|group| group.matches.get(*match_ix))
        else {
            return;
        };
        let rel_path = m.rel_path.clone();
        let line_number = m.line_number;
        self.hide();
        if let Some(callback) = self.on_open_match.get() {
            callback(rel_path, line_number);
        }
    }

    /// The panel: a dimmed overlay, one card with a search field, optional
    /// toggle row, the grouped results, and a footer key hint.
    pub fn view(&self) -> View {
        if !self.open.get() {
            return div();
        }
        let rows = self.rows.get();
        let groups = self.groups.get();
        let selected_row = self.selected_row.get();
        let has_searched = self.has_searched.get();
        let loading = self.loading.get();
        let total_matched = self.total_matched.get();
        let matched_files = self.matched_files.get();
        let query = self.query.clone();
        let panel_open = self.open.clone();

        let mut card = column()
            .id("global-search-card")
            .w(640.)
            .h(520.)
            .rounded(10.)
            .bg(token("console.raised"))
            .border_1()
            .border_color(token("console.border"))
            .overflow_hidden()
            .on_click(move || {
                panel_open.set(false);
            });

        let mut header = row()
            .shrink_0()
            .px(12.)
            .py(8.)
            .gap(8.)
            .items_center()
            .text_size(14.)
            .child(app_icon(IconName::Search, 14.))
            .child(
                text_input("global-search-query", query.clone())
                    .grow()
                    .min_w(0.)
                    .text_size(13.)
                    .text_color(token("console.text")),
            );
        if has_searched && !rows.is_empty() {
            header = header.child(
                text(format!(
                    "{} match{} · {} file{}",
                    total_matched,
                    if total_matched == 1 { "" } else { "es" },
                    matched_files,
                    if matched_files == 1 { "" } else { "s" }
                ))
                .shrink_0()
                .text_size(11.)
                .text_color(token("console.text_tertiary")),
            );
        }
        for (ix, (label, tooltip, active)) in [
            ("Aa", "Match case", self.case_sensitive.get()),
            ("ab", "Match whole word", self.whole_word.get()),
            (".*", "Use regular expression", self.regex.get()),
        ]
        .into_iter()
        .enumerate()
        {
            let toggle = self.clone();
            header = header.child(
                row()
                    .id(format!("gsp-toggle-{ix}"))
                    .px(5.)
                    .h(20.)
                    .rounded(4.)
                    .items_center()
                    .justify_center()
                    .text_size(11.)
                    .tooltip(tooltip)
                    .when(active, |v| v.bg(token("console.overlay_strong")))
                    .hover(|v| v.bg(token("console.overlay")))
                    .on_click(move || {
                        toggle.toggle_option(ix);
                    })
                    .text_color(if active {
                        token("console.text")
                    } else {
                        token("console.text_tertiary")
                    })
                    .child(text(label)),
            );
        }
        card = card.child(header);

        if !has_searched && !loading {
            card = card.child(
                column()
                    .grow()
                    .items_center()
                    .justify_center()
                    .gap(8.)
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(app_icon(IconName::Search, 22.))
                    .child(text("Type to search in files")),
            );
        } else if loading && rows.is_empty() {
            card = card.child(
                row()
                    .grow()
                    .items_center()
                    .justify_center()
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(text("Searching…")),
            );
        } else if has_searched && rows.is_empty() {
            card = card.child(
                row()
                    .grow()
                    .items_center()
                    .justify_center()
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(text("No matches")),
            );
        } else if !rows.is_empty() {
            let mut list = column().grow().min_w(0.).py(4.);
            for (row_ix, entry) in rows.iter().enumerate() {
                match entry {
                    SearchRow::Heading { group_ix } => {
                        let Some(group) = groups.get(*group_ix) else {
                            continue;
                        };
                        let dir = group
                            .rel_path
                            .strip_suffix(group.file_name.as_str())
                            .unwrap_or("")
                            .trim_end_matches('/')
                            .to_string();
                        list = list.child(
                            row()
                                .id(format!("gsp-heading-{row_ix}"))
                                .w_full()
                                .shrink_0()
                                .h(SEARCH_ROW_HEIGHT)
                                .items_center()
                                .gap(6.)
                                .px(10.)
                                .bg(tinted(rgb(0x808080), 0.5))
                                .child(app_icon(file_icon_for(&group.rel_path), 13.))
                                .child(
                                    text(group.file_name.clone())
                                        .shrink_0()
                                        .text_size(12.)
                                        .font_weight(600)
                                        .text_color(token("console.text")),
                                )
                                .child(
                                    text(dir)
                                        .grow()
                                        .min_w(0.)
                                        .text_size(11.)
                                        .text_color(token("console.text_tertiary"))
                                        .truncate(),
                                )
                                .child(
                                    text(group.matches.len().to_string())
                                        .shrink_0()
                                        .px(6.)
                                        .rounded(8.)
                                        .bg(token("console.border"))
                                        .text_size(10.)
                                        .text_color(token("console.text_secondary")),
                                ),
                        );
                    }
                    SearchRow::Match { group_ix, match_ix } => {
                        let Some(m) = groups
                            .get(*group_ix)
                            .and_then(|group| group.matches.get(*match_ix))
                        else {
                            continue;
                        };
                        let selected = selected_row == Some(row_ix);
                        let this = self.clone_for_row();
                        list = list.child(
                            row()
                                .id(format!("gsp-match-{row_ix}"))
                                .w_full()
                                .shrink_0()
                                .h(SEARCH_ROW_HEIGHT)
                                .items_center()
                                .gap(8.)
                                .pl(11.)
                                .pr(14.)
                                .when(selected, |v| v.bg(tinted(accent_rgb(), 0.08)))
                                .hover(|v| v.bg(token("console.raised")))
                                .on_click(move || this.confirm_row_ix(row_ix))
                                .child(
                                    text(m.line_number.to_string())
                                        .shrink_0()
                                        .w(32.)
                                        .text_size(11.)
                                        .text_color(token("console.text_tertiary")),
                                )
                                .child(
                                    row()
                                        .grow()
                                        .min_w(0.)
                                        .overflow_hidden()
                                        .text_size(12.)
                                        .child(render_highlighted_line(m)),
                                ),
                        );
                    }
                }
            }
            card = card.child(list);
        }

        card = card.child(
            row()
                .shrink_0()
                .px(12.)
                .py(6.)
                .gap(14.)
                .items_center()
                .text_size(11.)
                .text_color(token("console.text_tertiary"))
                .child(text("↑↓ navigate"))
                .child(text("↵ open"))
                .child(text("esc close")),
        );

        div()
            .id("global-search-panel")
            .absolute()
            .left(0.)
            .top(0.)
            .w_full()
            .h_full()
            .bg(tinted(rgb(0x000000), 0.5))
            .pt(96.)
            .items_start()
            .justify_center()
            .child(card)
    }

    fn clone_for_row(&self) -> Self {
        Self {
            open: self.open.clone(),
            query: self.query.clone(),
            groups: self.groups.clone(),
            rows: self.rows.clone(),
            selected_row: self.selected_row.clone(),
            total_matched: self.total_matched.clone(),
            matched_files: self.matched_files.clone(),
            has_searched: self.has_searched.clone(),
            loading: self.loading.clone(),
            case_sensitive: self.case_sensitive.clone(),
            whole_word: self.whole_word.clone(),
            regex: self.regex.clone(),
            on_open_match: self.on_open_match.clone(),
            search_handler: self.search_handler.clone(),
        }
    }
}

fn accent_rgb() -> Color {
    rgb(0x5b8def)
}

/// Render one match's line content with the byte-range `matchRanges` bolded.
fn render_highlighted_line(m: &console_core::GrepMatch) -> View {
    let content = &m.line_content;
    if m.match_ranges.is_empty() {
        let clean = content.replace(['\n', '\r'], " ");
        return row()
            .text_size(12.)
            .text_color(token("console.text_secondary"))
            .truncate()
            .child(text(clean));
    }
    // Replace linebreaks with spaces 1:1 so byte offsets in match_ranges
    // remain exact.
    let clean_content = content.replace(['\n', '\r'], " ");
    let mut spans = Vec::new();
    let mut cursor = 0usize;
    for range in &m.match_ranges {
        let start = (range.start as usize).min(clean_content.len());
        let end = (range.end as usize).min(clean_content.len());
        if start < cursor || start > end {
            continue;
        }
        if start > cursor
            && let Some(text) = clean_content.get(cursor..start)
        {
            spans.push(text_span(text.to_string()).text_color(token("console.text_secondary")));
        }
        if let Some(text) = clean_content.get(start..end) {
            spans.push(
                text_span(text.to_string())
                    .text_color(token("console.text"))
                    .font_weight(700),
            );
        }
        cursor = end;
    }
    if cursor < clean_content.len()
        && let Some(text) = clean_content.get(cursor..)
    {
        spans.push(text_span(text.to_string()).text_color(token("console.text_secondary")));
    }
    row()
        .items_center()
        .overflow_hidden()
        .text_size(12.)
        .child(rich_text().children(spans))
}

// ---------------------------------------------------------------------------
// floating_composer/mod.rs — state
// ---------------------------------------------------------------------------

/// Where the new session's checkout comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BranchChoice {
    /// Run directly in the project directory — no worktree.
    #[default]
    Project,
    /// A fresh worktree + branch, auto-named by the server.
    NewWorktree,
    /// An existing branch, worked on in the project folder itself: it is
    /// checked out first (a no-op when it already is). It never creates a
    /// worktree.
    FromBranch(String),
}

impl BranchChoice {
    /// Only "New worktree" provisions a worktree; every other choice runs in
    /// the project folder.
    pub fn creates_worktree(&self) -> bool {
        matches!(self, Self::NewWorktree)
    }

    /// The existing branch to check out in the project folder before the
    /// session starts, if one was picked.
    pub fn checkout_target(&self) -> Option<&str> {
        match self {
            Self::FromBranch(name) => Some(name),
            _ => None,
        }
    }

    /// Label for the footer's branch chip.
    pub fn label(&self) -> String {
        match self {
            Self::Project => "Project branch".to_owned(),
            Self::NewWorktree => "New worktree".to_owned(),
            Self::FromBranch(name) => name.clone(),
        }
    }
}

const PENDING_PASTE_PREFIX: &str = "pending-paste:";

/// A large paste held in the card until launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingPaste {
    pub path: String,
    pub label: String,
    pub text: String,
}

/// Swap each pending paste's placeholder for its upload result: an uploaded
/// paste keeps its label in the prompt and contributes the server path; a
/// failed one has its label replaced by the raw text. Labels are matched in
/// context-file order, which is their order in the prompt. Ported
/// statement-for-statement.
pub fn resolve_pending_pastes(
    prompt: &str,
    context_files: &[String],
    resolved: &[(PendingPaste, Option<String>)],
) -> (String, Vec<String>) {
    let mut prompt = prompt.to_string();
    let mut files = Vec::with_capacity(context_files.len());
    let mut cursor = 0;
    for path in context_files {
        if !path.starts_with(PENDING_PASTE_PREFIX) {
            files.push(path.clone());
            continue;
        }
        let Some((paste, uploaded)) = resolved.iter().find(|(paste, _)| &paste.path == path) else {
            continue;
        };
        let found = prompt[cursor..].find(&paste.label).map(|at| cursor + at);
        match (uploaded, found) {
            (Some(real), Some(at)) => {
                files.push(real.clone());
                cursor = at + paste.label.len();
            }
            (Some(real), None) => files.push(real.clone()),
            (None, Some(at)) => {
                prompt.replace_range(at..at + paste.label.len(), &paste.text);
                cursor = at + paste.text.len();
            }
            (None, None) => {
                prompt.push('\n');
                prompt.push_str(&paste.text);
                cursor = prompt.len();
            }
        }
    }
    (prompt, files)
}

/// Everything the caller needs to create the session the user described.
#[derive(Clone, Default)]
pub struct FloatingSubmit {
    /// The server this chat is created on, picked in the card.
    pub server_id: Option<String>,
    pub prompt: String,
    /// The prompt's inline @-file mentions. The GPUI composer carried
    /// structured `ComposerMention`s out of its custom editor; the zgx field
    /// has no mention registry, so this stays empty until mentions are
    /// rebuilt on the zgx editor.
    pub mentions: Vec<InlineFileMention>,
    /// Staged images, carried onto the new session so the launch doesn't
    /// silently drop a pasted screenshot.
    pub attachments: Vec<ImageAttachment>,
    pub pending_pastes: Vec<PendingPaste>,
    pub project_id: Option<String>,
    pub cwd: Option<String>,
    pub branch: BranchChoice,
    /// The existing branch to cut a "New worktree" launch's branch from.
    pub worktree_base: Option<String>,
    pub model: Option<console_core::SelectedModel>,
    pub thinking_level: Option<console_core::ThinkingLevel>,
    /// How much the agent may do unattended.
    pub approval_mode: console_core::ApprovalMode,
}

/// The caller-state snapshot pushed into the card on open.
pub struct FloatingSnapshot {
    pub server_id: Option<String>,
    pub projects: Rc<[ProjectInfo]>,
    pub selected_project_id: Option<String>,
    pub branches: Rc<[console_core::GitBranchInfo]>,
    pub providers: Rc<[console_core::ProviderCatalogEntry]>,
    pub models_by_provider: Rc<HashMap<String, Vec<console_core::Model>>>,
    pub favorites: Rc<HashSet<String>>,
    pub selected_model: Option<console_core::SelectedModel>,
    pub thinking_level: Option<console_core::ThinkingLevel>,
    pub supported_thinking_levels: Vec<console_core::ThinkingLevel>,
    pub approval_mode: console_core::ApprovalMode,
}

/// The launcher's state, held in signals so the card re-renders as it changes.
/// The GPUI version was deliberately a plain app-state struct; the zgx port
/// keeps the same fields but reactive, so the view can be mounted once.
pub struct FloatingComposerState {
    pub input: ComposerInput,
    open: Signal<bool>,
    submitting: Signal<bool>,
    error: Signal<Option<String>>,
    server_menu_open: Signal<bool>,
    project_menu_open: Signal<bool>,
    branch_menu_open: Signal<bool>,
    worktree_base_menu_open: Signal<bool>,
    model_menu_open: Signal<bool>,
    thinking_menu_open: Signal<bool>,
    pub picker_tab: Signal<PickerTab>,
    /// The server a new chat is created on. Picked here, fixed once sent.
    pub server_id: Signal<Option<String>>,
    pub projects: Signal<Vec<ProjectInfo>>,
    pub selected_project_id: Signal<Option<String>>,
    pub branches: Signal<Vec<console_core::GitBranchInfo>>,
    pub branch: Signal<BranchChoice>,
    pub worktree_base: Signal<Option<String>>,
    pub providers: Signal<Vec<console_core::ProviderCatalogEntry>>,
    pub models_by_provider: Signal<HashMap<String, Vec<console_core::Model>>>,
    pub favorites: Signal<HashSet<String>>,
    pub selected_model: Signal<Option<console_core::SelectedModel>>,
    pub thinking_level: Signal<Option<console_core::ThinkingLevel>>,
    pub supported_thinking_levels: Signal<Vec<console_core::ThinkingLevel>>,
    pub approval_mode: Signal<console_core::ApprovalMode>,
    pub attachments: Signal<Vec<ImageAttachment>>,
    pub pending_pastes: Signal<Vec<PendingPaste>>,
    pub mic_enabled: Signal<bool>,
    pub mic_recording: Signal<bool>,
    pub mic_transcribing: Signal<bool>,
    pub mic_error: Signal<Option<String>>,
    next_paste_id: std::cell::Cell<usize>,
    /// The caller-side hooks the view's callbacks call through.
    pub on_submit: Signal<Option<Rc<dyn Fn(FloatingSubmit)>>>,
    pub on_choose_project: Signal<Option<StringAction>>,
    pub on_no_project: Signal<Option<Action>>,
    pub on_new_project: Signal<Option<Action>>,
    pub on_dismiss: Signal<Option<Action>>,
}

impl FloatingComposerState {
    pub fn new(cx: &mut Context) -> Self {
        Self {
            input: ComposerInput::new(cx),
            open: cx.state(false),
            submitting: cx.state(false),
            error: cx.state(None),
            server_menu_open: cx.state(false),
            project_menu_open: cx.state(false),
            branch_menu_open: cx.state(false),
            worktree_base_menu_open: cx.state(false),
            model_menu_open: cx.state(false),
            thinking_menu_open: cx.state(false),
            picker_tab: cx.state(PickerTab::Favorites),
            server_id: cx.state(None),
            projects: cx.state(Vec::new()),
            selected_project_id: cx.state(None),
            branches: cx.state(Vec::new()),
            branch: cx.state(BranchChoice::default()),
            worktree_base: cx.state(None),
            providers: cx.state(Vec::new()),
            models_by_provider: cx.state(HashMap::new()),
            favorites: cx.state(HashSet::new()),
            selected_model: cx.state(None),
            thinking_level: cx.state(None),
            supported_thinking_levels: cx.state(Vec::new()),
            approval_mode: cx.state(console_core::ApprovalMode::default()),
            attachments: cx.state(Vec::new()),
            pending_pastes: cx.state(Vec::new()),
            mic_enabled: cx.state(false),
            mic_recording: cx.state(false),
            mic_transcribing: cx.state(false),
            mic_error: cx.state(None),
            next_paste_id: std::cell::Cell::new(0),
            on_submit: cx.state(None),
            on_choose_project: cx.state(None),
            on_no_project: cx.state(None),
            on_new_project: cx.state(None),
            on_dismiss: cx.state(None),
        }
    }

    /// Collapse a large paste into a chip and hold its text for upload at
    /// launch. The zgx field has no mention registry, so the chip is tracked
    /// by the pending paste alone.
    pub fn stage_pending_paste(&self, text: String) {
        let lines = text.split('\n').count() - usize::from(text.ends_with('\n'));
        let label = format!("pasted {} lines", thousands(lines));
        let next = self.next_paste_id.get() + 1;
        self.next_paste_id.set(next);
        let mut pastes = self.pending_pastes.get();
        pastes.push(PendingPaste {
            path: format!("{PENDING_PASTE_PREFIX}{next}"),
            label,
            text,
        });
        self.pending_pastes.set(pastes);
    }

    /// Push a caller-state snapshot in and show the card.
    pub fn show(&self, snapshot: FloatingSnapshot) {
        let FloatingSnapshot {
            server_id,
            projects,
            selected_project_id,
            branches,
            providers,
            models_by_provider,
            favorites,
            selected_model,
            thinking_level,
            supported_thinking_levels,
            approval_mode,
        } = snapshot;
        self.server_id.set(server_id);
        self.projects.set(projects.to_vec());
        self.selected_project_id.set(selected_project_id);
        self.branches.set(branches.to_vec());
        self.providers.set(providers.to_vec());
        self.models_by_provider.set((*models_by_provider).clone());
        self.favorites.set((*favorites).clone());
        self.selected_model.set(selected_model);
        self.set_thinking_context(thinking_level, supported_thinking_levels);
        self.approval_mode.set(approval_mode);
        // An existing-branch base is a per-launch decision, not a sticky
        // preference.
        self.branch.set(BranchChoice::default());
        self.worktree_base.set(None);
        self.submitting.set(false);
        self.error.set(None);
        self.attachments.set(Vec::new());
        self.pending_pastes.set(Vec::new());
        self.open.set(true);
        self.input.clear();
    }

    /// Close the card.
    pub fn hide(&self) {
        self.open.set(false);
        self.submitting.set(false);
        self.error.set(None);
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Re-seed the thinking controls when the chosen model changes. A level
    /// the new model doesn't support falls back to its first one.
    pub fn set_thinking_context(
        &self,
        level: Option<console_core::ThinkingLevel>,
        supported: Vec<console_core::ThinkingLevel>,
    ) {
        self.thinking_level.set(match level {
            Some(current) if supported.contains(&current) => Some(current),
            _ => supported.first().copied(),
        });
        self.supported_thinking_levels.set(supported);
    }

    /// Enter, or the Create button. Requires a project and a non-empty prompt.
    pub fn submit(&self) -> Option<FloatingSubmit> {
        if !self.open.get() || self.submitting.get() {
            return None;
        }
        let text = self.input.content();
        if text.trim().is_empty() {
            return None;
        }
        let project_id = self.selected_project_id.get();
        let projects = self.projects.get();
        let cwd = project_id.as_ref().and_then(|id| {
            projects
                .iter()
                .find(|p| &p.id == id)
                .map(|p| p.path.clone())
        });
        let submit = FloatingSubmit {
            server_id: self.server_id.get(),
            prompt: text,
            mentions: Vec::new(),
            attachments: self.attachments.get(),
            pending_pastes: self.pending_pastes.get(),
            project_id,
            cwd,
            branch: self.branch.get(),
            worktree_base: self.worktree_base.get(),
            model: self.selected_model.get(),
            thinking_level: self.thinking_level.get(),
            approval_mode: self.approval_mode.get(),
        };
        self.submitting.set(true);
        self.error.set(None);
        Some(submit)
    }

    /// Show an error inside the card; it stays open so the prompt isn't lost.
    pub fn set_error(&self, error: Option<String>) {
        self.error.set(error);
        self.submitting.set(false);
    }

    /// A different server: its project list replaces the old one and the
    /// project resets to the new server's first.
    pub fn choose_server(&self, id: String, projects: Vec<ProjectInfo>) {
        self.selected_project_id
            .set(projects.first().map(|p| p.id.clone()));
        self.server_id.set(Some(id));
        self.projects.set(projects);
        self.branches.set(Vec::new());
    }

    pub fn choose_project(&self, id: String) {
        self.selected_project_id.set(Some(id));
        if matches!(self.branch.get(), BranchChoice::FromBranch(_)) {
            self.branch.set(BranchChoice::default());
        }
        self.worktree_base.set(None);
    }

    pub fn choose_no_project(&self) {
        self.selected_project_id.set(None);
        self.branches.set(Vec::new());
        self.branch.set(BranchChoice::default());
        self.worktree_base.set(None);
    }

    /// Hand the card a freshly fetched branch list, for after a project
    /// switch. The chosen base may not exist in the new project.
    pub fn set_branches(&self, branches: Vec<console_core::GitBranchInfo>) {
        if let BranchChoice::FromBranch(name) = &self.branch.get()
            && !branches.iter().any(|b| &b.name == name)
        {
            self.branch.set(BranchChoice::default());
        }
        if let Some(base) = &self.worktree_base.get()
            && !branches.iter().any(|b| &b.name == base)
        {
            self.worktree_base.set(None);
        }
        self.branches.set(branches);
    }

    pub fn view(&self) -> View {
        floating_composer_view(self)
    }
}

// ---------------------------------------------------------------------------
// floating_composer/view.rs — the card
// ---------------------------------------------------------------------------

/// The launcher card: a header of selectors, the prompt input, and a footer
/// row that ends in `Create ↵`. The GPUI version had ~25 builder callbacks;
/// the zgx port reads the same hooks from the state's signal fields, so the
/// card and the state can't drift apart.
#[allow(clippy::too_many_lines)]
fn floating_composer_view(state: &FloatingComposerState) -> View {
    if !state.open.get() {
        return div();
    }
    let projects = state.projects.get();
    let selected_project_id = state.selected_project_id.get();
    let has_project = selected_project_id.is_some();
    let submitting = state.submitting.get();
    let error = state.error.get();
    let plan_mode = state.approval_mode.get() == console_core::ApprovalMode::PlanMode;
    let branches = state.branches.get();
    let branch_choice = state.branch.get();

    let (project_label, project_is_none) = match projects
        .iter()
        .find(|p| Some(&p.id) == selected_project_id.as_ref())
    {
        Some(project) => (project.name.clone(), false),
        None => match selected_project_id.as_ref() {
            Some(_) => ("Select project".to_owned(), false),
            None => ("No project".to_owned(), true),
        },
    };

    let mut header = row().gap(6.).items_center();

    // Project chip + menu.
    let project_trigger = pill_trigger(
        if project_is_none {
            IconName::X
        } else {
            IconName::Folder
        },
        project_label,
        state.project_menu_open.clone(),
    );
    let project_rows: Vec<MenuRow> = {
        let on_choose = state.on_choose_project.get();
        let projects = projects.clone();
        let selected = selected_project_id.clone();
        let on_new = state.on_new_project.get();
        let on_none = state.on_no_project.get();
        let on_choose: StringAction = Rc::new(move |id| {
            if let Some(on_choose) = &on_choose {
                on_choose(id);
            }
        });
        let rows = project_menu_section(
            &projects,
            selected.clone(),
            true,
            &on_choose,
            Some(&ProjectMenuExtras {
                on_new_project: {
                    let on_new = on_new.clone();
                    Rc::new(move || {
                        if let Some(on_new) = &on_new {
                            on_new();
                        }
                    })
                },
                on_no_project: {
                    let on_none = on_none.clone();
                    Rc::new(move || {
                        if let Some(on_none) = &on_none {
                            on_none();
                        }
                    })
                },
                none_selected: selected.is_none(),
            }),
        );
        rows
    };
    header = header.child(
        popover(
            "floating-project-menu",
            state.project_menu_open.clone(),
            project_trigger,
        )
        .child(menu_rows(project_rows)),
    );

    // Branch chip: plain label until there is a project to read refs from.
    let branch_enabled = has_project && !branches.is_empty();
    let branch_label = if !has_project {
        "No branch".to_owned()
    } else if branches.is_empty() {
        "Loading…".to_owned()
    } else {
        branch_choice.label()
    };
    let branch_trigger = pill_trigger(
        IconName::GitBranch,
        branch_label,
        state.branch_menu_open.clone(),
    );
    let branch_control: View = if branch_enabled {
        let rows: Vec<MenuRow> = branch_menu_rows(&branches, &state);
        popover(
            "floating-branch-menu",
            state.branch_menu_open.clone(),
            branch_trigger,
        )
        .child(menu_rows(rows))
    } else {
        branch_trigger
    };
    header = header.child(branch_control);

    // Model chip.
    let model_label = state
        .selected_model
        .get()
        .as_ref()
        .map(|m| format_model_name(&m.model_id))
        .unwrap_or_else(|| "Model".to_owned());
    let model_trigger = pill_trigger(
        IconName::Sparkle,
        model_label,
        state.model_menu_open.clone(),
    );
    let selected_model = state.selected_model.get();
    let model_rows: Vec<MenuRow> = state
        .models_by_provider
        .get()
        .get(
            &selected_model
                .as_ref()
                .map(|m| m.provider.clone())
                .unwrap_or_default(),
        )
        .map(|models| {
            models
                .iter()
                .take(8)
                .map(|model| {
                    let model_id = model.id.clone();
                    let selected_signal = state.selected_model.clone();
                    let open = state.model_menu_open.clone();
                    MenuRow {
                        label: format_model_name(&model.id),
                        icon: None,
                        selected: selected_model
                            .as_ref()
                            .is_some_and(|s| s.model_id == model.id),
                        disabled: false,
                        on_click: Some(Rc::new(move || {
                            if let Some(selected) = selected_signal.get() {
                                let next = console_core::SelectedModel {
                                    provider: selected.provider,
                                    model_id: model_id.clone(),
                                };
                                selected_signal.set(Some(next));
                            }
                            open.set(false);
                        })),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    header = header.child(
        popover(
            "floating-model-menu",
            state.model_menu_open.clone(),
            model_trigger,
        )
        .child(menu_rows(model_rows)),
    );

    // Thinking-level chip.
    let thinking_label = state
        .thinking_level
        .get()
        .map(|level| format!("{level:?}"))
        .unwrap_or_else(|| "Thinking".to_owned());
    let thinking_trigger = pill_trigger(
        IconName::Brain,
        thinking_label,
        state.thinking_menu_open.clone(),
    );
    let thinking_rows: Vec<MenuRow> = state
        .supported_thinking_levels
        .get()
        .iter()
        .map(|level| {
            let level = *level;
            let level_signal = state.thinking_level.clone();
            let open = state.thinking_menu_open.clone();
            MenuRow {
                label: format!("{level:?}"),
                icon: None,
                selected: state.thinking_level.get() == Some(level),
                disabled: false,
                on_click: Some(Rc::new(move || {
                    level_signal.set(Some(level));
                    open.set(false);
                })),
            }
        })
        .collect();
    header = header.child(
        popover(
            "floating-thinking-menu",
            state.thinking_menu_open.clone(),
            thinking_trigger,
        )
        .child(menu_rows(thinking_rows)),
    );

    // Plan-mode stripes above the prompt, like the docked composer's.
    let mut card = column()
        .id("floating-composer-card")
        .w(640.)
        .rounded(12.)
        .border_1()
        .border_color(if plan_mode {
            gauge()
        } else {
            token("console.border").into()
        })
        .bg(token("console.composer"))
        .p(10.)
        .gap(8.)
        .child(header)
        .child(state.input.view());

    // Staged attachments and pending pastes as chips.
    let attachments = state.attachments.get();
    let pastes = state.pending_pastes.get();
    if !attachments.is_empty() || !pastes.is_empty() {
        let mut chips = row().gap(6.).flex_wrap();
        for _attachment in &attachments {
            chips = chips.child(
                row()
                    .px(8.)
                    .py(4.)
                    .rounded(6.)
                    .bg(token("console.overlay"))
                    .gap(6.)
                    .items_center()
                    .text_size(11.)
                    .text_color(token("console.text_secondary"))
                    .child(app_icon(IconName::File, 12.))
                    .child(text("image")),
            );
        }
        for paste in &pastes {
            chips = chips.child(
                row()
                    .px(8.)
                    .py(4.)
                    .rounded(6.)
                    .bg(token("console.overlay"))
                    .gap(6.)
                    .items_center()
                    .text_size(11.)
                    .text_color(token("console.text_secondary"))
                    .child(app_icon(IconName::DocumentAdd, 12.))
                    .child(text(paste.label.clone())),
            );
        }
        card = card.child(chips);
    }

    if let Some(error) = error {
        card = card.child(
            row()
                .w_full()
                .px(10.)
                .py(7.)
                .rounded(6.)
                .bg(token("console.surface"))
                .border(1.)
                .border_color(tinted(danger_rgb(), 0.35))
                .text_size(12.)
                .text_color(danger())
                .child(text(error)),
        );
    }

    // Footer: mic, approval mode, then Create.
    if state.mic_enabled.get() {
        let mic_state = MicState {
            enabled: true,
            recording: state.mic_recording.get(),
            elapsed_secs: 0,
            transcribing: state.mic_transcribing.get(),
        };
        card = card.child(mic_button(
            "floating",
            mic_state,
            Some(state_mic_toggle(state)),
        ));
    }
    let approval_label = state.approval_mode.get().label().to_owned();
    card = card.child(
        row()
            .items_center()
            .gap(6.)
            .child(
                row()
                    .px(8.)
                    .py(4.)
                    .rounded(6.)
                    .text_size(11.)
                    .text_color(token("console.text_tertiary"))
                    .child(text(approval_label)),
            )
            .child(div().grow())
            .child(
                row()
                    .id("floating-composer-create")
                    .px(10.)
                    .py(5.)
                    .rounded(7.)
                    .gap(6.)
                    .items_center()
                    .bg(token("console.accent"))
                    .cursor(Cursor::Pointer)
                    .on_click({
                        let action = floating_create_action(state);
                        move || action()
                    })
                    .text_size(12.)
                    .text_color(token("console.canvas"))
                    .child(text(if submitting { "Creating…" } else { "Create" }))
                    .child(app_icon(IconName::Return, 12.)),
            ),
    );

    div()
        .id("floating-composer")
        .absolute()
        .left(0.)
        .top(0.)
        .w_full()
        .h_full()
        .bg(tinted(rgb(0x000000), 0.5))
        .items_start()
        .justify_center()
        .pt(64.)
        .child(card)
}

/// The Create button's click action: run the state's submit through the
/// signals the closure can own. Returns whether a submit was built.
fn floating_create_action(state: &FloatingComposerState) -> Action {
    let open = state.open.clone();
    let submitting = state.submitting.clone();
    let error = state.error.clone();
    let text = state.input.value();
    let project_id = state.selected_project_id.clone();
    let projects = state.projects.clone();
    let server_id = state.server_id.clone();
    let branch = state.branch.clone();
    let worktree_base = state.worktree_base.clone();
    let model = state.selected_model.clone();
    let thinking_level = state.thinking_level.clone();
    let approval_mode = state.approval_mode.clone();
    let attachments = state.attachments.clone();
    let pending_pastes = state.pending_pastes.clone();
    let on_submit = state.on_submit.clone();
    Rc::new(move || {
        if !open.get() || submitting.get() || text.get().trim().is_empty() {
            return;
        }
        let project_id = project_id.get();
        let cwd = project_id.as_ref().and_then(|id| {
            projects
                .get()
                .iter()
                .find(|p| &p.id == id)
                .map(|p| p.path.clone())
        });
        let submit = FloatingSubmit {
            server_id: server_id.get(),
            prompt: text.get(),
            mentions: Vec::new(),
            attachments: attachments.get(),
            pending_pastes: pending_pastes.get(),
            project_id,
            cwd,
            branch: branch.get(),
            worktree_base: worktree_base.get(),
            model: model.get(),
            thinking_level: thinking_level.get(),
            approval_mode: approval_mode.get(),
        };
        submitting.set(true);
        error.set(None);
        if let Some(on_submit) = on_submit.get() {
            on_submit(submit);
        }
    })
}

fn state_mic_toggle(state: &FloatingComposerState) -> Action {
    let recording = state.mic_recording.clone();
    Rc::new(move || {
        recording.set(!recording.get());
    })
}

/// The plain pill trigger shared by the card's header chips.
fn pill_trigger(icon: IconName, label: String, open: Signal<bool>) -> View {
    row()
        .id(format!("pill-trigger-{label}"))
        .h(28.)
        .px(8.)
        .rounded(7.)
        .gap(6.)
        .items_center()
        .when(open.get(), |v| v.bg(token("console.overlay_strong")))
        .hover(|v| v.bg(token("console.overlay")))
        .text_size(11.5)
        .text_color(token("console.text_secondary"))
        .child(app_icon(icon, 12.))
        .child(text(label).truncate().max_w(190.))
}

/// Branch rows for the floating card's menu, honoring the current choice.
fn branch_menu_rows(
    branches: &[console_core::GitBranchInfo],
    state: &FloatingComposerState,
) -> Vec<MenuRow> {
    let mut rows: Vec<MenuRow> = branches
        .iter()
        .map(|branch| {
            let name = branch.name.clone();
            let branch_signal = state.branch.clone();
            let open = state.branch_menu_open.clone();
            MenuRow {
                label: name.clone(),
                icon: None,
                selected: matches!(&state.branch.get(), BranchChoice::FromBranch(n) if *n == name),
                disabled: false,
                on_click: Some(Rc::new(move || {
                    branch_signal.set(BranchChoice::FromBranch(name.clone()));
                    open.set(false);
                })),
            }
        })
        .collect();
    rows.push(MenuRow {
        label: "New worktree".to_owned(),
        icon: Some(IconName::GitBranch),
        selected: state.branch.get() == BranchChoice::NewWorktree,
        disabled: false,
        on_click: Some({
            let branch_signal = state.branch.clone();
            let open = state.branch_menu_open.clone();
            Rc::new(move || {
                branch_signal.set(BranchChoice::NewWorktree);
                open.set(false);
            })
        }),
    });
    rows.push(MenuRow {
        label: "Project branch".to_owned(),
        icon: None,
        selected: state.branch.get() == BranchChoice::Project,
        disabled: false,
        on_click: Some({
            let branch_signal = state.branch.clone();
            let open = state.branch_menu_open.clone();
            Rc::new(move || {
                branch_signal.set(BranchChoice::Project);
                open.set(false);
            })
        }),
    });
    rows
}

// ---------------------------------------------------------------------------
// workspace_footer.rs
// ---------------------------------------------------------------------------

/// The bottom strip under the composer: project and branch selectors, plus
/// usage meter. Mirrors the GPUI `WorkspaceFooter`: a slim row of chips below
/// the composer card. The parent owns all backend calls — this component only
/// paints state and forwards callbacks through the caller-provided actions.
pub struct WorkspaceFooter {
    pub projects: Vec<ProjectInfo>,
    pub selected_project_id: Option<String>,
    pub branches: Vec<console_core::GitBranchInfo>,
    pub branch_loaded: bool,
    pub is_git_repository: bool,
    pub branch_pending: bool,
    pub project_locked: bool,
    pub github_repos: Option<Vec<GithubRepo>>,
    pub github_repos_loading: bool,
    pub github_repos_error: Option<String>,
    pub repo_cloning: Option<String>,
    pub project_menu_open: Signal<bool>,
    pub branch_menu_open: Signal<bool>,
    pub usage_report: Option<UsageReport>,
    pub usage_loading: bool,
    pub context_snapshot: Option<ContextSnapshot>,
    pub usage_open: Signal<bool>,
    pub on_select_project: StringAction,
    pub on_new_project: Action,
    pub on_no_project: Action,
    pub on_open_github_repo: Rc<dyn Fn(GithubRepo)>,
    pub on_refresh_github_repos: Action,
    pub on_connect_github: Action,
    pub on_select_branch: StringAction,
    pub on_new_worktree: Action,
}

impl WorkspaceFooter {
    pub fn view(&self) -> View {
        let selected_project = self
            .selected_project_id
            .as_deref()
            .and_then(|id| self.projects.iter().find(|project| project.id == id));
        let project_label = if let Some(name) = &self.repo_cloning {
            // The menu closes on tap, so this chip is the only place the
            // running clone is visible.
            format!("Cloning {name}…")
        } else {
            selected_project
                .map(|project| project.name.clone())
                .unwrap_or_else(|| "No project".to_owned())
        };
        let project_trigger = row()
            .id("workspace-project-chip")
            .h(28.)
            .px(10.)
            .rounded(7.)
            .gap(6.)
            .items_center()
            .when(!self.project_locked && self.project_menu_open.get(), |v| {
                v.bg(token("console.overlay_strong"))
            })
            .hover(|v| v.bg(token("console.overlay")))
            .text_size(11.)
            .text_color(token("console.text_secondary"))
            .child(app_icon(
                if self.project_locked {
                    IconName::Lock
                } else {
                    IconName::Folder
                },
                12.,
            ))
            .child(text(project_label).truncate().max_w(190.));

        let project_control: View = if self.project_locked {
            project_trigger
        } else {
            let mut rows = project_menu_section(
                &self.projects,
                self.selected_project_id.clone(),
                false,
                &self.on_select_project.clone(),
                Some(&ProjectMenuExtras {
                    on_new_project: self.on_new_project.clone(),
                    on_no_project: self.on_no_project.clone(),
                    none_selected: self.selected_project_id.is_none(),
                }),
            );
            rows.extend(github_menu_section(
                self.github_repos.clone(),
                self.github_repos_loading,
                self.github_repos_error.is_some(),
                {
                    let on_open = self.on_open_github_repo.clone();
                    move |repo| on_open(repo)
                },
                self.on_refresh_github_repos.clone(),
                self.on_connect_github.clone(),
            ));
            popover(
                "workspace-project-menu",
                self.project_menu_open.clone(),
                project_trigger,
            )
            .child(menu_rows(rows))
        };

        // The branch chip is a plain label until there is a project to read a
        // repository from — opening a picker with nothing to pick is noise.
        let current_branch = self
            .branches
            .iter()
            .find(|branch| branch.current)
            .map(|branch| branch.name.clone());
        let branch_enabled = selected_project.is_some()
            && self.branch_loaded
            && self.is_git_repository
            && !self.branch_pending
            && !self.branches.is_empty();
        let branch_label = if self.branch_pending {
            "Switching…".to_owned()
        } else if selected_project.is_none() {
            "No branch".to_owned()
        } else if !self.branch_loaded {
            "Loading…".to_owned()
        } else if !self.is_git_repository {
            "No Git repository".to_owned()
        } else if self.branches.is_empty() || current_branch.is_none() {
            "No branch".to_owned()
        } else {
            current_branch.unwrap_or_default()
        };
        let branch_trigger = row()
            .id("workspace-branch-chip")
            .h(28.)
            .px(10.)
            .rounded(7.)
            .gap(6.)
            .items_center()
            .when(branch_enabled && self.branch_menu_open.get(), |v| {
                v.bg(token("console.overlay_strong"))
            })
            .hover(|v| v.bg(token("console.overlay")))
            .text_size(11.)
            .text_color(token("console.text_secondary"))
            .child(app_icon(IconName::GitBranch, 12.))
            .child(text(branch_label).truncate().max_w(200.));
        let branch_control: View = if branch_enabled {
            let branches = self.branches.clone();
            let on_select_branch = self.on_select_branch.clone();
            let on_new_worktree = self.on_new_worktree.clone();
            let menu_open = self.branch_menu_open.clone();
            let menu_open2 = self.branch_menu_open.clone();
            let on_pick: StringAction = Rc::new(move |name| {
                menu_open.set(false);
                on_select_branch(name);
            });
            let rows = branch_menu_section(
                &branches,
                |branch: &console_core::GitBranchInfo| branch.current,
                &on_pick,
                false,
                &[],
                Some((
                    Rc::new(move || {
                        menu_open2.set(false);
                        on_new_worktree();
                    }),
                    "New worktree…",
                )),
            );
            popover(
                "workspace-branch-menu",
                self.branch_menu_open.clone(),
                branch_trigger,
            )
            .child(menu_rows(rows))
        } else {
            branch_trigger
        };

        let usage_meter = UsageMeter {
            usage_report: self.usage_report.clone(),
            context_snapshot: self.context_snapshot.clone(),
            open: self.usage_open.clone(),
            is_loading: self.usage_loading,
        };

        row()
            .id("workspace-footer")
            .w_full()
            .px(20.)
            .pt(4.)
            .pb(8.)
            .bg(token("console.composer"))
            .child(
                row()
                    .w_full()
                    .max_w(768.)
                    .h(28.)
                    .pl(10.)
                    .pr(10.)
                    .items_center()
                    .gap(2.)
                    .text_size(11.)
                    .child(project_control)
                    .child(branch_control)
                    .child(div().grow())
                    .child(usage_meter.view()),
            )
    }
}

/// One usage tone; the shared `UsageTone` enum is not a dependency of this
/// crate, so the three tones map to the local color helpers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageTone {
    Normal,
    Warning,
    Danger,
}

fn usage_tone_color(tone: UsageTone) -> Themed<Color> {
    match tone {
        UsageTone::Normal => gauge(),
        UsageTone::Warning => warning(),
        UsageTone::Danger => danger(),
    }
}

fn context_tone(percent: f64, threshold_ratio: f64) -> UsageTone {
    if percent >= threshold_ratio * 100.0 {
        UsageTone::Danger
    } else if percent >= threshold_ratio * 60.0 {
        UsageTone::Warning
    } else {
        UsageTone::Normal
    }
}

fn limit_tone(status: &str, percent: f64) -> UsageTone {
    match status {
        "exhausted" => UsageTone::Danger,
        "warning" => UsageTone::Warning,
        _ => {
            if percent >= 90.0 {
                UsageTone::Danger
            } else if percent >= 70.0 {
                UsageTone::Warning
            } else {
                UsageTone::Normal
            }
        }
    }
}

fn ring_tone(percent: f64) -> UsageTone {
    if percent >= 90.0 {
        UsageTone::Danger
    } else if percent >= 70.0 {
        UsageTone::Warning
    } else {
        UsageTone::Normal
    }
}

fn resolve_used_percent(limit: &UsageLimit) -> f64 {
    let Some(amount) = limit.amount.as_ref() else {
        return 0.0;
    };
    if let Some(percent) = amount.used_percent {
        return percent.clamp(0.0, 100.0);
    }
    if let Some(fraction) = amount.used_fraction {
        return (fraction * 100.0).clamp(0.0, 100.0);
    }
    if let (Some(used), Some(limit_val)) = (amount.used, amount.limit)
        && limit_val > 0.0
    {
        return (used * 100.0 / limit_val).clamp(0.0, 100.0);
    }
    if amount.unit == "percent"
        && let Some(used) = amount.used
    {
        return used.clamp(0.0, 100.0);
    }
    if let Some(remaining_frac) = amount.remaining_fraction {
        return ((1.0 - remaining_frac) * 100.0).clamp(0.0, 100.0);
    }
    0.0
}

/// `format_usage_value` local copy: used/limit with a unit suffix, falling
/// back to a plain percentage.
fn format_usage_value(used: Option<f64>, limit: Option<f64>, unit: &str, percent: f64) -> String {
    fn number(value: f64, unit: &str) -> String {
        match unit {
            "tokens" if value >= 1_000_000.0 => format!("{:.1}M", value / 1_000_000.0),
            "tokens" if value >= 1_000.0 => format!("{:.0}k", value / 1_000.0),
            "usd" => format!("${value:.2}"),
            "percent" => format!("{value:.0}%"),
            _ => {
                if value.fract() == 0.0 {
                    format!("{value}")
                } else {
                    format!("{value:.1}")
                }
            }
        }
    }
    match (used, limit) {
        (Some(used), Some(limit)) if limit > 0.0 => {
            format!("{} / {}", number(used, unit), number(limit, unit))
        }
        (Some(used), _) => format!("{} used", number(used, unit)),
        _ => format!("{percent:.0}%"),
    }
}

/// The usage meter: a small gauge in the workspace footer showing the active
/// provider's rate-limit occupancy, opening a [`UsagePanel`] popover. The
/// GPUI `ring_chart` primitive has no zgx counterpart, so the gauge renders
/// the occupancy percent as text tinted by the ring tone.
pub struct UsageMeter {
    pub usage_report: Option<UsageReport>,
    pub context_snapshot: Option<ContextSnapshot>,
    pub open: Signal<bool>,
    pub is_loading: bool,
}

impl UsageMeter {
    pub fn new(
        usage_report: Option<UsageReport>,
        context_snapshot: Option<ContextSnapshot>,
        open: Signal<bool>,
        is_loading: bool,
    ) -> Self {
        Self {
            usage_report,
            context_snapshot,
            open,
            is_loading,
        }
    }

    /// The percent the gauge shows: context-window occupancy when known,
    /// falling back to the primary quota limit otherwise.
    pub fn percent(&self) -> Option<f64> {
        self.context_snapshot
            .as_ref()
            .map(|snapshot| snapshot.percent_used.clamp(0.0, 100.0))
            .or_else(|| {
                self.usage_report
                    .as_ref()
                    .and_then(|report| report.limits.first())
                    .map(resolve_used_percent)
            })
    }

    pub fn view(&self) -> View {
        let percent = self.percent();
        let fill_color = percent.map_or_else(
            || token("console.border").into(),
            |p| usage_tone_color(ring_tone(p)),
        );
        let trigger = row()
            .id("usage-meter-button")
            .h(22.)
            .px(6.)
            .rounded(5.)
            .items_center()
            .justify_center()
            .when(self.open.get(), |v| v.bg(token("console.overlay_strong")))
            .hover(|v| v.bg(token("console.overlay")))
            .child(
                text(match percent {
                    Some(percent) => format!("{percent:.0}%"),
                    None => "–".to_string(),
                })
                .text_size(10.)
                .font_weight(600)
                .text_color(fill_color),
            );
        popover("usage-meter", self.open.clone(), trigger).child(
            UsagePanel {
                usage_report: self.usage_report.clone(),
                context_snapshot: self.context_snapshot.clone(),
                is_loading: self.is_loading,
            }
            .view(),
        )
    }
}

// ---------------------------------------------------------------------------
// usage_panel.rs
// ---------------------------------------------------------------------------

/// The usage panel: a dropdown showing detailed quota limits for the active
/// provider — one meter bar per limit, with reset times and status colors.
/// `context_tone` / `limit_tone` map to the local [`UsageTone`] helpers.
pub struct UsagePanel {
    pub usage_report: Option<UsageReport>,
    pub context_snapshot: Option<ContextSnapshot>,
    pub is_loading: bool,
}

fn meter_bar(percent: f64, fill_color: Themed<Color>) -> View {
    let fraction = ((percent / 100.0).clamp(0.0, 1.0) as f32).max(0.015);
    row()
        .id("usage-meter-bar")
        .h(3.)
        .w_full()
        .shrink_0()
        .rounded(999.)
        .bg(token("console.overlay_strong"))
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(384. * fraction)
                .rounded(999.)
                .bg(fill_color),
        )
}

impl UsagePanel {
    pub fn new(
        usage_report: Option<UsageReport>,
        context_snapshot: Option<ContextSnapshot>,
        is_loading: bool,
    ) -> Self {
        Self {
            usage_report,
            context_snapshot,
            is_loading,
        }
    }

    pub fn view(&self) -> View {
        let mut panel = column()
            .id("usage-panel")
            .w(320.)
            .p(14.)
            .rounded(10.)
            .border_1()
            .border_color(token("console.border"))
            .bg(token("console.raised"))
            .gap(12.)
            .text_size(12.5);

        // Section 1: context occupancy.
        panel = panel.child(
            row()
                .items_center()
                .justify_between()
                .child(
                    text("Context")
                        .font_weight(600)
                        .text_color(token("console.text")),
                )
                .children(self.context_snapshot.as_ref().map(|snapshot| {
                    text(snapshot.used_vs_window())
                        .shrink_0()
                        .text_size(12.)
                        .text_color(token("console.text_secondary"))
                })),
        );
        if let Some(snapshot) = &self.context_snapshot {
            let percent = snapshot.percent_used.clamp(0.0, 100.0);
            panel = panel.child(meter_bar(
                percent,
                usage_tone_color(context_tone(percent, snapshot.threshold_ratio)),
            ));
        } else {
            panel = panel.child(
                text("Context usage unavailable.")
                    .text_size(12.)
                    .text_color(token("console.text_tertiary")),
            );
        }

        // Divider, then section 2: provider quota limits.
        panel = panel.child(
            column()
                .gap(10.)
                .pt(8.)
                .border_1()
                .border_color(token("console.border"))
                .child(
                    text("Usage Limits")
                        .font_weight(600)
                        .text_color(token("console.text")),
                )
                .children(self.quota_body()),
        );
        panel
    }

    /// Quota section body: loading / empty states or one row per limit.
    fn quota_body(&self) -> Vec<View> {
        if self.is_loading && self.usage_report.is_none() {
            return vec![
                row()
                    .py(12.)
                    .items_center()
                    .justify_center()
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(text("Loading usage data…")),
            ];
        }
        let Some(report) = &self.usage_report else {
            return vec![
                row()
                    .py(12.)
                    .items_center()
                    .justify_center()
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(text("No quota limits reported for this provider.")),
            ];
        };
        if report.limits.is_empty() {
            return vec![
                row()
                    .py(12.)
                    .items_center()
                    .justify_center()
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(text("No active rate limit windows.")),
            ];
        }
        report.limits.iter().map(render_limit_row).collect()
    }
}

fn render_limit_row(limit: &UsageLimit) -> View {
    let percent = resolve_used_percent(limit);
    let status_color = usage_tone_color(limit_tone(limit.status.as_deref().unwrap_or(""), percent));
    let reset_label = limit
        .window
        .as_ref()
        .and_then(|window| window.reset_label.as_ref())
        .cloned();
    let value_label = match limit.amount.as_ref() {
        Some(amount) => format_usage_value(amount.used, amount.limit, &amount.unit, percent),
        None => format!("{percent:.0}%"),
    };
    let mut header = row()
        .items_center()
        .justify_between()
        .gap(8.)
        .child(
            text(limit.label.clone())
                .grow()
                .min_w(0.)
                .truncate()
                .text_color(token("console.text")),
        )
        .child(
            text(value_label)
                .shrink_0()
                .text_size(12.)
                .text_color(token("console.text_secondary")),
        );
    if let Some(reset_label) = reset_label {
        header = header.child(
            text(reset_label)
                .shrink_0()
                .text_size(11.5)
                .text_color(token("console.text_tertiary")),
        );
    }
    column()
        .gap(7.)
        .child(header)
        .child(meter_bar(percent, status_color))
}

// ---------------------------------------------------------------------------
// image_viewer.rs
// ---------------------------------------------------------------------------

/// Zoom floor and ceiling, relative to fit-to-window (1.0).
pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 8.0;
/// What one wheel notch or pinch step multiplies the zoom by.
pub const VIEWER_STEP: f32 = 1.12;

/// Zoom and pan for one open viewer. Reset every time a new image opens.
/// The GPUI version also tracked the live drag gesture; zgx has no mouse-move
/// stream here, so the drag half is a seam — callers drive `zoom_by` and
/// `toggle_actual_size` and keep `pan` themselves via [`ImageViewerState::pan`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImageViewerState {
    /// Zoom relative to fit-to-window.
    pub zoom: f32,
    /// "Actual size" mode: zoom to one image pixel per logical point.
    pub actual_size: bool,
    /// Pan offset while zoomed in.
    pub pan: (f32, f32),
}

impl ImageViewerState {
    pub fn new() -> Self {
        Self::default()
    }

    /// The zoom this state asks for, given how much the image had to shrink
    /// to fit the window.
    pub fn effective_zoom(&self, fit: f32) -> f32 {
        if !self.actual_size {
            return self.zoom;
        }
        if fit <= 0.0 {
            return 1.0;
        }
        (1.0 / fit).clamp(MIN_ZOOM, MAX_ZOOM)
    }

    /// Multiply the zoom, keeping it inside the allowed range. `base` is the
    /// effective zoom in force. Returns whether anything changed.
    pub fn zoom_by(&mut self, base: f32, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let next = (base * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        if next == self.zoom && !self.actual_size {
            return false;
        }
        self.zoom = next;
        self.actual_size = false;
        // Collapsing back to fit should recenter rather than keep an offset.
        if next <= 1.0 {
            self.pan = (0.0, 0.0);
        }
        true
    }

    /// Jump between fit-to-window and actual size, the double-click gesture.
    pub fn toggle_actual_size(&mut self) {
        let zoomed_in = self.actual_size || self.zoom > 1.0 + f32::EPSILON;
        self.actual_size = !zoomed_in;
        self.zoom = 1.0;
        self.pan = (0.0, 0.0);
    }

    /// Pan while zoomed in, clamped by the caller to the overflow slack.
    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        self.pan = (self.pan.0 + dx, self.pan.1 + dy);
    }
}

/// The scale that fits an image inside a frame without ever enlarging it, so
/// an image smaller than the window opens at its own size instead of
/// stretched. Ported arithmetic-for-arithmetic from the GPUI original.
pub fn fit_scale(frame: (f32, f32), image: (f32, f32)) -> f32 {
    if image.0 <= 0.0 || image.1 <= 0.0 {
        return 1.0;
    }
    (frame.0 / image.0).min(frame.1 / image.1).min(1.0)
}

/// Where the image paints: centered in the frame, scaled by `fit * zoom`,
/// then panned. The pan is clamped per axis so the image can never be dragged
/// out of reach: an axis that still fits stays centered, and an axis that
/// overflows stops at its own edge.
pub fn image_bounds(
    frame: (f32, f32),
    image: (f32, f32),
    fit: f32,
    zoom: f32,
    pan: (f32, f32),
) -> (f32, f32, f32, f32) {
    let scale = fit * zoom;
    let natural = (image.0 * scale, image.1 * scale);
    let slack_x = (natural.0 - frame.0) / 2.0;
    let slack_y = (natural.1 - frame.1) / 2.0;
    let pan_x = if slack_x > 0.0 {
        pan.0.clamp(-slack_x, slack_x)
    } else {
        0.0
    };
    let pan_y = if slack_y > 0.0 {
        pan.1.clamp(-slack_y, slack_y)
    } else {
        0.0
    };
    (
        (frame.0 - natural.0) / 2.0 + pan_x,
        (frame.1 - natural.1) / 2.0 + pan_y,
        natural.0,
        natural.1,
    )
}

/// Fullscreen image viewer: a scrim with the image painted by a canvas —
/// checkerboard under transparent artwork, fit-to-window by default. Wheel
/// zoom and drag pan are GPUI window events with no zgx counterpart; the
/// owner drives [`ImageViewerState`] and repaints through its own input path.
pub struct ImageViewerModal {
    image: Arc<zgx::image::ImageData>,
    alt: String,
    state: Signal<ImageViewerState>,
    on_close: Option<Action>,
}

impl ImageViewerModal {
    pub fn new(
        image: Arc<zgx::image::ImageData>,
        alt: impl Into<String>,
        state: Signal<ImageViewerState>,
        on_close: impl Fn() + 'static,
    ) -> Self {
        Self {
            image,
            alt: alt.into(),
            state,
            on_close: Some(Rc::new(on_close)),
        }
    }

    pub fn view(&self) -> View {
        let state = self.state.clone();
        let image = self.image.clone();
        let alt = self.alt.clone();
        let on_close = self.on_close.clone().unwrap_or_else(|| Rc::new(|| {}));
        let painted_state = state.clone();
        column()
            .id("image-viewer-modal")
            .w_full()
            .h_full()
            .grow()
            .bg(rgba(0x000000D9))
            .items_center()
            .justify_center()
            .child(canvas(move |(width, height)| {
                let mut canvas = zgx::canvas::Canvas::new();
                let state = painted_state.get();
                let logical = (image.width() as f32, image.height() as f32);
                let padded = ((width - 96.).max(1.), (height - 96.).max(1.));
                let fit = fit_scale(padded, logical);
                let zoom = state.effective_zoom(fit);
                let (x, y, w, h) = image_bounds((width, height), logical, fit, zoom, state.pan);
                // Checkerboard behind the visible image rect, so
                // transparent artwork has something behind it.
                let tile = 8.;
                let mut y0 = y.max(0.);
                while y0 < (y + h).min(height) {
                    let mut x0 = x.max(0.);
                    while x0 < (x + w).min(width) {
                        let light = ((x0 / tile) as i64 + (y0 / tile) as i64) % 2 == 0;
                        let color = if light { rgb(0xcccccc) } else { rgb(0xf2f2f2) };
                        canvas.fill(
                            zgx::canvas::Path::rectangle(zgx::scene::Rect::new(
                                x0,
                                y0,
                                tile.min((x + w).min(width) - x0),
                                tile.min((y + h).min(height) - y0),
                            )),
                            color,
                        );
                        x0 += tile;
                    }
                    y0 += tile;
                }
                let image_rect = zgx::scene::Rect::new(x, y, w, h);
                canvas.image(
                    image.clone(),
                    image_rect,
                    zgx::style::ObjectFit::Fill,
                    4.,
                    1.,
                );
                canvas
            }))
            .child(
                row()
                    .id("image-viewer-hint")
                    .absolute()
                    .left(0.)
                    .bottom(16.)
                    .w_full()
                    .justify_center()
                    .text_size(11.)
                    .text_color(rgb(0xbbbbbb))
                    .child(text(format!(
                        "{}  •  scroll to zoom, drag to pan, double-click for actual size",
                        alt
                    ))),
            )
            .child(
                row()
                    .id("image-viewer-close-button")
                    .absolute()
                    .right(20.)
                    .top(20.)
                    .w(32.)
                    .h(32.)
                    .items_center()
                    .justify_center()
                    .rounded(999.)
                    .bg(rgba(0x00000099))
                    .hover(|v| v.bg(rgba(0x000000D9)))
                    .cursor(Cursor::Pointer)
                    .on_click(move || on_close())
                    .text_color(token("console.text"))
                    .child(app_icon(IconName::X, 14.)),
            )
    }
}
