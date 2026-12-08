//! The workspace's tab strip for one leaf pane, ported from GPUI
//! `workspace/tab_bar.rs`.

use std::{collections::HashSet, rc::Rc};

use console_core::{LeafPaneNode, WorkspaceTabConfig};
use zgx::{
    compose::{View, prelude::*},
    cursor::Cursor,
    input::{EventPhase, InputEvent, PointerButton},
    reactive::Signal,
    scene::Insets,
    theme::token,
};

use super::drag::{WorkspaceDrag, WorkspaceTabMenuAction, drag_preview};
use crate::{
    components::primitives::{MenuItem, context_menu as custom_context_menu},
    icons::{FileTypeIcon, IconName, app_icon, file_type_color_icon, provider_app_icon},
};

// ---------------------------------------------------------------------------
// Tab strip (GPUI `workspace/tab_bar.rs`)
// ---------------------------------------------------------------------------

/// Runs a tab-menu choice: (pane id, tab id, action).
pub type TabMenuHandler = Rc<dyn Fn(&str, &str, WorkspaceTabMenuAction)>;

/// A menu entry's action, run when it is picked.
pub type MenuAction = Rc<dyn Fn()>;

/// Supplies a pane's `+` dropdown: the rows to show, keyed by pane id so
/// panes never share a menu.
pub type NewTabMenuProvider = Rc<dyn Fn(&str) -> Option<Vec<(String, MenuAction)>>>;

/// The entries a tab's menu offers, in order.
///
/// - Zoom is offered when there are other panes to hide, or to bring back.
/// - Splits need a sibling tab: splitting a pane's only tab would empty the
///   pane, which then closes, leaving the layout as it was.
/// - Move to center needs a chat pane that is not this one.
/// - Split up / down are terminal-only, like their drop zones.
#[allow(dead_code)]
pub fn tab_menu_actions(
    tab: &WorkspaceTabConfig,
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
    if can_split && matches!(tab, WorkspaceTabConfig::Terminal { .. }) {
        actions.push(WorkspaceTabMenuAction::SplitUp);
        actions.push(WorkspaceTabMenuAction::SplitDown);
    }
    actions
}

/// The tab strip's height, as the GPUI theme's `TABBAR_HEIGHT`.
const TABBAR_HEIGHT: f32 = 38.;

/// The workspace's tab strip for one leaf pane, ported from GPUI
/// `WorkspaceTabBar`. Dragging tabs between panes and the per-type icons come
/// from the desktop app's `WorkspaceTabItem`. Rendered with
/// [`WorkspaceTabBar::render`]; it is a retained view, so the caller
/// re-renders when the pane's model changes.
pub struct WorkspaceTabBar {
    pane: LeafPaneNode,
    is_focused: bool,
    on_select: Rc<dyn Fn(&str, &str)>,
    on_close: Rc<dyn Fn(&str, &str)>,
    can_close_pane: bool,
    on_close_pane: Rc<dyn Fn(&str)>,
    new_tab_menu: Option<NewTabMenuProvider>,
    on_tab_menu: Option<TabMenuHandler>,
    /// The pane holding the chat. A tab already there has nothing to "move to
    /// center".
    chat_pane_id: Option<String>,
    /// There are other panes to hide, so the tab menu offers zoom.
    can_zoom: bool,
    /// This pane is the one filling the workspace.
    zoomed: bool,
    /// Files whose buffer has unsaved edits, so their tab shows a dot in place
    /// of the close button. The desktop app owns the editors, so it computes
    /// this per render rather than the strip reaching into editor state.
    dirty_paths: HashSet<String>,
    /// Set while one of this workspace's tabs is being dragged; the pane's
    /// drop-zone overlay shows only while it is.
    dragging: Signal<bool>,
}

impl WorkspaceTabBar {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        pane: LeafPaneNode,
        is_focused: bool,
        on_select: impl Fn(&str, &str) + 'static,
        on_close: impl Fn(&str, &str) + 'static,
        can_close_pane: bool,
        on_close_pane: impl Fn(&str) + 'static,
        dragging: Signal<bool>,
    ) -> Self {
        Self {
            pane,
            is_focused,
            on_select: Rc::new(on_select),
            on_close: Rc::new(on_close),
            can_close_pane,
            on_close_pane: Rc::new(on_close_pane),
            new_tab_menu: None,
            on_tab_menu: None,
            chat_pane_id: None,
            can_zoom: false,
            zoomed: false,
            dirty_paths: HashSet::new(),
            dragging,
        }
    }

    /// The right-click menu on each tab, and double-click to zoom: zoom,
    /// split right or left, or move the tab to the center pane (the one
    /// holding the chat).
    pub fn with_tab_menu(
        mut self,
        handler: Option<TabMenuHandler>,
        chat_pane_id: Option<String>,
        can_zoom: bool,
        zoomed: bool,
    ) -> Self {
        self.on_tab_menu = handler;
        self.chat_pane_id = chat_pane_id;
        self.can_zoom = can_zoom;
        self.zoomed = zoomed;
        self
    }

    /// The `+` button's dropdown. Called with this pane's id; `None` hides the button.
    pub fn with_new_tab_menu(mut self, provider: Option<NewTabMenuProvider>) -> Self {
        self.new_tab_menu = provider;
        self
    }

    /// Supply the file paths whose buffer is dirty. Those tabs swap their
    /// close button for a dot, and the dot still closes the tab.
    pub fn with_dirty_paths(mut self, dirty_paths: HashSet<String>) -> Self {
        self.dirty_paths = dirty_paths;
        self
    }

    /// A tab's icon, per tab type, as the GPUI strip draws it.
    fn tab_icon(tab: &WorkspaceTabConfig, _is_active: bool) -> View {
        // The GPUI strip tints icons by active state; zgx icons follow the
        // parent's text colour, which the tab already styles.
        match tab {
            WorkspaceTabConfig::Chat { provider, .. } => match provider.as_deref() {
                Some(p) if !p.is_empty() => provider_app_icon(p, 11.),
                _ => app_icon(IconName::ChatRoundLine, 11.),
            },
            WorkspaceTabConfig::Terminal { .. } => app_icon(IconName::Terminal, 11.),
            WorkspaceTabConfig::File { path, .. } | WorkspaceTabConfig::Diff { path, .. } => {
                let name = std::path::Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(path);
                // console-shared's icon table is not a dependency here; the
                // extension doubles as the icon key, falling back to a plain
                // file mark.
                let key = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                let icon = FileTypeIcon::from_key(&key)
                    .filter(|_| key != name.to_ascii_lowercase())
                    .unwrap_or(FileTypeIcon::File);
                file_type_color_icon(icon, 13.)
            }
            WorkspaceTabConfig::Browser { .. } => app_icon(IconName::Globe, 11.),
            WorkspaceTabConfig::Device { .. } => app_icon(IconName::Smartphone, 11.),
            WorkspaceTabConfig::Computer { .. } => app_icon(IconName::Computer, 11.),
            WorkspaceTabConfig::FileTree { .. } => app_icon(IconName::Folder, 11.),
            WorkspaceTabConfig::ChangesReview { .. } => app_icon(IconName::FileDiff, 11.),
            WorkspaceTabConfig::Settings { .. } => app_icon(IconName::Settings, 11.),
        }
    }

    /// Build the strip. A `component`, so it owns its scroll-offset signal.
    pub fn render(self) -> View {
        component(move |cx| {
            let scroll_offset = cx.state(0.);
            let pane_id = self.pane.id.clone();
            let active_id = self.pane.active_tab_id.clone();
            let pane_focused = self.is_focused;
            let on_sel = self.on_select;
            let on_cls = self.on_close;
            let can_close_pane = self.can_close_pane;
            let on_close_pane = self.on_close_pane;
            let new_tab_menu = self
                .new_tab_menu
                .as_ref()
                .and_then(|provider| provider(&pane_id));
            let on_tab_menu = self.on_tab_menu;
            let chat_pane_id = self.chat_pane_id;
            let can_zoom = self.can_zoom;
            let pane_zoomed = self.zoomed;
            let pane_tab_count = self.pane.tabs.len();
            let dirty_paths = self.dirty_paths;
            let dragging = self.dragging;

            let mut bar = row()
                .id(format!("workspace-tab-bar-{pane_id}"))
                .h(TABBAR_HEIGHT)
                .w_full()
                .bg(token("console.canvas"))
                .border_edges(Insets {
                    top: 0.,
                    right: 0.,
                    bottom: 1.,
                    left: 0.,
                })
                .border_color(token("console.border"))
                .items_center()
                .justify_between()
                .overflow_visible()
                .px(4.);

            // Tabs scroll list.
            let mut strip = scroll_x(scroll_offset.clone())
                .id(format!("workspace-tabs-scroll-{pane_id}"))
                .grow()
                .min_w(0.)
                .h_full()
                .flex()
                .items_center()
                .gap_x(2.)
                .overflow_x_hidden();

            let tabs: Vec<View> = self
                .pane
                .tabs
                .into_iter()
                .map(|tab| {
                    let menu_actions = on_tab_menu
                        .as_ref()
                        .map(|_| {
                            tab_menu_actions(
                                &tab,
                                &pane_id,
                                pane_tab_count,
                                chat_pane_id.as_deref(),
                                can_zoom,
                            )
                        })
                        .unwrap_or_default();
                    let tab_id = tab.id();
                    let is_active = active_id.as_deref() == Some(tab_id.as_str());
                    let title = tab
                        .title()
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or(tab.title())
                        .trim()
                        .to_string();
                    let is_dirty = match &tab {
                        WorkspaceTabConfig::File { path, .. } => dirty_paths.contains(path),
                        _ => false,
                    };

                    let mut tab_view = row()
                        .id(format!("workspace-tab-{pane_id}-{tab_id}"))
                        .relative()
                        .shrink_0()
                        .h(30.)
                        .px(10.)
                        .flex()
                        .items_center()
                        .gap_x(6.)
                        .cursor(Cursor::Pointer)
                        // Only the focused pane shows the accent underline;
                        // other panes show none.
                        .when(is_active, |s| {
                            s.bg(token("console.surface"))
                                .text_color(token("console.text"))
                                .when(pane_focused, |s| {
                                    s.border_edges(Insets {
                                        top: 0.,
                                        right: 0.,
                                        bottom: 2.,
                                        left: 0.,
                                    })
                                    .border_color(token("console.accent"))
                                })
                        })
                        .when(!is_active, |s| {
                            s.text_color(token("console.text_tertiary")).hover(|h| {
                                h.bg(token("console.raised"))
                                    .text_color(token("console.text"))
                            })
                        })
                        .on_event({
                            // Double-click zooms, as the GPUI strip did via
                            // the mouse-down click count.
                            let pane_id = pane_id.clone();
                            let tab_id = tab_id.clone();
                            let on_zoom = on_tab_menu.clone();
                            move |cx| {
                                if cx.phase == EventPhase::Capture {
                                    return;
                                }
                                if let InputEvent::PointerUp {
                                    button: PointerButton::Primary,
                                    ..
                                } = cx.event
                                    && cx.click_count() == 2
                                    && let Some(on_zoom) = on_zoom.as_ref()
                                {
                                    cx.stop_propagation();
                                    on_zoom(&pane_id, &tab_id, WorkspaceTabMenuAction::ToggleZoom);
                                }
                            }
                        })
                        .on_click({
                            let pane_id = pane_id.clone();
                            let tab_id = tab_id.clone();
                            let on_sel = on_sel.clone();
                            move || on_sel(&pane_id, &tab_id)
                        })
                        .on_drag({
                            let drag = WorkspaceDrag::new(tab.clone(), Some(pane_id.clone()));
                            let dragging = dragging.clone();
                            move || {
                                dragging.set(true);
                                drag.clone()
                            }
                        })
                        .on_drag_end({
                            let dragging = dragging.clone();
                            move |_: &WorkspaceDrag, _: bool| {
                                dragging.set(false);
                            }
                        })
                        .drag_preview(|drag: &WorkspaceDrag| drag_preview(drag.tab.title()))
                        .child(Self::tab_icon(&tab, is_active))
                        .child(
                            text(title)
                                .min_w(40.)
                                .max_w(140.)
                                .truncate()
                                .text_size(12.)
                                .font_weight(400),
                        );

                    // Close: a hover-only X on a clean tab; a dirty buffer
                    // shows a plain, always-visible dot instead. zgx has no
                    // group-hover, so the X stays visible, tinted faintly.
                    let close_button = if is_dirty {
                        div().p(3.).child(
                            div()
                                .w(8.)
                                .h(8.)
                                .rounded(4.)
                                .bg(token("console.text_secondary"))
                                .when(!is_active, |dot| dot.opacity(0.7)),
                        )
                    } else {
                        div()
                            .p(3.)
                            .rounded(4.)
                            .cursor(Cursor::Pointer)
                            .hover(|s| s.bg(token("console.overlay")))
                            .tooltip("Close tab")
                            .child(app_icon(IconName::Close, 12.))
                            .on_event({
                                // Stopping the press keeps the tab's own
                                // select and drag from taking it.
                                let pane_id = pane_id.clone();
                                let tab_id = tab_id.clone();
                                let on_cls = on_cls.clone();
                                move |cx| {
                                    if cx.phase == EventPhase::Capture {
                                        return;
                                    }
                                    match &cx.event {
                                        InputEvent::PointerDown {
                                            button: PointerButton::Primary,
                                            ..
                                        }
                                        | InputEvent::PointerUp {
                                            button: PointerButton::Primary,
                                            ..
                                        } => {
                                            cx.stop_propagation();
                                            if matches!(
                                                cx.event,
                                                InputEvent::PointerUp {
                                                    button: PointerButton::Primary,
                                                    ..
                                                }
                                            ) {
                                                on_cls(&pane_id, &tab_id);
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            })
                    };
                    tab_view = tab_view.child(close_button);

                    if !menu_actions.is_empty() {
                        let pane_id = pane_id.clone();
                        let tab_id = tab_id.clone();
                        let on_tab_menu = on_tab_menu.clone().expect("menu present");
                        let zoomed = pane_zoomed;
                        tab_view = custom_context_menu(tab_view, move || {
                            menu_actions
                                .iter()
                                .map(|&action| {
                                    let on_pick = on_tab_menu.clone();
                                    let pane_id = pane_id.clone();
                                    let tab_id = tab_id.clone();
                                    MenuItem::new(action.label(zoomed), move || {
                                        on_pick(&pane_id, &tab_id, action)
                                    })
                                })
                                .collect()
                        });
                    }

                    tab_view
                })
                .collect();

            strip = strip.children_vec(tabs);

            // The `+` button's dropdown, when this pane has one.
            let new_tab_parts = new_tab_menu.map(|items| {
                let open = cx.state(false);
                let open_click = open.clone();
                let trigger = app_icon(IconName::Plus, 14.)
                    .id(format!("workspace-new-tab-{pane_id}"))
                    .w(22.)
                    .h(22.)
                    .shrink_0()
                    .rounded(4.)
                    .text_color(token("console.text_secondary"))
                    .tooltip("New tab")
                    .on_event(move |cx| {
                        if cx.phase == EventPhase::Capture {
                            return;
                        }
                        if matches!(
                            cx.event,
                            InputEvent::PointerUp {
                                button: PointerButton::Primary,
                                ..
                            }
                        ) {
                            cx.stop_propagation();
                            open_click.set(!open_click.get());
                        }
                    });
                (trigger, open, items)
            });

            if let Some((new_tab_button, open, items)) = new_tab_parts {
                let open_watch = open.clone();
                let close = open.clone();
                let menu_pane_id = pane_id.clone();
                bar = bar.child(new_tab_button);
                bar = bar.child_when(
                    move || open_watch.get().then_some(()),
                    move |(), _cx| {
                        let items = items
                            .iter()
                            .map(|(label, action)| {
                                let action = action.clone();
                                let close = close.clone();
                                menu_item(label.clone()).on_click(move || {
                                    close.set(false);
                                    action();
                                })
                            })
                            .collect::<Vec<View>>();
                        column()
                            .id(format!("workspace-new-tab-menu-{menu_pane_id}"))
                            .absolute()
                            .top(30.)
                            .left(0.)
                            .w(184.)
                            .rounded(9.)
                            .border(1.)
                            .border_color(token("console.border"))
                            .bg(token("console.raised"))
                            .py(4.)
                            .children(items)
                    },
                );
            }
            bar = bar.child(strip);

            if can_close_pane {
                let pane_id = pane_id.clone();
                bar = bar.child(
                    div()
                        .id(format!("workspace-close-pane-{pane_id}"))
                        .p(4.)
                        .rounded(4.)
                        .cursor(Cursor::Pointer)
                        .hover(|s| s.bg(token("console.overlay")))
                        .tooltip("Close pane")
                        .child(app_icon(IconName::Close, 13.))
                        .on_event({
                            let pane_id = pane_id.clone();
                            let on_close_pane = on_close_pane.clone();
                            move |cx| {
                                if cx.phase == EventPhase::Capture {
                                    return;
                                }
                                if matches!(
                                    cx.event,
                                    InputEvent::PointerUp {
                                        button: PointerButton::Primary,
                                        ..
                                    }
                                ) {
                                    cx.stop_propagation();
                                    on_close_pane(&pane_id);
                                }
                            }
                        }),
                );
            }

            bar
        })
    }
}
