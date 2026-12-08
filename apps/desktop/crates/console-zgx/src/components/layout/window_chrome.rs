use zgx::{
    compose::{View, prelude::*},
    cursor::Cursor,
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::Action1;

const CLIENT_FRAME_INSET: f32 = 10.0;
const CLIENT_FRAME_ROUNDING: f32 = 10.0;

/// Which window edges the platform's own frame supplies, mirroring GPUI's
/// `Tiling`. A tiled edge draws no border, rounding or resize handles.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowTiling {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

impl WindowTiling {
    pub fn is_tiled(&self) -> bool {
        self.top || self.bottom || self.left || self.right
    }
}

pub enum WindowControlSide {
    Left,
    Right,
}

/// One client-drawn window control, standing in for GPUI's platform
/// `WindowButton` (`Maximize` renders as `Restore` while maximized).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowControlButton {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// Wrap window content in the client-side decoration frame for Wayland: an
/// inset backdrop, rounded client frame, shadow on the untiled edges, and
/// resize handles along every untiled edge. On a server-decorated window pass
/// [`WindowTiling::default`] with `client_decorations: false` for a
/// transparent pass-through.
///
/// zgx has no `start_window_resize`, so each handle reports its edge through
/// `on_resize`; the caller binds it to the window API it has.
pub fn render_window_frame(
    content: View,
    tiling: WindowTiling,
    client_decorations: bool,
    is_dark: bool,
    on_resize: Action1<ResizeEdge>,
) -> View {
    let inset = CLIENT_FRAME_INSET;
    let rounding = CLIENT_FRAME_ROUNDING;

    if !client_decorations {
        return content;
    }

    let frame = column()
        .relative()
        .w_full()
        .h_full()
        .rounded_corners(zgx::decoration::Corners {
            top_left: if !(tiling.top || tiling.left) {
                rounding
            } else {
                0.
            },
            top_right: if !(tiling.top || tiling.right) {
                rounding
            } else {
                0.
            },
            bottom_right: if !(tiling.bottom || tiling.right) {
                rounding
            } else {
                0.
            },
            bottom_left: if !(tiling.bottom || tiling.left) {
                rounding
            } else {
                0.
            },
        })
        .border(1.)
        .border_color(token("console.border"))
        .when(!tiling.is_tiled(), |f| {
            f.shadow(zgx::scene::BoxShadow {
                offset: zgx::scene::Transform { x: 0., y: 0. },
                blur_radius: inset / 2.,
                spread: 0.,
                color: zgx::scene::Color(0, 0, 0, if is_dark { 128 } else { 64 }),
            })
        })
        .child(content);

    let mut backdrop = column()
        .id("client-window-backdrop")
        .relative()
        .w_full()
        .h_full()
        .pt(if !tiling.top { inset } else { 0. })
        .pb(if !tiling.bottom { inset } else { 0. })
        .pl(if !tiling.left { inset } else { 0. })
        .pr(if !tiling.right { inset } else { 0. })
        .child(frame);

    // Resize handles: GPUI also starts the platform resize from here; zgx
    // reports the edge instead.
    if !tiling.is_tiled() {
        for edge in all_resize_edges(tiling) {
            backdrop = backdrop.child(client_resize_handle(edge, inset, on_resize.clone()));
        }
    }
    backdrop
}

fn all_resize_edges(tiling: WindowTiling) -> Vec<ResizeEdge> {
    let mut handles = Vec::with_capacity(8);
    if !tiling.top {
        handles.push(ResizeEdge::Top);
    }
    if !tiling.bottom {
        handles.push(ResizeEdge::Bottom);
    }
    if !tiling.left {
        handles.push(ResizeEdge::Left);
    }
    if !tiling.right {
        handles.push(ResizeEdge::Right);
    }
    if !tiling.top && !tiling.left {
        handles.push(ResizeEdge::TopLeft);
    }
    if !tiling.top && !tiling.right {
        handles.push(ResizeEdge::TopRight);
    }
    if !tiling.bottom && !tiling.left {
        handles.push(ResizeEdge::BottomLeft);
    }
    if !tiling.bottom && !tiling.right {
        handles.push(ResizeEdge::BottomRight);
    }
    handles
}

/// A window edge a resize handle can sit along.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResizeEdge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

fn client_resize_handle(edge: ResizeEdge, inset: f32, on_resize: Action1<ResizeEdge>) -> View {
    let (id, handle): (&'static str, View) = match edge {
        ResizeEdge::Top => (
            "client-resize-top",
            div()
                .absolute()
                .top(0.)
                .left(inset)
                .right(inset)
                .h(inset)
                .cursor(Cursor::NsResize),
        ),
        ResizeEdge::Bottom => (
            "client-resize-bottom",
            div()
                .absolute()
                .bottom(0.)
                .left(inset)
                .right(inset)
                .h(inset)
                .cursor(Cursor::NsResize),
        ),
        ResizeEdge::Left => (
            "client-resize-left",
            div()
                .absolute()
                .top(inset)
                .bottom(inset)
                .left(0.)
                .w(inset)
                .cursor(Cursor::EwResize),
        ),
        ResizeEdge::Right => (
            "client-resize-right",
            div()
                .absolute()
                .top(inset)
                .bottom(inset)
                .right(0.)
                .w(inset)
                .cursor(Cursor::EwResize),
        ),
        ResizeEdge::TopLeft => (
            "client-resize-top-left",
            div()
                .absolute()
                .top(0.)
                .left(0.)
                .w(inset)
                .h(inset)
                .cursor(Cursor::NwseResize),
        ),
        ResizeEdge::TopRight => (
            "client-resize-top-right",
            div()
                .absolute()
                .top(0.)
                .right(0.)
                .w(inset)
                .h(inset)
                .cursor(Cursor::NeswResize),
        ),
        ResizeEdge::BottomLeft => (
            "client-resize-bottom-left",
            div()
                .absolute()
                .bottom(0.)
                .left(0.)
                .w(inset)
                .h(inset)
                .cursor(Cursor::NeswResize),
        ),
        ResizeEdge::BottomRight => (
            "client-resize-bottom-right",
            div()
                .absolute()
                .bottom(0.)
                .right(0.)
                .w(inset)
                .h(inset)
                .cursor(Cursor::NwseResize),
        ),
    };

    handle.id(id).on_click(move || on_resize(edge))
}

/// The client-drawn window controls for one side of the title bar, as the GPUI
/// `render_client_window_controls` draws them on Linux. zgx exposes no button
/// layout or window-control query, so the caller passes the buttons that
/// belong on `side`, whether the window is maximized, and one callback that
/// performs the platform action.
///
/// Returns `None` when the side has no buttons, as the GPUI port does.
pub fn render_client_window_controls(
    side: WindowControlSide,
    buttons: &[Option<WindowControlButton>],
    is_maximized: bool,
    on_activate: Action1<WindowControlButton>,
) -> Option<View> {
    let buttons = match side {
        WindowControlSide::Left => buttons.to_vec(),
        WindowControlSide::Right => buttons.to_vec(),
    };
    if buttons.iter().all(Option::is_none) {
        return None;
    }

    Some(
        row()
            .id(match side {
                WindowControlSide::Left => "client-window-controls-left",
                WindowControlSide::Right => "client-window-controls-right",
            })
            .h_full()
            .shrink_0()
            .px(10.)
            .items_center()
            .gap(8.)
            .children(
                buttons
                    .into_iter()
                    .flatten()
                    .map(|button| client_window_button(button, is_maximized, on_activate.clone())),
            ),
    )
}

fn client_window_button(
    button: WindowControlButton,
    is_maximized: bool,
    on_activate: Action1<WindowControlButton>,
) -> View {
    let (id, icon_name) = match button {
        WindowControlButton::Minimize => ("client-window-minimize", IconName::WindowMinimize),
        WindowControlButton::Maximize | WindowControlButton::Restore if is_maximized => {
            ("client-window-restore", IconName::WindowRestore)
        }
        WindowControlButton::Maximize | WindowControlButton::Restore => {
            ("client-window-maximize", IconName::WindowMaximize)
        }
        WindowControlButton::Close => ("client-window-close", IconName::X),
    };

    row()
        .id(id)
        .w(26.)
        .h(26.)
        .shrink_0()
        .rounded(13.)
        .items_center()
        .justify_center()
        .text_color(token("console.text_secondary"))
        .hover(|style| {
            if button == WindowControlButton::Close {
                style.bg(token("console.badge"))
            } else {
                style.bg(token("console.overlay"))
            }
        })
        .active(|style| style.bg(token("console.overlay_strong")))
        .child(app_icon(icon_name, 14.))
        .on_click(move || on_activate(button))
}
