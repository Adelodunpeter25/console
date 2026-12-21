//! The sidebar's filter button, its menu, and the active-filter chips.

use std::rc::Rc;

use console_core::ProjectInfo;
use gpui::{
    AnyElement, App, ElementId, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::input::ComposerInput;
use crate::primitives::menu::{ContextMenuHandle, MenuAlign, MenuItem, dropdown_menu};
use crate::primitives::tooltip::Tooltip;
use crate::primitives::{IconName, app_icon};
use crate::settings::{EnvironmentRow, ProbeState};
use crate::theme::Theme;

type Pick = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;

pub struct SidebarFilter {
    pub menu: ContextMenuHandle,
    pub search: Entity<ComposerInput>,
    pub search_query: String,
    pub env: Option<String>,
    pub project: std::collections::HashSet<String>,
    /// Whether any listed chat has no project, so `General` is offered.
    pub has_general: bool,
    pub projects: Vec<ProjectInfo>,
    pub on_env: Pick,
    pub on_project: Pick,
}

impl SidebarFilter {
    pub fn is_active(&self) -> bool {
        self.env.is_some() || !self.project.is_empty()
    }
}

pub fn filter_button(
    theme: Theme,
    filter: &SidebarFilter,
    environments: &[EnvironmentRow],
) -> AnyElement {
    let active = filter.is_active();
    let trigger = div()
        .id("sidebar-filter")
        .size(px(32.0))
        .flex_none()
        .rounded(px(7.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_default()
        .when(active, |el| el.bg(theme.accent.opacity(0.16)))
        .hover(|s| s.bg(theme.sidebar_item_background))
        .tooltip(Tooltip::text("Filter"))
        .child(app_icon(
            IconName::Filter,
            16.0,
            if active {
                theme.accent
            } else {
                theme.text_secondary
            },
        ))
        .when(active, |el| {
            el.child(
                div()
                    .absolute()
                    .top(px(6.0))
                    .right(px(6.0))
                    .size(px(7.0))
                    .rounded_full()
                    .bg(theme.accent)
                    .border_1()
                    .border_color(theme.sidebar),
            )
        });

    let search = filter.search.clone();
    let query = filter.search_query.trim().to_lowercase();
    let env = filter.env.clone();
    let project = filter.project.clone();
    let projects = filter.projects.clone();
    let environments = environments.to_vec();
    let on_env = filter.on_env.clone();
    let on_project = filter.on_project.clone();
    let has_general = filter.has_general;

    dropdown_menu(
        trigger,
        "sidebar-filter-menu",
        &filter.menu,
        MenuAlign::BelowLeft,
        move |_| {
            let mut items = Vec::new();
            if environments.len() > 1 {
                let env_value = env
                    .as_deref()
                    .and_then(|id| environments.iter().find(|e| e.id == id))
                    .map(|e| e.name.clone());
                let (environments, env, on_env) =
                    (environments.clone(), env.clone(), on_env.clone());
                let item = MenuItem::submenu("Environment", move |handle, _, _| {
                    environment_panel(theme, handle, &environments, env.as_deref(), &on_env)
                })
                .icon(IconName::Server.path());
                items.push(match env_value {
                    Some(name) => item.value(name),
                    None => item.value("All"),
                });
            }
            if !projects.is_empty() || has_general || !project.is_empty() {
                let project_value = match project.len() {
                    0 => None,
                    1 => {
                        let id = project.iter().next().unwrap();
                        if id == crate::layout::NO_PROJECT_KEY {
                            Some("General".to_string())
                        } else {
                            Some(
                                projects
                                    .iter()
                                    .find(|p| &p.id == id)
                                    .map(|p| p.name.clone())
                                    .unwrap_or_else(|| id.clone()),
                            )
                        }
                    }
                    n => Some(format!("{n} projects")),
                };
                let (projects, project, on_project, search, query) = (
                    projects.clone(),
                    project.clone(),
                    on_project.clone(),
                    search.clone(),
                    query.clone(),
                );
                let item = MenuItem::submenu("Project", move |handle, _, cx| {
                    project_panel(
                        theme,
                        handle,
                        &projects,
                        &project,
                        has_general,
                        &on_project,
                        &search,
                        &query,
                        cx,
                    )
                })
                .icon(IconName::Folder.path());
                items.push(match project_value {
                    Some(name) => item.value(name),
                    None => item.value("All"),
                });
            }
            items
        },
    )
}

pub fn panel(theme: Theme) -> gpui::Div {
    div()
        .w(px(230.0))
        .py(px(4.0))
        .rounded(px(10.0))
        .bg(theme.menu)
        .border_1()
        .border_color(theme.border_strong)
        .shadow_lg()
        .flex()
        .flex_col()
}

fn environment_panel(
    theme: Theme,
    handle: &ContextMenuHandle,
    environments: &[EnvironmentRow],
    selected: Option<&str>,
    on_env: &Pick,
) -> AnyElement {
    let mut card = panel(theme).child(choice_row(
        "env-all",
        theme,
        None,
        "All environments",
        selected.is_none(),
        handle,
        {
            let on_env = on_env.clone();
            move |w, cx| (on_env)(None, w, cx)
        },
    ));
    for e in environments {
        let id = e.id.clone();
        let on_env = on_env.clone();
        let dot = match e.probe_state {
            ProbeState::Ok => theme.success,
            ProbeState::Failed => theme.warning,
            _ => theme.text_ghost,
        };
        let label = if e.probe_state == ProbeState::Failed {
            format!("{} (unreachable)", e.name)
        } else {
            e.name.clone()
        };
        card = card.child(choice_row(
            ElementId::Name(format!("env-{}", e.id).into()),
            theme,
            Some(dot),
            &label,
            selected == Some(e.id.as_str()),
            handle,
            move |w, cx| (on_env)(Some(id.clone()), w, cx),
        ));
    }
    card.into_any_element()
}

fn project_panel(
    theme: Theme,
    handle: &ContextMenuHandle,
    projects: &[ProjectInfo],
    selected: &std::collections::HashSet<String>,
    has_general: bool,
    on_project: &Pick,
    search: &Entity<ComposerInput>,
    query: &str,
    cx: &App,
) -> AnyElement {
    let mut list = div()
        .id("filter-project-list")
        .max_h(px(220.0))
        .overflow_y_scroll()
        .flex()
        .flex_col();
    let on_project_all = on_project.clone();
    list = list.child(choice_row(
        "project-all",
        theme,
        None,
        "All projects",
        selected.is_empty(),
        handle,
        move |w, cx| (on_project_all)(None::<String>, w, cx),
    ));
    if has_general && (query.is_empty() || "general".contains(query)) {
        let on_project = on_project.clone();
        list = list.child(toggle_row(
            "project-general",
            theme,
            "General",
            selected.contains(crate::layout::NO_PROJECT_KEY),
            move |w, cx| (on_project)(Some(crate::layout::NO_PROJECT_KEY.to_string()), w, cx),
        ));
    }
    for p in projects
        .iter()
        .filter(|p| query.is_empty() || p.name.to_lowercase().contains(query))
    {
        let id = p.id.clone();
        let on_project = on_project.clone();
        list = list.child(toggle_row(
            ElementId::Name(format!("project-{}", p.id).into()),
            theme,
            &p.name,
            selected.contains(&p.id),
            move |w, cx| (on_project)(Some(id.clone()), w, cx),
        ));
    }
    let focus = search.read(cx).focus();
    panel(theme)
        .child(
            div()
                .id("filter-project-find")
                .flex_none()
                .mx(px(8.0))
                .mb(px(6.0))
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(theme.border_strong)
                .bg(theme.inset)
                .flex()
                .items_center()
                .gap(px(6.0))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.focus(&focus, cx);
                })
                .child(app_icon(IconName::Search, 13.0, theme.text_ghost))
                .child(div().flex_1().min_w_0().child(search.clone())),
        )
        .child(list)
        .into_any_element()
}

fn row_base(id: impl Into<ElementId>, theme: Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .mx(px(4.0))
        .px(px(8.0))
        .min_h(px(30.0))
        .rounded(px(7.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(px(13.0))
        .text_color(theme.text)
        .cursor_default()
        .hover(move |s| s.bg(theme.overlay))
}

pub fn choice_row(
    id: impl Into<ElementId>,
    theme: Theme,
    dot: Option<gpui::Hsla>,
    label: &str,
    selected: bool,
    handle: &ContextMenuHandle,
    on_pick: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let handle = handle.clone();
    row_base(id, theme)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            handle.close(window, cx);
            on_pick(window, cx);
            window.refresh();
            cx.stop_propagation();
        })
        .when_some(dot, |el, color| {
            el.child(div().size(px(6.0)).flex_none().rounded_full().bg(color))
        })
        .child(div().flex_1().min_w_0().truncate().child(label.to_string()))
        .when(selected, |el| {
            el.child(app_icon(IconName::Check, 13.0, theme.accent))
        })
        .into_any_element()
}

/// Like [`choice_row`], but picking keeps the menu open so more choices can
/// be toggled; the user dismisses it themselves.
fn toggle_row(
    id: impl Into<ElementId>,
    theme: Theme,
    label: &str,
    selected: bool,
    on_pick: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    row_base(id, theme)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            on_pick(window, cx);
            window.refresh();
            cx.stop_propagation();
        })
        .child(div().flex_1().min_w_0().truncate().child(label.to_string()))
        .when(selected, |el| {
            el.child(app_icon(IconName::Check, 13.0, theme.accent))
        })
        .into_any_element()
}

/// Dismissible chips for the filters in effect; empty when nothing is filtered.
pub fn filter_chips(
    theme: Theme,
    filter: &SidebarFilter,
    environments: &[EnvironmentRow],
) -> Option<AnyElement> {
    let mut chips = Vec::new();
    if let Some(id) = &filter.env {
        let name = environments
            .iter()
            .find(|e| &e.id == id)
            .map(|e| e.name.clone())
            .unwrap_or_else(|| id.clone());
        let on_env = filter.on_env.clone();
        chips.push(chip(
            theme,
            ElementId::Name("chip-env".into()),
            name,
            move |w, cx| (on_env)(None, w, cx),
        ));
    }
    let mut project_names: Vec<(String, String)> = filter
        .project
        .iter()
        .map(|id| {
            if id == crate::layout::NO_PROJECT_KEY {
                (id.clone(), "General".to_string())
            } else {
                (
                    id.clone(),
                    filter
                        .projects
                        .iter()
                        .find(|p| &p.id == id)
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| id.clone()),
                )
            }
        })
        .collect();
    project_names.sort_by(|a, b| a.1.cmp(&b.1));
    for (id, name) in project_names {
        let on_project = filter.on_project.clone();
        let id = id.clone();
        let chip_id = ElementId::Name(format!("chip-project-{id}").into());
        chips.push(chip(theme, chip_id, name, move |w, cx| {
            (on_project)(Some(id.clone()), w, cx)
        }));
    }
    if chips.is_empty() {
        return None;
    }
    Some(
        div()
            .pb(px(4.0))
            .px(px(6.0))
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .children(chips)
            .into_any_element(),
    )
}

fn chip(
    theme: Theme,
    id: ElementId,
    label: String,
    on_clear: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .h(px(22.0))
        .px(px(8.0))
        .max_w(px(180.0))
        .rounded_full()
        .bg(theme.accent.opacity(0.16))
        .flex()
        .items_center()
        .gap(px(4.0))
        .cursor_pointer()
        .on_click(move |_, window, cx| on_clear(window, cx))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(11.5))
                .text_color(theme.accent)
                .child(label),
        )
        .child(app_icon(IconName::X, 10.0, theme.accent))
        .into_any_element()
}
