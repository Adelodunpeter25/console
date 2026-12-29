use super::kit::{card, empty, icon_action, icon_button_labelled, page, row, row_text, section};
use crate::primitives::icons::{IconName, app_icon};
use crate::theme::Theme;
use console_core::types::ProjectInfo;
use gpui::{App, ElementId, IntoElement, ParentElement, RenderOnce, Window};
use std::rc::Rc;

#[derive(IntoElement)]
pub struct ProjectsPage {
    pub projects: Rc<[ProjectInfo]>,
    pub on_add_project: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    pub on_remove_project: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
}

impl RenderOnce for ProjectsPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let on_add = self.on_add_project.clone();
        let on_remove = self.on_remove_project.clone();

        let add = icon_button_labelled(
            &theme,
            "btn-add-project",
            IconName::FolderNew,
            "Open project",
            true,
            move |window, cx| (on_add)(window, cx),
        );

        let body = if self.projects.is_empty() {
            empty(&theme, IconName::Folder, "No active projects found.")
        } else {
            let rows = self.projects.iter().enumerate().map(|(index, proj)| {
                let proj_id = proj.id.clone();
                let on_rem = on_remove.clone();
                row(&theme, index)
                    .child(app_icon(IconName::Folder, 18.0, theme.text_secondary))
                    .child(row_text(
                        &theme,
                        proj.name.clone(),
                        proj.path.clone(),
                        theme.text_secondary,
                    ))
                    .child(icon_action(
                        &theme,
                        ElementId::from(format!("btn-remove-proj-{}", proj.id)),
                        IconName::TrashBinMinimalistic,
                        theme.text_tertiary,
                        move |window, cx| (on_rem)(proj_id.clone(), window, cx),
                    ))
            });
            section(
                &theme,
                "Active projects",
                None::<gpui::Div>,
                card(&theme).children(rows),
            )
        };

        page(
            &theme,
            "Projects",
            "Folders your agents and local tools can work in.",
            Some(add.into_any_element()),
        )
        .child(body)
    }
}
