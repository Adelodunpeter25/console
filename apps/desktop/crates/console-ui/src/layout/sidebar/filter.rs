//! The sidebar's filter button, its two-level menu, and the active-filter chips.

use std::rc::Rc;

use console_core::ProjectInfo;
use gpui::{
    AnyElement, App, ElementId, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::input::ComposerInput;
use crate::primitives::menu::{ContextMenuHandle, MenuAlign, popover};
use crate::primitives::tooltip::Tooltip;
use crate::primitives::{IconName, app_icon};
use crate::settings::{EnvironmentRow, ProbeState};
use crate::theme::Theme;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FilterSection {
    Environment,
    Project,
}

type Pick = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;

pub struct SidebarFilter {
    pub menu: ContextMenuHandle,
    pub section: Option<FilterSection>,
    pub search: Entity<ComposerInput>,
    pub search_query: String,
    pub env: Option<String>,
    pub project: Option<String>,
    pub projects: Vec<ProjectInfo>,
    pub on_section: Rc<dyn Fn(Option<FilterSection>, &mut Window, &mut App)>,
    pub on_env: Pick,
    pub on_project: Pick,
}

impl SidebarFilter {
    pub fn is_active(&self) -> bool {
        self.env.is_some() || self.project.is_some()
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
            if active { theme.accent } else { theme.text_secondary },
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

    let section = filter.section;
    let search = filter.search.clone();
    let query = filter.search_query.trim().to_lowercase();
    let env = filter.env.clone();
    let project = filter.project.clone();
    let projects = filter.projects.clone();
    let environments = environments.to_vec();
    let on_section = filter.on_section.clone();
    let on_env = filter.on_env.clone();
    let on_project = filter.on_project.clone();

    popover(
        trigger,
        &filter.menu,
        MenuAlign::BelowLeft,
        move |handle, _window, _cx| {
            let panel = || {
                div()
                    .w(px(240.0))
                    .py(px(4.0))
                    .rounded(px(10.0))
                    .bg(theme.menu)
                    .border_1()
                    .border_color(theme.border_strong)
                    .shadow_lg()
                    .flex()
                    .flex_col()
            };
            let env_value = env
                .as_deref()
                .and_then(|id| environments.iter().find(|e| e.id == id))
                .map(|e| e.name.clone());
            let project_value = project
                .as_deref()
                .and_then(|id| projects.iter().find(|p| p.id == id))
                .map(|p| p.name.clone());
            let show_env = environments.len() > 1;
            let open = |target: FilterSection| {
                let on_section = on_section.clone();
                move |window: &mut Window, cx: &mut App| {
                    (on_section)(Some(target), window, cx)
                }
            };

            let main = panel()
                .when(show_env, |card| {
                    card.child(parent_row(
                        "filter-env",
                        theme,
                        IconName::Server,
                        "Environment",
                        env_value,
                        section == Some(FilterSection::Environment),
                        open(FilterSection::Environment),
                    ))
                })
                .when(!projects.is_empty(), |card| {
                    card.child(parent_row(
                        "filter-project",
                        theme,
                        IconName::Folder,
                        "Project",
                        project_value,
                        section == Some(FilterSection::Project),
                        open(FilterSection::Project),
                    ))
                });

            let flyout = section.map(|which| match which {
                FilterSection::Environment => {
                    let mut card = panel().child(choice_row(
                        "env-all",
                        theme,
                        None,
                        "All environments",
                        env.is_none(),
                        handle,
                        {
                            let on_env = on_env.clone();
                            move |w, cx| (on_env)(None, w, cx)
                        },
                    ));
                    for e in &environments {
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
                            env.as_deref() == Some(e.id.as_str()),
                            handle,
                            move |w, cx| (on_env)(Some(id.clone()), w, cx),
                        ));
                    }
                    card
                }
                FilterSection::Project => {
                    let mut list = div()
                        .id("filter-project-list")
                        .max_h(px(220.0))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .child(choice_row(
                            "project-all",
                            theme,
                            None,
                            "All projects",
                            project.is_none(),
                            handle,
                            {
                                let on_project = on_project.clone();
                                move |w, cx| (on_project)(None, w, cx)
                            },
                        ));
                    for p in projects
                        .iter()
                        .filter(|p| query.is_empty() || p.name.to_lowercase().contains(&query))
                    {
                        let id = p.id.clone();
                        let on_project = on_project.clone();
                        list = list.child(choice_row(
                            ElementId::Name(format!("project-{}", p.id).into()),
                            theme,
                            None,
                            &p.name,
                            project.as_deref() == Some(p.id.as_str()),
                            handle,
                            move |w, cx| (on_project)(Some(id.clone()), w, cx),
                        ));
                    }
                    panel()
                        .child(
                            div()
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
                                .child(app_icon(IconName::Search, 13.0, theme.text_ghost))
                                .child(div().flex_1().min_w_0().child(search.clone())),
                        )
                        .child(list)
                }
            });
            // Lines the flyout up with the row that opened it.
            let flyout_offset = if show_env && section == Some(FilterSection::Project) {
                30.0
            } else {
                0.0
            };

            // One element, so the outside-click test covers the flyout too.
            div()
                .id("sidebar-filter-card")
                .flex()
                .items_start()
                .gap(px(4.0))
                .child(main)
                .when_some(flyout, |row, flyout| {
                    row.child(div().mt(px(flyout_offset)).child(flyout))
                })
                .into_any_element()
        },
    )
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

fn parent_row(
    id: &'static str,
    theme: Theme,
    icon: IconName,
    label: &str,
    value: Option<String>,
    open: bool,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let on_open = Rc::new(on_open);
    row_base(id, theme)
        .when(open, |el| el.bg(theme.overlay))
        .on_hover({
            let on_open = on_open.clone();
            move |hovered, window, cx| {
                if *hovered && !open {
                    on_open(window, cx);
                }
            }
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            on_open(window, cx);
            cx.stop_propagation();
        })
        .child(app_icon(icon, 14.0, theme.text_secondary))
        .child(div().child(label.to_string()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_right()
                .text_size(px(11.5))
                .text_color(if value.is_some() { theme.accent } else { theme.text_tertiary })
                .child(value.unwrap_or_else(|| "All".to_string())),
        )
        .child(app_icon(IconName::ChevronRight, 12.0, theme.text_tertiary))
        .into_any_element()
}

fn choice_row(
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
        chips.push(chip(theme, "chip-env", name, move |w, cx| (on_env)(None, w, cx)));
    }
    if let Some(id) = &filter.project {
        let name = filter
            .projects
            .iter()
            .find(|p| &p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| id.clone());
        let on_project = filter.on_project.clone();
        chips.push(chip(theme, "chip-project", name, move |w, cx| {
            (on_project)(None, w, cx)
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
    id: &'static str,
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
