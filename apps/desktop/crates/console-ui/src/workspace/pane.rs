//! Recursive workspace renderer: a leaf pane renders its tab bar plus the
//! active tab's content; a split renders two panes with a draggable divider.

use std::rc::Rc;

use console_core::{LeafPaneNode, WorkspaceNode};
use gpui::{
    AnimationExt, App, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement,
    RenderOnce, SpringAnimation, SpringConfig, Styled, Window, deferred, div,
    prelude::FluentBuilder, px,
};

use crate::theme::Theme;

use super::tab_bar::{NewTabMenuProvider, TabMenuHandler};
use super::{TabStripFollow, WorkspaceDrag, WorkspaceDropAction, WorkspaceTabBar};
use crate::primitives::{ContextMenuHandle, MenuItem};

/// Renders the content area for a leaf's active tab. The app shell supplies
/// this (chat transcript + composer today); file/terminal/diff views can be
/// added here later, matching the desktop app's `WorkspaceContent`.
pub type ContentRenderer = Rc<
    dyn Fn(
        &str,
        Option<&console_core::WorkspaceTabConfig>,
        &mut Window,
        &mut App,
    ) -> gpui::AnyElement,
>;

/// What every tab's right-click menu needs beyond its own tab: the handler,
/// and the pane holding the chat.
#[derive(Clone)]
struct TabMenuContext {
    handler: TabMenuHandler,
    chat_pane_id: Option<String>,
    /// More than one pane exists, even if only one is drawn.
    can_zoom: bool,
    zoomed_pane: Option<String>,
}

/// Provider for each leaf pane's retained tab scroll follow state.
pub type TabFollowProvider = Rc<dyn Fn(&str) -> Option<TabStripFollow> + 'static>;

/// The whole workspace: tree + which pane currently holds focus.
#[derive(IntoElement)]
pub struct WorkspacePane {
    pub root: WorkspaceNode,
    pub active_pane_id: Option<String>,
    pub render_content: ContentRenderer,
    on_select_tab: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    on_close_tab: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    on_drop_tab:
        Rc<dyn Fn(String, WorkspaceDrag, WorkspaceDropAction, &mut Window, &mut App) + 'static>,
    on_close_pane: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_focus_pane: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    new_tab_menu: Option<NewTabMenuProvider>,
    on_tab_menu: Option<TabMenuHandler>,
    /// The pane filling the workspace; every other pane is not drawn.
    zoomed_pane: Option<String>,
    tab_follow: Option<TabFollowProvider>,
    dirty_paths: std::collections::HashSet<String>,
    /// The pane just created by opening a tab in a new split; only the split
    /// that holds it plays the grow-in animation.
    new_pane: Option<String>,
    resizing: bool,
    on_resize_split: Option<
        Rc<
            dyn Fn(
                    String,
                    console_core::SplitDirection,
                    gpui::Point<gpui::Pixels>,
                    f32,
                    &mut Window,
                    &mut App,
                ) + 'static,
        >,
    >,
}

impl WorkspacePane {
    pub fn new(
        root: WorkspaceNode,
        active_pane_id: Option<String>,
        render_content: ContentRenderer,
        on_select_tab: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
        on_close_tab: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
        on_drop_tab: Rc<
            dyn Fn(String, WorkspaceDrag, WorkspaceDropAction, &mut Window, &mut App) + 'static,
        >,
        on_close_pane: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
        on_focus_pane: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    ) -> Self {
        Self {
            root,
            active_pane_id,
            render_content,
            on_select_tab,
            on_close_tab,
            on_drop_tab,
            on_close_pane,
            on_focus_pane,
            new_tab_menu: None,
            on_tab_menu: None,
            zoomed_pane: None,
            tab_follow: None,
            dirty_paths: std::collections::HashSet::new(),
            new_pane: None,
            resizing: false,
            on_resize_split: None,
        }
    }

    /// Animate the split that holds `pane_id`, which was created this frame.
    pub fn with_new_pane(mut self, pane_id: Option<String>) -> Self {
        self.new_pane = pane_id;
        self
    }

    pub fn with_new_tab_menu(
        mut self,
        provider: impl Fn(&str) -> Option<(ContextMenuHandle, Rc<dyn Fn(&mut App) -> Vec<MenuItem>>)>
        + 'static,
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
        handler: impl Fn(String, String, super::WorkspaceTabMenuAction, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab_menu = Some(Rc::new(handler));
        self
    }

    pub fn with_tab_follow(
        mut self,
        tab_follow: impl Fn(&str) -> Option<TabStripFollow> + 'static,
    ) -> Self {
        self.tab_follow = Some(Rc::new(tab_follow));
        self
    }

    /// Supply the dirty file paths for the tab strip's modified dot.
    pub fn with_dirty_paths(mut self, dirty_paths: std::collections::HashSet<String>) -> Self {
        self.dirty_paths = dirty_paths;
        self
    }

    /// While a divider drag is live the second pane follows the cursor
    /// directly; the spring would lag behind it.
    pub fn with_resizing(mut self, resizing: bool) -> Self {
        self.resizing = resizing;
        self
    }

    pub fn with_resize_split(
        mut self,
        on_resize_split: impl Fn(
            String,
            console_core::SplitDirection,
            gpui::Point<gpui::Pixels>,
            f32,
            &mut Window,
            &mut App,
        ) + 'static,
    ) -> Self {
        self.on_resize_split = Some(Rc::new(on_resize_split));
        self
    }
}

fn drop_zone(
    target_pane_id: String,
    action: WorkspaceDropAction,
    on_drop_tab: &Rc<
        dyn Fn(String, WorkspaceDrag, WorkspaceDropAction, &mut Window, &mut App) + 'static,
    >,
    theme: Theme,
) -> gpui::AnyElement {
    let label = match action {
        WorkspaceDropAction::SplitLeft => "Split left",
        WorkspaceDropAction::SplitTop => "Split top (terminals)",
        WorkspaceDropAction::AddTab => "Add tab",
        WorkspaceDropAction::SplitRight => "Split right",
        WorkspaceDropAction::SplitBottom => "Split bottom (terminals)",
    };
    let on_drop = on_drop_tab.clone();
    div()
        .id(ElementId::Name(
            format!("workspace-drop-zone-{}-{action:?}", target_pane_id).into(),
        ))
        .flex_1()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .opacity(0.0)
        .drag_over::<WorkspaceDrag>(move |style, _, _, _| {
            style
                .opacity(1.0)
                .bg(theme.accent.opacity(0.12))
                .border_2()
                .border_color(theme.accent.opacity(0.65))
        })
        // GPUI skips the drag_over highlight entirely when this returns
        // false, so non-terminal drags never light up the terminal-only
        // top/bottom zones. The on_drop handler no-ops for them too.
        .can_drop(move |value: &dyn std::any::Any, _, _| {
            let Some(drag) = value.downcast_ref::<WorkspaceDrag>() else {
                return false;
            };
            match action {
                WorkspaceDropAction::SplitTop | WorkspaceDropAction::SplitBottom => {
                    matches!(drag.tab, console_core::WorkspaceTabConfig::Terminal { .. })
                }
                _ => true,
            }
        })
        .on_drop(move |drag: &WorkspaceDrag, window, cx| {
            (on_drop)(target_pane_id.clone(), drag.clone(), action, window, cx);
        })
        .child(
            div()
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(6.0))
                .bg(theme.surface)
                .border_1()
                .border_color(theme.accent)
                .text_size(px(12.0))
                .text_color(theme.text)
                .child(label),
        )
        .into_any_element()
}

fn render_leaf(
    leaf: &LeafPaneNode,
    is_focused: bool,
    render_content: &ContentRenderer,
    on_select_tab: &Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    on_close_tab: &Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    on_drop_tab: &Rc<
        dyn Fn(String, WorkspaceDrag, WorkspaceDropAction, &mut Window, &mut App) + 'static,
    >,
    on_close_pane: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_focus_pane: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    new_tab_menu: &Option<NewTabMenuProvider>,
    tab_follow: &Option<TabFollowProvider>,
    dirty_paths: &std::collections::HashSet<String>,
    tab_menu: &Option<TabMenuContext>,
    can_close_pane: bool,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    let active_tab = leaf
        .active_tab_id
        .as_deref()
        .and_then(|id| leaf.tabs.iter().find(|tab| tab.id() == id));

    let on_sel = on_select_tab.clone();
    let on_cls = on_close_tab.clone();
    let on_drop = on_drop_tab.clone();
    let on_close_pane = on_close_pane.clone();
    let on_focus_pane = on_focus_pane.clone();
    let follow = tab_follow.as_ref().and_then(|f| (f)(leaf.id.as_str()));
    let mut bar = WorkspaceTabBar::new(
        leaf.clone(),
        is_focused,
        move |pane_id, tab_id, window, cx| (on_sel)(pane_id, tab_id, window, cx),
        move |pane_id, tab_id, window, cx| (on_cls)(pane_id, tab_id, window, cx),
        can_close_pane,
        move |pane_id, window, cx| (on_close_pane)(pane_id, window, cx),
    )
    .with_scroll_follow(follow);
    bar = bar.with_dirty_paths(dirty_paths.clone());
    bar = bar.with_new_tab_menu(new_tab_menu.clone());
    if let Some(menu) = tab_menu {
        bar = bar.with_tab_menu(
            Some(menu.handler.clone()),
            menu.chat_pane_id.clone(),
            menu.can_zoom,
            menu.zoomed_pane.as_deref() == Some(leaf.id.as_str()),
        );
    }

    div()
        .id(ElementId::Name(
            format!("workspace-pane-{}", leaf.id).into(),
        ))
        .flex_1()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, {
            let pane_id = leaf.id.clone();
            move |_, window, cx| (on_focus_pane)(pane_id.clone(), window, cx)
        })
        // Dim inactive panes so the focused pane reads clearly.
        .when(!is_focused, |el| el.opacity(0.92))
        .child(bar)
        .child(
            div()
                .id(ElementId::Name(
                    format!("workspace-pane-content-{}", leaf.id).into(),
                ))
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child((render_content)(leaf.id.as_str(), active_tab, window, cx)),
        )
        // Five drop zones: top/bottom stack rows (terminals only) and the
        // middle row splits left, adds a tab, or splits right. Deferred so the
        // highlight paints on the overlay surface: a webview in the pane sits
        // on its own native surface above the base one and would hide it.
        // Only mounted while a tab drag is active; otherwise its hitboxes sit
        // on the overlay surface and intercept clicks meant for native webviews.
        .when(cx.has_active_drag(), |el| {
            el.child(deferred(
                div()
                    .id(ElementId::Name(
                        format!("workspace-drop-overlay-{}", leaf.id).into(),
                    ))
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .child(drop_zone(
                        leaf.id.clone(),
                        WorkspaceDropAction::SplitTop,
                        &on_drop,
                        Theme::current(cx),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .w_full()
                            .min_h_0()
                            .flex()
                            .child(drop_zone(
                                leaf.id.clone(),
                                WorkspaceDropAction::SplitLeft,
                                &on_drop,
                                Theme::current(cx),
                            ))
                            .child(drop_zone(
                                leaf.id.clone(),
                                WorkspaceDropAction::AddTab,
                                &on_drop,
                                Theme::current(cx),
                            ))
                            .child(drop_zone(
                                leaf.id.clone(),
                                WorkspaceDropAction::SplitRight,
                                &on_drop,
                                Theme::current(cx),
                            )),
                    )
                    .child(drop_zone(
                        leaf.id.clone(),
                        WorkspaceDropAction::SplitBottom,
                        &on_drop,
                        Theme::current(cx),
                    )),
            ))
        })
        .into_any_element()
}

fn render_node(
    node: &WorkspaceNode,
    active_pane_id: Option<&str>,
    render_content: &ContentRenderer,
    on_select_tab: &Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    on_close_tab: &Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    on_drop_tab: &Rc<
        dyn Fn(String, WorkspaceDrag, WorkspaceDropAction, &mut Window, &mut App) + 'static,
    >,
    on_close_pane: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_focus_pane: &Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    new_tab_menu: &Option<NewTabMenuProvider>,
    tab_follow: &Option<TabFollowProvider>,
    dirty_paths: &std::collections::HashSet<String>,
    tab_menu: &Option<TabMenuContext>,
    on_resize_split: &Option<
        Rc<
            dyn Fn(
                    String,
                    console_core::SplitDirection,
                    gpui::Point<gpui::Pixels>,
                    f32,
                    &mut Window,
                    &mut App,
                ) + 'static,
        >,
    >,
    can_close_pane: bool,
    new_pane: Option<&str>,
    resizing: bool,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    match node {
        WorkspaceNode::Leaf(leaf) => render_leaf(
            leaf,
            active_pane_id == Some(leaf.id.as_str()),
            render_content,
            on_select_tab,
            on_close_tab,
            on_drop_tab,
            on_close_pane,
            on_focus_pane,
            new_tab_menu,
            tab_follow,
            dirty_paths,
            tab_menu,
            can_close_pane,
            window,
            cx,
        ),
        WorkspaceNode::Split(split) => {
            let theme = Theme::current(cx);
            let is_horizontal = matches!(split.direction, console_core::SplitDirection::Horizontal);
            let size_0 = split.sizes[0].clamp(10.0, 90.0);
            let size_1 = split.sizes[1].clamp(10.0, 90.0);
            let extent: std::rc::Rc<std::cell::Cell<f32>> = Default::default();
            let on_resize = on_resize_split.clone();
            let split_id = split.id.clone();
            let direction = split.direction;
            let animate = new_pane
                .is_some_and(|id| split.children[1].leaves().iter().any(|leaf| leaf.id == id));

            div()
                .id(ElementId::Name(
                    format!("workspace-split-{}", split.id).into(),
                ))
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .when(is_horizontal, |el| el.flex_row())
                .when(!is_horizontal, |el| el.flex_col())
                .child({
                    let extent = extent.clone();
                    gpui::canvas(
                        move |bounds, _, _| {
                            extent.set(f32::from(if is_horizontal {
                                bounds.size.width
                            } else {
                                bounds.size.height
                            }));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full()
                })
                .child(
                    div()
                        .min_w_0()
                        .min_h_0()
                        .flex_grow(size_0)
                        .flex_shrink(1.0)
                        .flex_basis(px(0.0))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(render_node(
                            &split.children[0],
                            active_pane_id,
                            render_content,
                            on_select_tab,
                            on_close_tab,
                            on_drop_tab,
                            on_close_pane,
                            on_focus_pane,
                            new_tab_menu,
                            tab_follow,
                            dirty_paths,
                            tab_menu,
                            on_resize_split,
                            can_close_pane,
                            new_pane,
                            resizing,
                            window,
                            cx,
                        )),
                )
                // Divider between panes.
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("workspace-divider-{}", split.id).into(),
                        ))
                        .flex_none()
                        .when(is_horizontal, |el| {
                            el.w(px(6.0)).mx(px(-2.0)).h_full().cursor_col_resize()
                        })
                        .when(!is_horizontal, |el| {
                            el.h(px(6.0)).my(px(-2.0)).w_full().cursor_row_resize()
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .when(is_horizontal, |el| el.w(px(1.0)).h_full())
                                .when(!is_horizontal, |el| el.h(px(1.0)).w_full())
                                .bg(theme.border),
                        )
                        .hover(|s| s.bg(theme.accent.opacity(0.4)))
                        .when_some(on_resize, |el, on_resize| {
                            let split_id = split_id.clone();
                            let extent = extent.clone();
                            el.on_mouse_down(
                                gpui::MouseButton::Left,
                                move |event: &gpui::MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    (on_resize)(
                                        split_id.clone(),
                                        direction,
                                        event.position,
                                        extent.get(),
                                        window,
                                        cx,
                                    );
                                },
                            )
                        }),
                )
                .child({
                    let child = render_node(
                        &split.children[1],
                        active_pane_id,
                        render_content,
                        on_select_tab,
                        on_close_tab,
                        on_drop_tab,
                        on_close_pane,
                        on_focus_pane,
                        new_tab_menu,
                        tab_follow,
                        dirty_paths,
                        tab_menu,
                        on_resize_split,
                        can_close_pane,
                        new_pane,
                        resizing,
                        window,
                        cx,
                    );
                    let pane = div()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .flex()
                        .flex_col();
                    if !resizing {
                        pane.with_spring(
                            ElementId::Name(format!("workspace-split-size1-{}", split.id).into()),
                            {
                                let spring =
                                    SpringAnimation::new(SpringConfig::new(1800.0, 85.0, 1.0))
                                        .to(size_1)
                                        .with_epsilon(0.5);
                                if animate { spring.from(0.0) } else { spring }
                            },
                            move |el, s| {
                                let progress = (s / size_1.max(1.0)).clamp(0.0, 1.0);
                                el.flex_grow(s)
                                    .flex_shrink(1.0)
                                    .flex_basis(px(0.0))
                                    .opacity(progress)
                            },
                        )
                        .child(child)
                        .into_any_element()
                    } else {
                        pane.flex_grow(size_1)
                            .flex_shrink(1.0)
                            .flex_basis(px(0.0))
                            .child(child)
                            .into_any_element()
                    }
                })
                .into_any_element()
        }
    }
}

impl RenderOnce for WorkspacePane {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let can_close_pane = self.root.leaves().len() > 1;
        let tab_menu = self.on_tab_menu.clone().map(|handler| TabMenuContext {
            handler,
            chat_pane_id: super::ops::chat_pane_id(&self.root),
            can_zoom: self.root.leaves().len() > 1,
            zoomed_pane: self.zoomed_pane.clone(),
        });
        let drawn = self
            .zoomed_pane
            .as_deref()
            .and_then(|id| self.root.leaves().into_iter().find(|leaf| leaf.id == id))
            .filter(|_| self.root.leaves().len() > 1)
            .map(|leaf| WorkspaceNode::Leaf(leaf.clone()));
        render_node(
            drawn.as_ref().unwrap_or(&self.root),
            self.active_pane_id.as_deref(),
            &self.render_content,
            &self.on_select_tab,
            &self.on_close_tab,
            &self.on_drop_tab,
            &self.on_close_pane,
            &self.on_focus_pane,
            &self.new_tab_menu,
            &self.tab_follow,
            &self.dirty_paths,
            &tab_menu,
            &self.on_resize_split,
            can_close_pane,
            self.new_pane.as_deref(),
            self.resizing,
            window,
            cx,
        )
    }
}
