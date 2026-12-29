//! Prompt settings tab: list, enable/disable, add/edit, and delete.
//! State lives on `SettingsWindow`; the app keeps a copy for chat chips.

use std::rc::Rc;

use console_core::{ConsoleClient, CreatePromptRequest, ProjectInfo, Prompt, UpdatePromptRequest};
use console_ui::input::ComposerInput;
use console_ui::primitives::icons::{IconName, app_icon};
use console_ui::settings::{Modal, PromptsPage};
use console_ui::theme::Theme;
use console_ui::{ContextMenuHandle, MenuAlign, MenuItem, dropdown_menu};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::settings_window::SettingsWindow;
use crate::state::ConsoleDesktopApp;

pub struct PromptTabState {
    app: gpui::WeakEntity<ConsoleDesktopApp>,
    pub prompts: Vec<Prompt>,
    pub projects: Vec<ProjectInfo>,
    pub is_modal_open: bool,
    pub editing_id: Option<String>,
    pub name_input: Entity<ComposerInput>,
    pub content_input: Entity<ComposerInput>,
    pub global: bool,
    pub project_id: Option<String>,
    pub project_menu: ContextMenuHandle,
    pub action_error: Option<String>,
    /// The one prompt toggle still running, and any tapped while it ran.
    pub toggles: console_ui::settings::PendingToggle,
    pub is_submitting: bool,
    pub is_loading: bool,
}

impl PromptTabState {
    pub fn new(
        app: gpui::WeakEntity<ConsoleDesktopApp>,
        window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        let name_input = cx.new(|cx| {
            let mut input = ComposerInput::new(window, cx);
            input.set_placeholder("Release notes", cx);
            input
        });
        let content_input = cx.new(|cx| {
            let mut input = ComposerInput::new(window, cx);
            input.set_placeholder("What should the agent do?", cx);
            input
        });
        Self {
            app,
            prompts: Vec::new(),
            projects: Vec::new(),
            is_modal_open: false,
            editing_id: None,
            name_input,
            content_input,
            global: false,
            project_id: None,
            project_menu: ContextMenuHandle::new(cx),
            action_error: None,
            toggles: console_ui::settings::PendingToggle::default(),
            is_submitting: false,
            is_loading: false,
        }
    }

    /// Read one server's prompts and projects, then mirror the prompt list on
    /// the app so chat chips stay current.
    pub fn fetch_for(
        &mut self,
        server: Option<String>,
        client: ConsoleClient,
        cx: &mut Context<SettingsWindow>,
    ) {
        self.is_loading = true;
        cx.notify();
        let app = self.app.clone();
        cx.spawn(async move |entity, cx| {
            let (prompts, projects) =
                futures::join!(client.prompts.list(None), client.projects.list());
            let _ = cx.update(|cx| {
                let still_shown = app
                    .upgrade()
                    .is_some_and(|app| app.read(cx).settings_still_shows(&server));
                if !still_shown {
                    return;
                }
                let _ = app.update(cx, |this, _cx| {
                    if let Some(id) = &server {
                        if let Ok(list) = &prompts {
                            this.saved_prompts_by_server
                                .insert(id.clone(), Rc::from(list.clone()));
                        }
                    }
                });
                let _ = entity.update(cx, |window: &mut SettingsWindow, cx| {
                    if let Ok(list) = prompts {
                        window.prompts.prompts = list;
                    }
                    if let Ok(list) = projects {
                        window.prompts.projects = list;
                    }
                    window.prompts.is_loading = false;
                    cx.notify();
                });
            });
        })
        .detach();
    }

    pub(crate) fn apply_prompt(&mut self, prompt: Prompt) {
        if let Some(existing) = self.prompts.iter_mut().find(|p| p.id == prompt.id) {
            *existing = prompt;
        } else {
            self.prompts.push(prompt);
        }
    }

    /// Flip a prompt row now; its toggle starts once the one ahead finishes.
    fn set_enabled(&mut self, id: &str, enabled: bool) {
        for prompt in &mut self.prompts {
            if prompt.id == id {
                prompt.enabled = enabled;
            }
        }
    }

    pub(crate) fn remove_prompt(&mut self, id: &str) {
        self.prompts.retain(|prompt| prompt.id != id);
    }

    pub fn render_tab(
        &self,
        _window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> gpui::AnyElement {
        let on_open_add = {
            let entity = cx.entity();
            let name_input = self.name_input.clone();
            let content_input = self.content_input.clone();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                name_input.update(cx, |input, cx| input.clear(cx));
                content_input.update(cx, |input, cx| input.clear(cx));
                entity.update(cx, |window: &mut SettingsWindow, cx| {
                    window.prompts.editing_id = None;
                    window.prompts.global = false;
                    window.prompts.project_id =
                        window.prompts.projects.first().map(|p| p.id.clone());
                    window.prompts.action_error = None;
                    window.prompts.is_modal_open = true;
                    cx.notify();
                });
            })
        };

        let on_open_edit = {
            let entity = cx.entity();
            let name_input = self.name_input.clone();
            let content_input = self.content_input.clone();
            Rc::new(move |id: String, _: &mut Window, cx: &mut App| {
                entity.update(cx, |window: &mut SettingsWindow, cx| {
                    let Some(prompt) = window.prompts.prompts.iter().find(|p| p.id == id).cloned()
                    else {
                        return;
                    };
                    name_input.update(cx, |input, cx| input.set_content(prompt.name.clone(), cx));
                    content_input.update(cx, |input, cx| {
                        input.set_content(prompt.content.clone(), cx)
                    });
                    window.prompts.editing_id = Some(id);
                    window.prompts.global = prompt.project_id.is_empty();
                    window.prompts.project_id = if prompt.project_id.is_empty() {
                        window.prompts.projects.first().map(|p| p.id.clone())
                    } else {
                        Some(prompt.project_id)
                    };
                    window.prompts.action_error = None;
                    window.prompts.is_modal_open = true;
                    cx.notify();
                });
            })
        };

        let on_toggle = {
            let entity = cx.entity();
            let app = self.app.clone();
            Rc::new(
                move |id: String, enabled: bool, _: &mut Window, cx: &mut App| {
                    let Some(app_entity) = app.upgrade() else {
                        return;
                    };
                    // Flip the tapped row now; the saved prompt replaces it, or a failure reverts it.
                    // While one toggle runs, later taps are queued and start from run_prompt_toggle.
                    let started = entity.update(cx, |window: &mut SettingsWindow, cx| {
                        let state = &mut window.prompts;
                        state.set_enabled(&id, enabled);
                        let started = state.toggles.begin(id.clone(), enabled).is_some();
                        cx.notify();
                        started
                    });
                    if started {
                        run_prompt_toggle(entity.clone(), app_entity, id, enabled, cx);
                    }
                },
            )
        };

        let on_delete = {
            let entity = cx.entity();
            let app = self.app.clone();
            Rc::new(move |id: String, _: &mut Window, cx: &mut App| {
                let entity = entity.clone();
                let Some(app_entity) = app.upgrade() else {
                    return;
                };
                let server = app_entity.read(cx).settings_server_id();
                let client = app_entity.read(cx).client_for_selected_server();
                cx.spawn(async move |cx| {
                    if client.prompts.delete(&id).await.is_ok() {
                        let _ = cx.update(|cx| {
                            let mut prompts = Vec::new();
                            let _ = entity.update(cx, |window: &mut SettingsWindow, cx| {
                                window.prompts.remove_prompt(&id);
                                prompts = window.prompts.prompts.clone();
                                cx.notify();
                            });
                            mirror_prompts_to_app(&app_entity, &server, &prompts, cx);
                        });
                    }
                })
                .detach();
            })
        };

        PromptsPage {
            prompts: Rc::from(self.prompts.clone()),
            projects: Rc::from(self.projects.clone()),
            loading: self.is_loading,
            pending: self.toggles.pending.clone(),
            on_open_add,
            on_open_edit,
            on_toggle,
            on_delete,
        }
        .into_any_element()
    }

    pub fn render_modal(
        &self,
        _window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> gpui::AnyElement {
        let theme = Theme::current(cx);
        let entity = cx.entity();
        let app = self.app.clone();
        let name_input = self.name_input.clone();
        let content_input = self.content_input.clone();
        let close_entity = entity.clone();
        let on_close = Rc::new(move |_: &mut Window, cx: &mut App| {
            close_entity.update(cx, |window: &mut SettingsWindow, cx| {
                window.prompts.is_modal_open = false;
                window.prompts.action_error = None;
                cx.notify();
            });
        });
        let close_backdrop = on_close.clone();

        let global_entity = entity.clone();
        let on_global = Rc::new(move |global: bool, _: &mut Window, cx: &mut App| {
            global_entity.update(cx, |window: &mut SettingsWindow, cx| {
                window.prompts.global = global;
                if global {
                    window.prompts.project_id = None;
                } else if window.prompts.project_id.is_none() {
                    window.prompts.project_id =
                        window.prompts.projects.first().map(|p| p.id.clone());
                }
                cx.notify();
            });
        });
        let on_project = {
            let entity = cx.entity();
            Rc::new(move |id: String, _: &mut Window, cx: &mut App| {
                entity.update(cx, |window: &mut SettingsWindow, cx| {
                    window.prompts.project_id = Some(id);
                    cx.notify();
                });
            })
        };

        let save_entity = entity;
        let on_save = Rc::new(move |_: &mut Window, cx: &mut App| {
            let entity = save_entity.clone();
            let Some(app_entity) = app.upgrade() else {
                return;
            };
            let already_saving = app_entity
                .read(cx)
                .settings_view
                .clone()
                .is_some_and(|view| view.read(cx).prompts.is_submitting);
            if already_saving {
                return;
            }
            let name = name_input.read(cx).content().trim().to_string();
            let content = content_input.read(cx).content().trim().to_string();
            let editing_id = app_entity
                .read(cx)
                .settings_view
                .clone()
                .and_then(|view| view.read(cx).prompts.editing_id.clone());
            let global = app_entity
                .read(cx)
                .settings_view
                .clone()
                .is_some_and(|view| view.read(cx).prompts.global);
            let project_id = app_entity.read(cx).settings_view.clone().and_then(|view| {
                let state = &view.read(cx).prompts;
                if global {
                    None
                } else {
                    state.project_id.clone()
                }
            });
            if name.is_empty() || content.is_empty() {
                entity.update(cx, |window: &mut SettingsWindow, cx| {
                    window.prompts.action_error = Some("Name and prompt are both required.".into());
                    cx.notify();
                });
                return;
            }
            let server = app_entity.read(cx).settings_server_id();
            let client = app_entity.read(cx).client_for_selected_server();
            let scope = project_id.unwrap_or_default();
            entity.update(cx, |window: &mut SettingsWindow, cx| {
                window.prompts.is_submitting = true;
                window.prompts.action_error = None;
                cx.notify();
            });
            let app_for_mirror = app_entity;
            cx.spawn(async move |cx| {
                let result = match editing_id {
                    Some(id) => {
                        let patch = UpdatePromptRequest {
                            name: Some(name),
                            content: Some(content),
                            enabled: None,
                            project_id: Some(scope),
                        };
                        client.prompts.update(&id, &patch).await
                    }
                    None => {
                        let body = CreatePromptRequest {
                            name,
                            content,
                            project_id: scope,
                        };
                        client.prompts.create(&body).await
                    }
                };
                let _ = cx.update(|cx| match result {
                    Ok(prompt) => {
                        let mut prompts = Vec::new();
                        let _ = entity.update(cx, |window: &mut SettingsWindow, cx| {
                            window.prompts.is_submitting = false;
                            window.prompts.is_modal_open = false;
                            window.prompts.apply_prompt(prompt);
                            prompts = window.prompts.prompts.clone();
                            cx.notify();
                        });
                        mirror_prompts_to_app(&app_for_mirror, &server, &prompts, cx);
                    }
                    Err(error) => {
                        let _ = entity.update(cx, |window: &mut SettingsWindow, cx| {
                            window.prompts.is_submitting = false;
                            window.prompts.action_error = Some(error.to_string());
                            cx.notify();
                        });
                    }
                });
            })
            .detach();
        });

        let projects = self.projects.clone();
        let project_id = self.project_id.clone();
        let global = self.global;

        Modal {
            title: if self.editing_id.is_some() {
                "Edit prompt".to_string()
            } else {
                "Add prompt".to_string()
            },
            width: 520.0,
            content: div()
                .id("prompt-modal-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(field("Name", self.name_input.clone(), cx))
                .child(field("Prompt", self.content_input.clone(), cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(label("Scope", cx))
                        .child(scope_segmented(global, on_global.clone(), cx))
                        .when(!global, |el| {
                            let project_label = projects
                                .iter()
                                .find(|project| Some(&project.id) == project_id.as_ref())
                                .map(|project| project.name.clone())
                                .filter(|name| !name.is_empty())
                                .unwrap_or_else(|| "Choose project".to_string());
                            let menu_projects = projects.clone();
                            let menu_selected = project_id.clone();
                            let menu_on_project = on_project.clone();
                            el.child(dropdown_menu(
                                div()
                                    .id("prompt-project-trigger")
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(theme.border)
                                    .bg(theme.canvas)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(16.0))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(theme.text)
                                    .child(project_label)
                                    .child(app_icon(
                                        IconName::ChevronDown,
                                        12.0,
                                        theme.text_secondary,
                                    )),
                                "prompt-project-menu",
                                &self.project_menu,
                                MenuAlign::BelowLeft,
                                move |_cx| {
                                    if menu_projects.is_empty() {
                                        vec![
                                            MenuItem::new("No projects on this server", |_, _| {})
                                                .disabled(true),
                                        ]
                                    } else {
                                        menu_projects
                                            .iter()
                                            .map(|project| {
                                                let id = project.id.clone();
                                                let selected =
                                                    menu_selected.as_deref() == Some(id.as_str());
                                                let on_pick = menu_on_project.clone();
                                                let label = if project.name.is_empty() {
                                                    project.path.clone()
                                                } else {
                                                    project.name.clone()
                                                };
                                                MenuItem::new(label, move |window, cx| {
                                                    on_pick(id.clone(), window, cx)
                                                })
                                                .selected(selected)
                                            })
                                            .collect()
                                    }
                                },
                            ))
                        }),
                )
                .when_some(self.action_error.clone(), |el, error| {
                    el.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.danger)
                            .child(error),
                    )
                })
                .into_any_element(),
            footer: div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(
                    div()
                        .id("btn-prompt-cancel")
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(theme.border)
                        .text_size(px(12.0))
                        .text_color(theme.text)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, {
                            let close = on_close.clone();
                            move |_, window, cx| {
                                cx.stop_propagation();
                                close(window, cx);
                            }
                        })
                        .child("Cancel"),
                )
                .child(
                    div()
                        .id("btn-prompt-save")
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(theme.accent)
                        .text_size(px(12.0))
                        .text_color(theme.on_inverse)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_save(window, cx);
                        })
                        .child(if self.is_submitting {
                            "Saving..."
                        } else {
                            "Save prompt"
                        }),
                )
                .into_any_element(),
            on_close: close_backdrop,
        }
        .into_any_element()
    }
}

/// Send one prompt toggle to the server, then start the queued one, if any.
fn run_prompt_toggle(
    entity: Entity<SettingsWindow>,
    app: Entity<ConsoleDesktopApp>,
    id: String,
    enabled: bool,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let (server, client) = cx.update(|cx| {
            let app = app.read(cx);
            (app.settings_server_id(), app.client_for_selected_server())
        });
        let pat = UpdatePromptRequest {
            name: None,
            content: None,
            enabled: Some(enabled),
            project_id: None,
        };
        let saved = client.prompts.update(&id, &pat).await;
        let mut prompts = Vec::new();
        let _ = cx.update(|cx| {
            let _ = entity.update(cx, |window: &mut SettingsWindow, cx| {
                let state = &mut window.prompts;
                match &saved {
                    Ok(prompt) => state.apply_prompt(prompt.clone()),
                    // Undo the tap; the list from the server wins.
                    Err(_) => state.set_enabled(&id, !enabled),
                }
                prompts = state.prompts.clone();
                cx.notify();
            });
            mirror_prompts_to_app(&app, &server, &prompts, cx);
            let next = entity.update(cx, |window: &mut SettingsWindow, cx| {
                let next = window.prompts.toggles.finish();
                cx.notify();
                next
            });
            if let Some((next_id, next_enabled)) = next {
                run_prompt_toggle(entity.clone(), app.clone(), next_id, next_enabled, cx);
            }
        });
    })
    .detach();
}

fn mirror_prompts_to_app(
    app: &gpui::Entity<ConsoleDesktopApp>,
    server: &Option<String>,
    prompts: &[Prompt],
    cx: &mut App,
) {
    let Some(server) = server else {
        return;
    };
    let prompts = prompts.to_vec();
    let _ = app.update(cx, |app, cx| {
        app.replace_saved_prompts(server.clone(), prompts, cx)
    });
}

/// Two-option segmented selector for the prompt's scope: Global vs one project.
/// Selecting either side always switches the other side off, so the choice is
/// never stuck on Global.
fn scope_segmented(
    global: bool,
    on_global: Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>,
    cx: &App,
) -> gpui::AnyElement {
    let theme = Theme::current(cx);
    let on_global_true = on_global.clone();
    let on_global_false = on_global;
    div()
        .flex()
        .items_center()
        .rounded(px(6.0))
        .border_1()
        .border_color(theme.border)
        .overflow_hidden()
        .child(scope_option(
            "Global",
            global,
            move |window, cx| on_global_true(true, window, cx),
            cx,
        ))
        .child(scope_option(
            "Project",
            !global,
            move |window, cx| on_global_false(false, window, cx),
            cx,
        ))
        .into_any_element()
}

fn scope_option<F>(text: &'static str, selected: bool, on_click: F, cx: &App) -> gpui::AnyElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    let theme = Theme::current(cx);
    div()
        .flex_1()
        .py(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(if selected {
            theme.accent.opacity(0.2)
        } else {
            theme.overlay
        })
        .text_size(px(12.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(if selected {
            theme.text
        } else {
            theme.text_secondary
        })
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(text.to_string())
        .into_any_element()
}

fn label(text: &str, cx: &App) -> gpui::AnyElement {
    let theme = Theme::current(cx);
    div()
        .text_size(px(12.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(theme.text)
        .child(text.to_string())
        .into_any_element()
}

fn field(caption: &str, input: Entity<ComposerInput>, cx: &App) -> gpui::AnyElement {
    let theme = Theme::current(cx);
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(label(caption, cx))
        .child(
            div()
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.canvas)
                .child(input),
        )
        .into_any_element()
}
