//! The GitHub section shared by the two project menus — the docked footer's
//! project dropdown and the floating composer card's. One builder, so the
//! rows ("Loading repositories…", the connect handoff, Retry) behave
//! identically everywhere a project is picked.
//!
//! The parent owns all backend calls; this only paints state and forwards
//! callbacks, like the menus that embed it.

use std::rc::Rc;

use console_core::GithubRepo;
use gpui::{App, IntoElement, ParentElement, Styled, Window, div, px};

use crate::primitives::{IconName, MenuItem, icon};
use crate::theme::Theme;

#[allow(clippy::type_complexity)]
pub fn github_menu_section(
    repos: Option<Rc<[GithubRepo]>>,
    loading: bool,
    has_error: bool,
    on_open: &Rc<dyn Fn(GithubRepo, &mut Window, &mut App) + 'static>,
    on_refresh: &Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_connect: &Rc<dyn Fn(&mut Window, &mut App) + 'static>,
) -> Vec<MenuItem> {
    let mut items = vec![MenuItem::Header("GitHub".into())];
    if loading {
        items.push(MenuItem::new("Loading repositories…", |_, _| {}).disabled(true));
        return items;
    }
    if let Some(repos) = repos {
        if repos.is_empty() {
            items.push(MenuItem::new("No repositories found", |_, _| {}).disabled(true));
        }
        for repo in repos.iter().take(20) {
            let repo_for_render = repo.clone();
            let repo_for_click = repo.clone();
            let on_open = on_open.clone();
            items.push(
                MenuItem::custom(move |_window, cx| {
                    let theme = Theme::current(cx);
                    let label = match repo_for_render.full_name.split_once('/') {
                        Some((owner, name)) => div()
                            .flex()
                            .items_center()
                            .flex_1()
                            .min_w_0()
                            .max_w(px(206.0))
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(theme.text_tertiary)
                                    .child(format!("{owner}/")),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(theme.text_secondary)
                                    .child(name.to_owned()),
                            ),
                        None => div()
                            .flex_1()
                            .min_w_0()
                            .max_w(px(206.0))
                            .truncate()
                            .text_color(theme.text_secondary)
                            .child(repo_for_render.name.clone()),
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .flex_1()
                        .min_w_0()
                        .child(icon(IconName::Github.path(), 12.0, theme.text_secondary))
                        .child(label)
                        .into_any_element()
                })
                .on_click(move |window, cx| {
                    (on_open)(repo_for_click.clone(), window, cx);
                }),
            );
        }
        items.push(
            MenuItem::new("Refresh", {
                let on_refresh = on_refresh.clone();
                move |window, cx| {
                    (on_refresh)(window, cx);
                }
            })
            .icon(IconName::Refresh.path()),
        );
        return items;
    }
    if has_error {
        // A real failure (network, server). The text is too long for a menu
        // row — it is logged by the caller — so the row stays inert and the
        // retry sits under it.
        items.push(MenuItem::new("Couldn't load repositories", |_, _| {}).disabled(true));
        items.push(
            MenuItem::new("Retry", {
                let on_refresh = on_refresh.clone();
                move |window, cx| {
                    (on_refresh)(window, cx);
                }
            })
            .icon(IconName::Refresh.path()),
        );
        return items;
    }
    // Not connected: the fetch reports this as a state, not an error. Offer
    // the handoff to Settings > Providers.
    items.push(
        MenuItem::new("Connect GitHub…", {
            let on_connect = on_connect.clone();
            move |window, cx| {
                (on_connect)(window, cx);
            }
        })
        .icon(IconName::Github.path()),
    );
    items
}
