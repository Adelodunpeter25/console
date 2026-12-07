use zgx::{compose::prelude::*, reactive::Signal, theme::token};

use crate::icons::{IconName, app_icon};

pub fn workspaces_label(collapsed: Signal<bool>) -> View {
    let toggle = collapsed.clone();
    row()
        .id("sidebar-workspaces-toggle")
        .w_full()
        .h(28.)
        .mt(6.)
        .px(8.)
        .items_center()
        .justify_between()
        .hover(|style| style.bg(token("console.sidebar_item")))
        .child(
            text("My workspaces")
                .text_size(12.5)
                .font_weight(600)
                .text_color(token("console.text_tertiary")),
        )
        .child(
            row()
                .text_color(token("console.text_tertiary"))
                .child(app_icon(IconName::ChevronDown, 13.)),
        )
        .on_click(move || {
            toggle.set(!toggle.get());
        })
}

pub fn server_header(name: String, count: usize) -> View {
    row()
        .h(30.)
        .w_full()
        .mt(4.)
        .px(8.)
        .gap(7.)
        .items_center()
        .text_color(token("console.text_secondary"))
        .child(app_icon(IconName::Server, 13.))
        .child(
            text(name)
                .grow()
                .min_w(0.)
                .truncate()
                .text_size(14.5)
                .font_weight(600),
        )
        .child(
            text(count.to_string())
                .text_size(12.)
                .text_color(token("console.text_ghost")),
        )
}

pub fn project_header(
    key: String,
    label: String,
    count: usize,
    mut on_toggle: impl FnMut() + 'static,
    mut on_new: impl FnMut() + 'static,
) -> View {
    row()
        .id(format!("sidebar-project-header-{key}"))
        .h(32.)
        .w_full()
        .mt(4.)
        .px(8.)
        .items_center()
        .justify_between()
        .rounded(8.)
        .hover(|style| style.bg(token("console.sidebar_item")))
        .child(
            row()
                .grow()
                .min_w(0.)
                .gap(10.)
                .items_center()
                .text_color(token("console.text_ghost"))
                .child(app_icon(IconName::ChevronDown, 12.))
                .child(
                    text(label)
                        .min_w(0.)
                        .truncate()
                        .text_size(14.5)
                        .font_weight(600)
                        .text_color(token("console.text_secondary")),
                )
                .child(
                    text(count.to_string())
                        .text_size(12.)
                        .text_color(token("console.text_ghost")),
                )
                .on_click(move || on_toggle()),
        )
        .child(
            row()
                .w(20.)
                .h(20.)
                .shrink_0()
                .rounded(6.)
                .items_center()
                .justify_center()
                .text_color(token("console.text_secondary"))
                .hover(|style| style.bg(token("console.overlay")))
                .tooltip("New chat")
                .child(app_icon(IconName::Plus, 14.))
                .on_click(move || on_new()),
        )
}

pub fn section_header(label: &str, count: usize, mut on_toggle: impl FnMut() + 'static) -> View {
    row()
        .h(32.)
        .w_full()
        .mt(4.)
        .px(8.)
        .items_center()
        .justify_between()
        .rounded(8.)
        .hover(|style| style.bg(token("console.sidebar_item")))
        .child(
            row()
                .grow()
                .min_w(0.)
                .gap(10.)
                .items_center()
                .text_color(token("console.text_ghost"))
                .child(app_icon(IconName::ChevronDown, 12.))
                .child(
                    text(label.to_owned())
                        .text_size(14.5)
                        .font_weight(600)
                        .text_color(token("console.text_secondary")),
                )
                .child(
                    text(count.to_string())
                        .text_size(12.)
                        .text_color(token("console.text_ghost")),
                ),
        )
        .on_click(move || on_toggle())
}

pub fn search_results_header(label: String) -> View {
    row().h(28.).items_center().justify_between().child(
        row().h(22.).gap(4.).items_center().child(
            text(label)
                .text_size(14.5)
                .font_weight(600)
                .text_color(token("console.text")),
        ),
    )
}
