//! The workspace drag model: where a tab is dropped, what its context menu can
//! do, the in-flight drag with its cancel epoch, and the chip shown under the
//! pointer while dragging.

use std::sync::atomic::{AtomicU64, Ordering};

use zgx::{
    compose::{View, prelude::*},
    scene::{BoxShadow, Color, Transform},
    theme::token,
};

use console_core::WorkspaceTabConfig;

// ---------------------------------------------------------------------------
// Drag model (GPUI `workspace/drag.rs`)
// ---------------------------------------------------------------------------

static DRAG_CANCEL_EPOCH: AtomicU64 = AtomicU64::new(0);

/// Invalidate every workspace drag currently in flight. The drop handler also
/// checks the epoch; this prevents a drop queued just after Escape from
/// mutating the workspace.
#[allow(dead_code)]
pub fn cancel_workspace_drags() {
    DRAG_CANCEL_EPOCH.fetch_add(1, Ordering::Relaxed);
}

/// Where a dragged tab is dropped relative to an existing pane.
///
/// `SplitTop`/`SplitBottom` are terminal-only (stacked rows cramp chat and
/// file content); the drop handler no-ops for any other tab type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceDropAction {
    SplitLeft,
    SplitTop,
    AddTab,
    SplitRight,
    SplitBottom,
}

impl WorkspaceDropAction {
    /// The overlay's label, as the GPUI drop zones render it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::SplitLeft => "Split left",
            Self::SplitTop => "Split top (terminals)",
            Self::AddTab => "Add tab",
            Self::SplitRight => "Split right",
            Self::SplitBottom => "Split bottom (terminals)",
        }
    }
}

/// What the tab right-click menu can do with a tab. These mirror the drop
/// zones, so each is an alternative to a precise drag.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceTabMenuAction {
    /// Make the pane fill the workspace, or bring the other panes back.
    ToggleZoom,
    SplitRight,
    SplitLeft,
    /// Move the tab into the pane that holds the chat, as another tab there.
    MoveToCenter,
    /// Stack the terminal above its pane. Terminals only.
    SplitUp,
    /// Stack the terminal below its pane. Terminals only.
    SplitDown,
}

impl WorkspaceTabMenuAction {
    /// The drop action a menu choice performs, or `None` for choices that are
    /// not a move. `MoveToCenter` adds the tab to the chat's pane, so the
    /// caller resolves which pane that is.
    pub fn drop_action(self) -> Option<WorkspaceDropAction> {
        Some(match self {
            Self::ToggleZoom => return None,
            Self::SplitRight => WorkspaceDropAction::SplitRight,
            Self::SplitLeft => WorkspaceDropAction::SplitLeft,
            Self::MoveToCenter => WorkspaceDropAction::AddTab,
            Self::SplitUp => WorkspaceDropAction::SplitTop,
            Self::SplitDown => WorkspaceDropAction::SplitBottom,
        })
    }

    /// The menu entry's label, as the GPUI tab menu renders it.
    pub(crate) fn label(self, zoomed: bool) -> &'static str {
        match self {
            Self::ToggleZoom if zoomed => "Exit Zoom",
            Self::ToggleZoom => "Zoom",
            Self::SplitRight => "Split Right",
            Self::SplitLeft => "Split Left",
            Self::MoveToCenter => "Move to Center",
            Self::SplitUp => "Split Up",
            Self::SplitDown => "Split Down",
        }
    }
}

/// A tab being dragged toward another workspace pane.
#[derive(Clone, Debug)]
pub struct WorkspaceDrag {
    pub tab: WorkspaceTabConfig,
    /// `None` means the tab originated in the sidebar rather than another pane.
    pub source_pane_id: Option<String>,
    cancel_epoch: u64,
}

impl WorkspaceDrag {
    pub fn new(tab: WorkspaceTabConfig, source_pane_id: Option<String>) -> Self {
        Self {
            tab,
            source_pane_id,
            cancel_epoch: DRAG_CANCEL_EPOCH.load(Ordering::Relaxed),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_epoch != DRAG_CANCEL_EPOCH.load(Ordering::Relaxed)
    }
}

/// Whether a drag may land in a zone of `action`: terminal-only zones reject
/// every other tab, mirroring the GPUI drop zones' `can_drop`.
pub(crate) fn drop_zone_accepts(action: WorkspaceDropAction, drag: &WorkspaceDrag) -> bool {
    match action {
        WorkspaceDropAction::SplitTop | WorkspaceDropAction::SplitBottom => {
            matches!(drag.tab, WorkspaceTabConfig::Terminal { .. })
        }
        _ => true,
    }
}

/// The lightweight chip shown under the pointer during a workspace drag
/// (GPUI's `WorkspaceDragPreview`).
pub(crate) fn drag_preview(title: &str) -> View {
    div()
        .px(10.)
        .py(6.)
        .rounded(6.)
        .border(1.)
        .border_color(token("console.border"))
        .bg(token("console.raised"))
        .shadow(BoxShadow {
            color: Color(0, 0, 0, 70),
            offset: Transform { x: 0., y: 4. },
            blur_radius: 16.,
            spread: 0.,
        })
        .text_size(12.)
        .text_color(token("console.text"))
        .child(title.to_owned())
}
