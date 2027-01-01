use std::cell::RefCell;
use std::rc::Rc;

use console_core::LeafPaneNode;
use gpui::{
    App, AppContext, Bounds, ElementId, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, RenderOnce, ScrollHandle, StatefulInteractiveElement, Styled, Window,
    div, point, prelude::FluentBuilder, px,
};

use crate::primitives::file_icon;
use crate::primitives::file_icons::file_icon_for_name;
use crate::primitives::tooltip::Tooltip;
use crate::primitives::{ContextMenuHandle, MenuAlign, MenuItem, dropdown_menu};
use crate::primitives::{IconName, app_icon, provider_app_icon};
use crate::primitives::{tab_context_menu, tab_menu_actions};
use crate::theme::{TABBAR_HEIGHT, Theme};

use super::{WorkspaceDrag, WorkspaceDragPreview, WorkspaceTabMenuAction};

/// Runs a tab-menu choice: (pane id, tab id, action).
pub type TabMenuHandler =
    Rc<dyn Fn(String, String, WorkspaceTabMenuAction, &mut Window, &mut App) + 'static>;

/// Supplies a pane's `+` dropdown: the handle that holds its open state and
/// the rows to show, both keyed by pane id so panes never share a menu.
pub type NewTabMenuProvider =
    Rc<dyn Fn(&str) -> Option<(ContextMenuHandle, Rc<dyn Fn(&mut App) -> Vec<MenuItem>>)>>;

/// Retained follow state for a pane's tab strip scroll handle.
/// Automatically scrolls the strip the minimum distance to bring the active
/// tab into view when active tab changes or viewport resizes, without fighting
/// manual wheel scrolling.
#[derive(Clone, Debug)]
pub struct TabStripFollow {
    pub scroll_handle: ScrollHandle,
    last_active_tab: Rc<RefCell<Option<String>>>,
    last_viewport: Rc<RefCell<Option<Bounds<Pixels>>>>,
}

impl Default for TabStripFollow {
    fn default() -> Self {
        Self::new()
    }
}

impl TabStripFollow {
    pub fn new() -> Self {
        Self {
            scroll_handle: ScrollHandle::new(),
            last_active_tab: Rc::new(RefCell::new(None)),
            last_viewport: Rc::new(RefCell::new(None)),
        }
    }

    /// Measures the active tab's layout bounds and adjusts the scroll offset
    /// if the tab is outside the visible viewport.
    pub fn follow_if_needed(
        &self,
        active_tab_id: &str,
        tab_bounds: Bounds<Pixels>,
        window: &mut Window,
    ) {
        let viewport = self.scroll_handle.bounds();
        if viewport.size.width <= px(0.0) {
            return;
        }

        let mut last_tab = self.last_active_tab.borrow_mut();
        let mut last_vp = self.last_viewport.borrow_mut();

        let tab_changed = last_tab.as_deref() != Some(active_tab_id);
        let viewport_changed = match *last_vp {
            Some(prev) => {
                (prev.origin.x - viewport.origin.x).abs() > px(0.5)
                    || (prev.size.width - viewport.size.width).abs() > px(0.5)
            }
            None => true,
        };

        if !tab_changed && !viewport_changed {
            return;
        }

        *last_tab = Some(active_tab_id.to_string());
        *last_vp = Some(viewport);

        // Visual cushion so tab borders/corners aren't hard-clipped against strip edge.
        let padding = px(4.0);
        let offset = self.scroll_handle.offset();
        let mut x = offset.x;

        // If tab right is beyond viewport right, scroll left (offset.x decreases / becomes more negative).
        if tab_bounds.right() + padding > viewport.right() {
            x -= (tab_bounds.right() + padding) - viewport.right();
        }
        // If tab left is before viewport left, scroll right (offset.x increases / becomes less negative).
        // Evaluated second so that if tab is wider than viewport, left edge is prioritized.
        if tab_bounds.left() - padding < viewport.left() {
            x += viewport.left() - (tab_bounds.left() - padding);
        }

        let max_x = self.scroll_handle.max_offset().x;
        let x = x.clamp(-max_x, px(0.0));

        if (x - offset.x).abs() > px(0.5) {
            self.scroll_handle.set_offset(point(x, offset.y));
            window.request_animation_frame();
        }
    }
}

/// The workspace's tab strip for one leaf pane. Dragging tabs between panes
/// and the per-type icons come from the desktop app's `WorkspaceTabItem`.
#[derive(IntoElement)]
pub struct WorkspaceTabBar {
    pub pane: LeafPaneNode,
    pub is_focused: bool,
    on_select: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    on_close: Rc<dyn Fn(String, String, &mut Window, &mut App) + 'static>,
    can_close_pane: bool,
    on_close_pane: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    new_tab_menu: Option<NewTabMenuProvider>,
    on_tab_menu: Option<TabMenuHandler>,
    /// The pane holding the chat. A tab already there has nothing to "move to
    /// center".
    chat_pane_id: Option<String>,
    /// There are other panes to hide, so the tab menu offers zoom.
    can_zoom: bool,
    /// This pane is the one filling the workspace.
    zoomed: bool,
    follow: Option<TabStripFollow>,
    /// Files whose buffer has unsaved edits, so their tab shows a dot in place
    /// of the close button. The desktop app owns the editors, so it computes
    /// this per render rather than the strip reaching into editor state.
    dirty_paths: std::collections::HashSet<String>,
}

impl WorkspaceTabBar {
    pub fn new(
        pane: LeafPaneNode,
        is_focused: bool,
        on_select: impl Fn(String, String, &mut Window, &mut App) + 'static,
        on_close: impl Fn(String, String, &mut Window, &mut App) + 'static,
        can_close_pane: bool,
        on_close_pane: impl Fn(String, &mut Window, &mut App) + 'static,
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
            follow: None,
            dirty_paths: std::collections::HashSet::new(),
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

    pub fn with_scroll_follow(mut self, follow: Option<TabStripFollow>) -> Self {
        self.follow = follow;
        self
    }

    /// Supply the file paths whose buffer is dirty. Those tabs swap their
    /// close button for a dot, and the dot still closes the tab.
    pub fn with_dirty_paths(mut self, dirty_paths: std::collections::HashSet<String>) -> Self {
        self.dirty_paths = dirty_paths;
        self
    }
}

impl RenderOnce for WorkspaceTabBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let pane_id = self.pane.id.clone();
        let active_id = self.pane.active_tab_id.clone();
        let pane_focused = self.is_focused;
        let on_sel = self.on_select;
        let on_cls = self.on_close;
        let can_close_pane = self.can_close_pane;
        let on_close_pane = self.on_close_pane;
        let new_tab_menu = self.new_tab_menu.and_then(|provider| (provider)(&pane_id));
        let on_tab_menu = self.on_tab_menu;
        let chat_pane_id = self.chat_pane_id;
        let can_zoom = self.can_zoom;
        let pane_zoomed = self.zoomed;
        let pane_tab_count = self.pane.tabs.len();
        let follow = self.follow;
        let dirty_paths = self.dirty_paths;

        div()
            .id(ElementId::Name(
                format!("workspace-tab-bar-{}", pane_id).into(),
            ))
            .h(TABBAR_HEIGHT)
            .w_full()
            .bg(theme.canvas)
            .border_b_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .justify_between()
            .px(px(4.0))
            // Tabs Scroll List
            .child(
                div()
                    .id(ElementId::Name(
                        format!("workspace-tabs-scroll-{}", pane_id).into(),
                    ))
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_x(px(2.0))
                    .overflow_x_scroll()
                    .when_some(follow.as_ref(), |el, fol| {
                        el.track_scroll(&fol.scroll_handle)
                    })
                    .children(self.pane.tabs.into_iter().map(|tab| {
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
                        let on_tab_menu = on_tab_menu.clone();
                        let tab_id = tab.id();
                        let is_active = active_id.as_deref() == Some(tab_id.as_str());
                        let title = tab.title().to_string();
                        let is_dirty = match &tab {
                            console_core::WorkspaceTabConfig::File { path, .. } => {
                                dirty_paths.contains(path)
                            }
                            _ => false,
                        };
                        let drag = WorkspaceDrag::new(tab.clone(), Some(pane_id.clone()));

                        let id_for_select = tab_id.clone();
                        let id_for_close = tab_id.clone();
                        let s_on_sel = on_sel.clone();
                        let s_on_cls = on_cls.clone();
                        let group_name = format!("workspace-tab-{}", tab_id);
                        let tab_follow = follow.clone();

                        let menu_tab_id = tab_id.clone();
                        let tab_element = div()
                            .id(ElementId::Name(
                                format!("workspace-tab-{}-{}", pane_id, tab_id).into(),
                            ))
                            .relative()
                            .flex_shrink(0.0)
                            .on_drag(drag, |drag, _, _, cx| {
                                cx.new(|_| WorkspaceDragPreview::new(drag.tab.title()))
                            })
                            .h(px(30.0))
                            .px(px(10.0))
                            .cursor_default()
                            .flex()
                            .items_center()
                            .gap_x(px(6.0))
                            .group(group_name.clone())
                            .when(is_active, |s| {
                                let s = s
                                    .bg(theme.surface)
                                    .text_color(theme.text)
                                    // Only the focused pane shows the orange
                                    // underline; other panes show none.
                                    .when(pane_focused, |s| {
                                        s.border_b_2().border_color(theme.accent)
                                    });

                                if let Some(follow) = tab_follow {
                                    let tab_id = tab_id.clone();
                                    s.child(
                                        gpui::canvas(
                                            |_, _, _| (),
                                            move |bounds, _, window, _cx| {
                                                follow.follow_if_needed(&tab_id, bounds, window);
                                            },
                                        )
                                        .absolute()
                                        .inset_0(),
                                    )
                                } else {
                                    s
                                }
                            })
                            .when(!is_active, |s| {
                                s.text_color(theme.text_tertiary)
                                    .hover(|h| h.bg(theme.raised).text_color(theme.text))
                            })
                            .on_mouse_down(MouseButton::Left, {
                                let id = id_for_select;
                                let on_s = s_on_sel;
                                let pane_id = pane_id.clone();
                                let on_zoom = can_zoom.then(|| on_tab_menu.clone()).flatten();
                                move |event: &gpui::MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    (on_s)(pane_id.clone(), id.clone(), window, cx);
                                    if event.click_count == 2
                                        && let Some(on_zoom) = on_zoom.as_ref()
                                    {
                                        on_zoom(
                                            pane_id.clone(),
                                            id.clone(),
                                            WorkspaceTabMenuAction::ToggleZoom,
                                            window,
                                            cx,
                                        );
                                    }
                                }
                            })
                            // Tab Icon
                            .child(match &tab {
                                console_core::WorkspaceTabConfig::Chat { provider, .. } => {
                                    let color = if is_active {
                                        theme.text
                                    } else {
                                        theme.text_tertiary
                                    };
                                    match provider.as_deref() {
                                        Some(p) if !p.is_empty() => {
                                            provider_app_icon(p, 11.0, color).into_any_element()
                                        }
                                        _ => app_icon(IconName::ChatRoundLine, 11.0, color)
                                            .into_any_element(),
                                    }
                                }
                                console_core::WorkspaceTabConfig::Terminal { .. } => app_icon(
                                    IconName::Terminal,
                                    11.0,
                                    if is_active {
                                        theme.text
                                    } else {
                                        theme.text_tertiary
                                    },
                                )
                                .into_any_element(),
                                console_core::WorkspaceTabConfig::File { path, .. }
                                | console_core::WorkspaceTabConfig::Diff { path, .. } => {
                                    let name = std::path::Path::new(path)
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or(path);
                                    file_icon(file_icon_for_name(name), 13.0).into_any_element()
                                }
                                console_core::WorkspaceTabConfig::Browser { url, .. } => {
                                    if let Some(fav_image) =
                                        crate::browser::get_or_fetch_favicon(url)
                                    {
                                        gpui::img(fav_image)
                                            .size(px(13.0))
                                            .rounded(px(2.0))
                                            .flex_none()
                                            .into_any_element()
                                    } else {
                                        app_icon(
                                            IconName::Globe,
                                            11.0,
                                            if is_active {
                                                theme.text
                                            } else {
                                                theme.text_tertiary
                                            },
                                        )
                                        .into_any_element()
                                    }
                                }
                                console_core::WorkspaceTabConfig::Artifact { .. } => app_icon(
                                    IconName::Artifact,
                                    11.0,
                                    if is_active {
                                        theme.text
                                    } else {
                                        theme.text_tertiary
                                    },
                                )
                                .into_any_element(),
                                console_core::WorkspaceTabConfig::Device { .. } => app_icon(
                                    IconName::Smartphone,
                                    11.0,
                                    if is_active {
                                        theme.text
                                    } else {
                                        theme.text_tertiary
                                    },
                                )
                                .into_any_element(),
                                console_core::WorkspaceTabConfig::Computer { .. } => app_icon(
                                    IconName::Computer,
                                    11.0,
                                    if is_active {
                                        theme.text
                                    } else {
                                        theme.text_tertiary
                                    },
                                )
                                .into_any_element(),
                                console_core::WorkspaceTabConfig::AgentBrowser { .. } => app_icon(
                                    IconName::Globe,
                                    11.0,
                                    if is_active {
                                        theme.text
                                    } else {
                                        theme.text_tertiary
                                    },
                                )
                                .into_any_element(),
                                console_core::WorkspaceTabConfig::FileTree { .. } => app_icon(
                                    IconName::Folder,
                                    11.0,
                                    if is_active {
                                        theme.text
                                    } else {
                                        theme.text_tertiary
                                    },
                                )
                                .into_any_element(),
                                console_core::WorkspaceTabConfig::ChangesReview { .. } => app_icon(
                                    IconName::FileDiff,
                                    11.0,
                                    if is_active {
                                        theme.text
                                    } else {
                                        theme.text_tertiary
                                    },
                                )
                                .into_any_element(),
                                console_core::WorkspaceTabConfig::PullRequest {
                                    state,
                                    is_draft,
                                    ..
                                } => {
                                    let color = match state.as_str() {
                                        "merged" => gpui::rgb(0xB583E8).into(),
                                        "closed" => theme.danger,
                                        _ if *is_draft => theme.text_tertiary,
                                        _ => theme.success,
                                    };
                                    app_icon(IconName::GitPullRequest, 11.0, color)
                                        .into_any_element()
                                }
                                console_core::WorkspaceTabConfig::Settings { .. } => app_icon(
                                    IconName::Settings,
                                    11.0,
                                    if is_active {
                                        theme.text
                                    } else {
                                        theme.text_tertiary
                                    },
                                )
                                .into_any_element(),
                            })
                            // Tab Title
                            .child(
                                div()
                                    .max_w(px(140.0))
                                    .truncate()
                                    .text_size(px(12.0))
                                    .font_weight(if is_active {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .child(
                                        title
                                            .lines()
                                            .find(|l| !l.trim().is_empty())
                                            .unwrap_or(&title)
                                            .trim()
                                            .to_string(),
                                    ),
                            )
                            // Close Tab Button: hidden until the tab is hovered.
                            // Dirty buffer: a plain, always-visible dot that is
                            // not clickable — closing (and so prompting) stays
                            // on the tab itself and cmd/ctrl-w. Clean tabs keep
                            // the hover-only close X.
                            .child(if is_dirty {
                                div()
                                    .p(px(3.0))
                                    .child(
                                        div()
                                            .size(px(8.0))
                                            .rounded_full()
                                            .bg(theme.text_secondary)
                                            .when(!is_active, |dot| dot.opacity(0.7)),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .p(px(3.0))
                                    .rounded(px(4.0))
                                    .cursor_default()
                                    .invisible()
                                    .group_hover(group_name, |el| el.visible())
                                    .hover(|s| s.bg(theme.overlay))
                                    .on_mouse_down(MouseButton::Left, {
                                        let id = id_for_close;
                                        let on_c = s_on_cls;
                                        let pane_id = pane_id.clone();
                                        move |_, window, cx| {
                                            cx.stop_propagation();
                                            (on_c)(pane_id.clone(), id.clone(), window, cx);
                                        }
                                    })
                                    // `text_secondary` rather than `text_ghost`:
                                    // the ghost tone is nearly invisible on the
                                    // tab strip's canvas in both themes.
                                    .child(app_icon(IconName::X, 12.0, theme.text_secondary))
                                    .into_any_element()
                            });

                        match on_tab_menu {
                            Some(on_tab_menu) => {
                                let pane_id = pane_id.clone();
                                let tab_id = menu_tab_id.clone();
                                tab_context_menu(
                                    tab_element,
                                    format!("workspace-tab-menu-{}-{}", pane_id, menu_tab_id),
                                    window,
                                    cx,
                                    menu_actions,
                                    pane_zoomed,
                                    Rc::new(move |action, window, cx| {
                                        on_tab_menu(
                                            pane_id.clone(),
                                            tab_id.clone(),
                                            action,
                                            window,
                                            cx,
                                        )
                                    }),
                                )
                            }
                            None => tab_element.into_any_element(),
                        }
                    }))
                    .when_some(new_tab_menu, |scroll, (handle, items)| {
                        let menu_id = format!("workspace-new-tab-menu-{}", pane_id);
                        scroll.child(dropdown_menu(
                            div()
                                .id(ElementId::Name(
                                    format!("workspace-new-tab-{}", pane_id).into(),
                                ))
                                .flex_shrink(0.0)
                                .size(px(22.0))
                                .rounded(px(4.0))
                                .cursor_default()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(theme.overlay))
                                .tooltip(Tooltip::text("New tab"))
                                .child(app_icon(IconName::Plus, 12.0, theme.text_ghost)),
                            menu_id,
                            &handle,
                            MenuAlign::BelowLeft,
                            move |cx| (items)(cx),
                        ))
                    }),
            )
            .when(can_close_pane, |bar| {
                let pane_id = pane_id.clone();
                bar.child(
                    div()
                        .id(ElementId::Name(
                            format!("workspace-close-pane-{}", pane_id).into(),
                        ))
                        .p(px(4.0))
                        .rounded(px(4.0))
                        .cursor_default()
                        .hover(|style| style.bg(theme.overlay))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            (on_close_pane)(pane_id.clone(), window, cx);
                        })
                        .tooltip(Tooltip::text("Close pane"))
                        .child(app_icon(IconName::X, 13.0, theme.text_ghost)),
                )
            })
        // New Chat remains available from the sidebar and workspace empty state.
    }
}
