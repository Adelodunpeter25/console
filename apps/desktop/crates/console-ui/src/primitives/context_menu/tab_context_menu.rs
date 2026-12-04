//! The right-click menu on a workspace tab: zoom, split, or move the tab.
//!
//! The tab strip owns the callbacks; this module only decides which entries a
//! tab gets and how they read, like the other menus in this folder.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Styled, Window,
};

use crate::primitives::IconName;
use crate::primitives::menu::{ContextMenuHandle, MenuItem, context_menu};
use crate::workspace::WorkspaceTabMenuAction;

/// The entries a tab's menu offers, in order.
///
/// - Zoom is offered when there are other panes to hide, or to bring back.
/// - Splits need a sibling tab: splitting a pane's only tab would empty the
///   pane, which then closes, leaving the layout as it was.
/// - Move to center needs a chat pane that is not this one.
/// - Split up / down are terminal-only, like their drop zones.
pub fn tab_menu_actions(
    tab: &console_core::WorkspaceTabConfig,
    pane_id: &str,
    pane_tab_count: usize,
    chat_pane_id: Option<&str>,
    can_zoom: bool,
) -> Vec<WorkspaceTabMenuAction> {
    let mut actions = Vec::new();
    if can_zoom {
        actions.push(WorkspaceTabMenuAction::ToggleZoom);
    }
    let can_split = pane_tab_count > 1;
    if can_split {
        actions.push(WorkspaceTabMenuAction::SplitRight);
        actions.push(WorkspaceTabMenuAction::SplitLeft);
    }
    if chat_pane_id.is_some_and(|chat| chat != pane_id) {
        actions.push(WorkspaceTabMenuAction::MoveToCenter);
    }
    if can_split && matches!(tab, console_core::WorkspaceTabConfig::Terminal { .. }) {
        actions.push(WorkspaceTabMenuAction::SplitUp);
        actions.push(WorkspaceTabMenuAction::SplitDown);
    }
    actions
}

fn menu_item(
    action: WorkspaceTabMenuAction,
    zoomed: bool,
    on_pick: impl Fn(&mut Window, &mut App) + 'static,
) -> MenuItem {
    let (label, icon) = match action {
        WorkspaceTabMenuAction::ToggleZoom if zoomed => ("Exit Zoom", IconName::Minimize),
        WorkspaceTabMenuAction::ToggleZoom => ("Zoom", IconName::Maximize),
        WorkspaceTabMenuAction::SplitRight => ("Split Right", IconName::PanelRight),
        WorkspaceTabMenuAction::SplitLeft => ("Split Left", IconName::PanelLeft),
        WorkspaceTabMenuAction::MoveToCenter => ("Move to Center", IconName::Frame),
        WorkspaceTabMenuAction::SplitUp => ("Split Up", IconName::ArrowUp),
        WorkspaceTabMenuAction::SplitDown => ("Split Down", IconName::ArrowDown),
    };
    MenuItem::new(label, on_pick).icon(icon.path())
}

/// Attach the tab menu to a tab. `id` must be unique per tab. A tab with no
/// entries is returned as it is.
pub fn tab_context_menu<E>(
    element: E,
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut App,
    actions: Vec<WorkspaceTabMenuAction>,
    zoomed: bool,
    on_pick: Rc<dyn Fn(WorkspaceTabMenuAction, &mut Window, &mut App)>,
) -> AnyElement
where
    E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
    if actions.is_empty() {
        return element.into_any_element();
    }
    let id: ElementId = id.into();
    let handle = window
        .use_keyed_state(id.clone(), cx, |_, cx| ContextMenuHandle::new(cx))
        .read(cx)
        .clone();
    context_menu(element, id, &handle, move |_| {
        let mut items = Vec::new();
        for (index, &action) in actions.iter().enumerate() {
            let on_pick = on_pick.clone();
            items.push(menu_item(action, zoomed, move |window, cx| {
                on_pick(action, window, cx)
            }));
            if index == 0 && action == WorkspaceTabMenuAction::ToggleZoom && actions.len() > 1 {
                items.push(MenuItem::Separator);
            }
        }
        items
    })
}
