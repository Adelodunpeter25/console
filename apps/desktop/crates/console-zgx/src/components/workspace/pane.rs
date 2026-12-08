//! Recursive workspace renderer, ported from GPUI `workspace/pane.rs`: a leaf
//! pane renders its tab bar plus the active tab's content; a split renders two
//! panes with a draggable divider.

use std::{cell::RefCell, collections::HashSet, rc::Rc};

use console_core::{LeafPaneNode, SplitDirection, WorkspaceNode, WorkspaceTabConfig};
use zgx::{
    compose::{Context, View, prelude::*},
    cursor::Cursor,
    input::{DragPhase, EventPhase, InputEvent, PointerButton},
    reactive::Signal,
    theme::token,
};

use super::drag::{WorkspaceDrag, WorkspaceDropAction, WorkspaceTabMenuAction, drop_zone_accepts};
use super::ops::chat_pane_id;
use super::tab_bar::{MenuAction, NewTabMenuProvider, TabMenuHandler, WorkspaceTabBar};

// ---------------------------------------------------------------------------
// Pane tree renderer (GPUI `workspace/pane.rs`)
// ---------------------------------------------------------------------------

/// Renders the content area for a leaf's active tab. The app shell supplies
/// this (chat transcript + composer today); file/terminal/diff views can be
/// added here later, matching the desktop app's `WorkspaceContent`.
pub type ContentRenderer = Rc<dyn Fn(&str, Option<&WorkspaceTabConfig>) -> View>;

/// What one pane's renderer needs beyond the tree: every callback the GPUI
/// version threaded through `render_node`, with the window/app tail dropped
/// (zgx callbacks mutate app state directly).
#[derive(Clone)]
pub(crate) struct PaneHandlers {
    render_content: ContentRenderer,
    on_select_tab: Rc<dyn Fn(&str, &str)>,
    on_close_tab: Rc<dyn Fn(&str, &str)>,
    on_drop_tab: Rc<dyn Fn(&str, WorkspaceDrag, WorkspaceDropAction)>,
    on_close_pane: Rc<dyn Fn(&str)>,
    on_focus_pane: Rc<dyn Fn(&str)>,
    on_resize_split: Option<Rc<dyn Fn(&str, SplitDirection, f32, f32)>>,
}

/// The whole workspace: tree + which pane currently holds focus.
pub struct WorkspacePane {
    pub root: WorkspaceNode,
    pub active_pane_id: Option<String>,
    render_content: ContentRenderer,
    on_select_tab: Rc<dyn Fn(&str, &str)>,
    on_close_tab: Rc<dyn Fn(&str, &str)>,
    on_drop_tab: Rc<dyn Fn(&str, WorkspaceDrag, WorkspaceDropAction)>,
    on_close_pane: Rc<dyn Fn(&str)>,
    on_focus_pane: Rc<dyn Fn(&str)>,
    new_tab_menu: Option<NewTabMenuProvider>,
    on_tab_menu: Option<TabMenuHandler>,
    /// The pane filling the workspace; every other pane is not drawn.
    zoomed_pane: Option<String>,
    dirty_paths: HashSet<String>,
    /// The pane just created by opening a tab in a new split. The GPUI
    /// renderer plays a grow-in animation on it; the zgx port does not yet.
    #[allow(dead_code)]
    new_pane: Option<String>,
    on_resize_split: Option<Rc<dyn Fn(&str, SplitDirection, f32, f32)>>,
}

impl WorkspacePane {
    pub fn new(
        root: WorkspaceNode,
        active_pane_id: Option<String>,
        render_content: ContentRenderer,
        on_select_tab: impl Fn(&str, &str) + 'static,
        on_close_tab: impl Fn(&str, &str) + 'static,
        on_drop_tab: impl Fn(&str, WorkspaceDrag, WorkspaceDropAction) + 'static,
        on_close_pane: impl Fn(&str) + 'static,
        on_focus_pane: impl Fn(&str) + 'static,
    ) -> Self {
        Self {
            root,
            active_pane_id,
            render_content,
            on_select_tab: Rc::new(on_select_tab),
            on_close_tab: Rc::new(on_close_tab),
            on_drop_tab: Rc::new(on_drop_tab),
            on_close_pane: Rc::new(on_close_pane),
            on_focus_pane: Rc::new(on_focus_pane),
            new_tab_menu: None,
            on_tab_menu: None,
            zoomed_pane: None,
            dirty_paths: HashSet::new(),
            new_pane: None,
            on_resize_split: None,
        }
    }

    /// Animate the split that holds `pane_id`, which was created this frame.
    /// Kept for API parity; the zgx port does not play the animation yet.
    pub fn with_new_pane(mut self, pane_id: Option<String>) -> Self {
        self.new_pane = pane_id;
        self
    }

    /// The entries for each leaf pane's `+` dropdown, keyed by pane id.
    pub fn with_new_tab_menu(
        mut self,
        provider: impl Fn(&str) -> Option<Vec<(String, MenuAction)>> + 'static,
    ) -> Self {
        self.new_tab_menu = Some(Rc::new(provider));
        self
    }

    /// Draw only `pane_id`, filling the workspace. The other panes stay in the
    /// tree, so leaving zoom restores them as they were.
    pub fn with_zoomed_pane(mut self, pane_id: Option<String>) -> Self {
        self.zoomed_pane = pane_id;
        self
    }

    /// The right-click menu on every tab (zoom, split right / left, move to
    /// center), and double-click to zoom.
    pub fn with_tab_menu(
        mut self,
        handler: impl Fn(&str, &str, WorkspaceTabMenuAction) + 'static,
    ) -> Self {
        self.on_tab_menu = Some(Rc::new(handler));
        self
    }

    /// Supply the dirty file paths for the tab strip's modified dot.
    pub fn with_dirty_paths(mut self, dirty_paths: HashSet<String>) -> Self {
        self.dirty_paths = dirty_paths;
        self
    }

    /// Report split-divider drags: (split id, direction, pointer x, pointer y)
    /// in window points, as the GPUI renderer reported the mouse-down
    /// position. The caller tracks the drag and rewrites `resize_split`.
    pub fn with_resize_split(
        mut self,
        on_resize_split: impl Fn(&str, SplitDirection, f32, f32) + 'static,
    ) -> Self {
        self.on_resize_split = Some(Rc::new(on_resize_split));
        self
    }

    fn handlers(&self) -> PaneHandlers {
        PaneHandlers {
            render_content: self.render_content.clone(),
            on_select_tab: self.on_select_tab.clone(),
            on_close_tab: self.on_close_tab.clone(),
            on_drop_tab: self.on_drop_tab.clone(),
            on_close_pane: self.on_close_pane.clone(),
            on_focus_pane: self.on_focus_pane.clone(),
            on_resize_split: self.on_resize_split.clone(),
        }
    }

    /// Build the workspace view. A `component`, so it owns the drag state the
    /// tab strips and drop-zone overlays share.
    pub fn render(self) -> View {
        component(move |cx| {
            let dragging = cx.state(false);
            let can_close_pane = self.root.leaves().len() > 1;
            let tab_menu = self.on_tab_menu.clone().map(|handler| {
                (
                    handler,
                    chat_pane_id(&self.root),
                    self.root.leaves().len() > 1,
                    self.zoomed_pane.clone(),
                )
            });
            let drawn = self
                .zoomed_pane
                .as_deref()
                .and_then(|id| {
                    self.root
                        .leaves()
                        .into_iter()
                        .find(|leaf| leaf.id == id)
                        .cloned()
                })
                .filter(|_| self.root.leaves().len() > 1)
                .map(WorkspaceNode::Leaf);
            let handlers = self.handlers();
            render_node(
                drawn.as_ref().unwrap_or(&self.root),
                self.active_pane_id.as_deref(),
                &handlers,
                tab_menu
                    .as_ref()
                    .map(|(handler, chat_pane_id, _, _)| (handler.clone(), chat_pane_id.clone()))
                    .as_ref(),
                (can_close_pane, can_close_pane),
                self.zoomed_pane.as_deref(),
                &self.dirty_paths,
                &self.new_tab_menu,
                &self.on_resize_split,
                dragging,
            )
        })
    }
}

/// One drop zone of a leaf's overlay: a fifth of the pane's area that lights
/// up while a tab drag rests on it and takes the drop. `hover` drives the
/// highlight; `on_drop_when` rechecks acceptance at the drop itself.
fn drop_zone(
    target_pane_id: &str,
    action: WorkspaceDropAction,
    on_drop_tab: &Rc<dyn Fn(&str, WorkspaceDrag, WorkspaceDropAction)>,
    hover: Signal<bool>,
    dragging: Signal<bool>,
) -> View {
    let on_drop = on_drop_tab.clone();
    let target = target_pane_id.to_string();
    div()
        .grow()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .opacity(0.)
        .on_drop_when(
            {
                let action = action;
                move |drag: &WorkspaceDrag| drop_zone_accepts(action, drag)
            },
            {
                let hover = hover.clone();
                move |drag, cx| {
                    hover.set(false);
                    if drag.is_cancelled() {
                        return;
                    }
                    cx.prevent_default();
                    cx.stop_propagation();
                    on_drop(&target, drag.clone(), action);
                }
            },
        )
        .on_event({
            // Light up while an accepted drag rests here; the acceptance
            // mirrors `on_drop_when`'s, rechecked at the drop.
            let hover = hover.clone();
            move |cx| {
                let InputEvent::Drag(event) = cx.event.clone() else {
                    return;
                };
                if cx.phase == EventPhase::Capture {
                    return;
                }
                if !event
                    .payload
                    .downcast_ref::<WorkspaceDrag>()
                    .is_some_and(|drag| drop_zone_accepts(action, drag))
                {
                    return;
                }
                match event.phase {
                    DragPhase::Over => {
                        hover.set(true);
                    }
                    DragPhase::Leave | DragPhase::Drop => {
                        hover.set(false);
                    }
                    _ => {}
                }
            }
        })
        .reactive_style(move || {
            if hover.get() && dragging.get() {
                Styles::new()
                    .opacity(1.)
                    .bg(token("console.overlay"))
                    .border(2.)
                    .border_color(token("console.accent"))
            } else {
                Styles::new().opacity(0.)
            }
        })
        .child(
            div()
                .px(12.)
                .py(8.)
                .rounded(6.)
                .bg(token("console.surface"))
                .border(1.)
                .border_color(token("console.accent"))
                .text_size(12.)
                .text_color(token("console.text"))
                .child(action.label()),
        )
}

/// The five-zone drop overlay for one leaf, shown only while a tab drag is in
/// flight: top/bottom stack rows (terminals only) and the middle row splits
/// left, adds a tab, or splits right.
fn drop_overlay(
    pane_id: &str,
    on_drop_tab: &Rc<dyn Fn(&str, WorkspaceDrag, WorkspaceDropAction)>,
    dragging: Signal<bool>,
    cx: &mut Context,
) -> View {
    let zone = |action| {
        let hover = cx.state(false);
        drop_zone(pane_id, action, on_drop_tab, hover, dragging.clone())
    };
    column()
        .id(format!("workspace-drop-overlay-{pane_id}"))
        .absolute()
        .top(0.)
        .right(0.)
        .bottom(0.)
        .left(0.)
        .flex()
        .flex_col()
        .child(zone(WorkspaceDropAction::SplitTop))
        .child(
            div()
                .grow()
                .w_full()
                .min_h(0.)
                .flex()
                .child(zone(WorkspaceDropAction::SplitLeft))
                .child(zone(WorkspaceDropAction::AddTab))
                .child(zone(WorkspaceDropAction::SplitRight)),
        )
        .child(zone(WorkspaceDropAction::SplitBottom))
}

/// Render one leaf pane: the tab strip, the active tab's content, and (while
/// a tab drag is in flight) the five drop zones.
#[allow(clippy::too_many_arguments)]
fn render_leaf(
    leaf: &LeafPaneNode,
    is_focused: bool,
    handlers: &PaneHandlers,
    tab_menu: Option<&(TabMenuHandler, Option<String>)>,
    can_zoom: bool,
    can_close_pane: bool,
    zoomed_pane: Option<&str>,
    dirty_paths: &HashSet<String>,
    new_tab_menu: &Option<NewTabMenuProvider>,
    dragging: Signal<bool>,
) -> View {
    let active_tab = leaf
        .active_tab_id
        .as_deref()
        .and_then(|id| leaf.tabs.iter().find(|tab| tab.id() == id));
    let pane_id = leaf.id.clone();

    let mut bar = WorkspaceTabBar::new(
        leaf.clone(),
        is_focused,
        {
            let on_select = handlers.on_select_tab.clone();
            move |pane_id, tab_id| on_select(pane_id, tab_id)
        },
        {
            let on_close = handlers.on_close_tab.clone();
            move |pane_id, tab_id| on_close(pane_id, tab_id)
        },
        can_close_pane,
        {
            let on_close_pane = handlers.on_close_pane.clone();
            move |pane_id| on_close_pane(pane_id)
        },
        dragging.clone(),
    );
    bar = bar.with_dirty_paths(dirty_paths.clone());
    bar = bar.with_new_tab_menu(new_tab_menu.clone());
    if let Some((handler, chat_pane_id)) = tab_menu {
        bar = bar.with_tab_menu(
            Some(handler.clone()),
            chat_pane_id.clone(),
            can_zoom,
            zoomed_pane == Some(leaf.id.as_str()),
        );
    }

    let content = (handlers.render_content)(leaf.id.as_str(), active_tab);

    let bar = bar.render();

    let pane_content = div()
        .id(format!("workspace-pane-content-{pane_id}"))
        .grow()
        .min_h(0.)
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(content);

    let mut pane = div()
        .id(format!("workspace-pane-{pane_id}"))
        .grow()
        .min_w(0.)
        .min_h(0.)
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_event({
            // Focus the pane on any press inside it.
            let pane_id = pane_id.clone();
            let on_focus = handlers.on_focus_pane.clone();
            move |cx| {
                if cx.phase == EventPhase::Capture {
                    return;
                }
                if matches!(
                    cx.event,
                    InputEvent::PointerDown {
                        button: PointerButton::Primary,
                        ..
                    }
                ) {
                    on_focus(&pane_id);
                }
            }
        })
        // Dim inactive panes so the focused pane reads clearly.
        .when(!is_focused, |el| el.opacity(0.92))
        .child(bar)
        .child(pane_content);

    // Five drop zones, mounted only while a tab drag is in flight so their
    // hitboxes never stand between the pointer and the pane's content.
    let on_drop = handlers.on_drop_tab.clone();
    let dragging_watch = dragging.clone();
    pane = pane.child_when(
        move || dragging_watch.get().then_some(()),
        move |(), cx| {
            let on_drop = on_drop.clone();
            drop_overlay(&pane_id, &on_drop, dragging.clone(), cx)
        },
    );

    pane
}

/// Render the workspace tree: a leaf pane, or a split of two children with a
/// draggable divider between them.
#[allow(clippy::too_many_arguments)]
fn render_node(
    node: &WorkspaceNode,
    active_pane_id: Option<&str>,
    handlers: &PaneHandlers,
    tab_menu: Option<&(TabMenuHandler, Option<String>)>,
    (can_close_pane, can_zoom): (bool, bool),
    zoomed_pane: Option<&str>,
    dirty_paths: &HashSet<String>,
    new_tab_menu: &Option<NewTabMenuProvider>,
    on_resize_split: &Option<Rc<dyn Fn(&str, SplitDirection, f32, f32)>>,
    dragging: Signal<bool>,
) -> View {
    match node {
        WorkspaceNode::Leaf(leaf) => render_leaf(
            leaf,
            active_pane_id == Some(leaf.id.as_str()),
            handlers,
            tab_menu,
            can_zoom,
            can_close_pane,
            zoomed_pane,
            dirty_paths,
            new_tab_menu,
            dragging,
        ),
        WorkspaceNode::Split(split) => {
            let is_horizontal = matches!(split.direction, SplitDirection::Horizontal);
            let size_0 = split.sizes[0].clamp(5.0, 95.0);
            let size_1 = split.sizes[1].clamp(5.0, 95.0);

            div()
                .id(format!("workspace-split-{}", split.id))
                .grow()
                .min_w(0.)
                .min_h(0.)
                .flex()
                .when(is_horizontal, |el| el.flex_row())
                .when(!is_horizontal, |el| el.flex_col())
                .child(
                    div()
                        .min_w(0.)
                        .min_h(0.)
                        .flex_grow(size_0)
                        .flex_shrink(1.)
                        .flex_basis(zgx::layout::Length::Percent(size_0 / 100.))
                        .flex()
                        .flex_col()
                        .child(render_node(
                            &split.children[0],
                            active_pane_id,
                            handlers,
                            tab_menu,
                            (can_close_pane, can_zoom),
                            zoomed_pane,
                            dirty_paths,
                            new_tab_menu,
                            on_resize_split,
                            dragging.clone(),
                        )),
                )
                // Divider between panes: a 6pt strip with a 1pt rule, dragged
                // to resize by reporting pointer positions to the app.
                .child(
                    div()
                        .id(format!("workspace-divider-{}", split.id))
                        .shrink_0()
                        .when(is_horizontal, |el| {
                            el.w(6.).mx(-2.).h_full().cursor(Cursor::ColResize)
                        })
                        .when(!is_horizontal, |el| {
                            el.h(6.).my(-2.).w_full().cursor(Cursor::RowResize)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .when(is_horizontal, |el| el.w(1.).h_full())
                                .when(!is_horizontal, |el| el.h(1.).w_full())
                                .bg(token("console.border")),
                        )
                        .hover(|s| s.bg(token("console.overlay_strong")))
                        .when_some(on_resize_split.clone(), |el, on_resize| {
                            let split_id = split.id.clone();
                            let direction = split.direction;
                            let pressed: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
                            let down = pressed.clone();
                            let move_drag = pressed.clone();
                            let up = pressed.clone();
                            el.on_event(move |cx| {
                                if cx.phase == EventPhase::Capture {
                                    return;
                                }
                                match &cx.event {
                                    InputEvent::PointerDown {
                                        button: PointerButton::Primary,
                                        ..
                                    } => {
                                        *down.borrow_mut() = true;
                                        cx.capture_pointer();
                                        cx.stop_propagation();
                                    }
                                    InputEvent::PointerMove { x, y } => {
                                        if *move_drag.borrow() {
                                            on_resize(&split_id, direction, *x, *y);
                                        }
                                    }
                                    InputEvent::PointerUp { .. } | InputEvent::PointerCancel => {
                                        *up.borrow_mut() = false;
                                    }
                                    _ => {}
                                }
                            })
                        }),
                )
                .child(
                    div()
                        .min_w(0.)
                        .min_h(0.)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .flex_grow(size_1)
                        .flex_shrink(1.)
                        .flex_basis(zgx::layout::Length::Percent(size_1 / 100.))
                        .child(render_node(
                            &split.children[1],
                            active_pane_id,
                            handlers,
                            tab_menu,
                            (can_close_pane, can_zoom),
                            zoomed_pane,
                            dirty_paths,
                            new_tab_menu,
                            on_resize_split,
                            dragging,
                        )),
                )
        }
    }
}
