//! The active projects page, as GPUI `projects_page.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/projects_page.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use crate::icons::{IconName, app_icon};
use console_core::ProjectInfo;
use std::rc::Rc;
use zgx::compose::View;

pub struct ProjectsPage {
    pub projects: Rc<[ProjectInfo]>,
    pub on_add_project: Rc<dyn Fn()>,
    pub on_remove_project: Rc<dyn Fn(String)>,
}

impl ProjectsPage {
    pub fn view(&self) -> View {
        let on_remove = self.on_remove_project.clone();

        column()
            .gap(16.)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(page_header(
                        "Active Projects",
                        "Working directories accessible to local tools and agents.",
                    ))
                    .child(
                        accent_button("Open Project", {
                            let f = self.on_add_project.clone();
                            move || f()
                        })
                        .child(
                            row()
                                .text_color(on_inverse())
                                .child(app_icon(IconName::Folder, 13.)),
                        ),
                    ),
            )
            .child(if self.projects.is_empty() {
                column()
                    .p(24.)
                    .rounded(8.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.surface"))
                    .items_center()
                    .justify_center()
                    .gap(8.)
                    .child(
                        row()
                            .text_color(t("console.text_ghost"))
                            .child(app_icon(IconName::Folder, 24.)),
                    )
                    .child(
                        text("No active projects found.")
                            .text_size(13.)
                            .text_color(t("console.text_secondary")),
                    )
            } else {
                column().gap(8.).children(self.projects.iter().map(|proj| {
                    let proj_id = proj.id.clone();
                    row()
                        .p(12.)
                        .rounded(8.)
                        .border(1.)
                        .border_color(t("console.border"))
                        .bg(t("console.surface"))
                        .items_center()
                        .justify_between()
                        .child(
                            row()
                                .gap(10.)
                                .items_center()
                                .child(
                                    row()
                                        .text_color(t("console.accent"))
                                        .child(app_icon(IconName::Folder, 16.)),
                                )
                                .child(
                                    column()
                                        .gap(2.)
                                        .child(
                                            text(proj.name.clone())
                                                .text_size(13.5)
                                                .font_weight(500)
                                                .text_color(t("console.text")),
                                        )
                                        .child(
                                            text(proj.path.clone())
                                                .text_size(11.5)
                                                .min_w(0.)
                                                .truncate()
                                                .text_color(t("console.text_tertiary")),
                                        ),
                                ),
                        )
                        .child(
                            button()
                                .px(6.)
                                .py(4.)
                                .rounded(5.)
                                .cursor(Cursor::Pointer)
                                .hover(|s| s.bg(t("console.overlay_strong")))
                                .on_click({
                                    let on_remove = on_remove.clone();
                                    let proj_id = proj_id.clone();
                                    move || on_remove(proj_id.clone())
                                })
                                .child(
                                    row()
                                        .text_color(t("console.text_ghost"))
                                        .child(app_icon(IconName::TrashBinMinimalistic, 13.)),
                                ),
                        )
                }))
            })
    }
}
