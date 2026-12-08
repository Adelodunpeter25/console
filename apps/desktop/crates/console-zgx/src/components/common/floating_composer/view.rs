use super::*;

/// The launcher card: a header of selectors, the prompt input, and a footer
/// row that ends in `Create ↵`. The GPUI version had ~25 builder callbacks;
/// the zgx port reads the same hooks from the state's signal fields, so the
/// card and the state can't drift apart.
#[allow(clippy::too_many_lines)]
pub(crate) fn floating_composer_view(state: &FloatingComposerState) -> View {
    if !state.open.get() {
        return div();
    }
    let projects = state.projects.get();
    let selected_project_id = state.selected_project_id.get();
    let has_project = selected_project_id.is_some();
    let submitting = state.submitting.get();
    let error = state.error.get();
    let plan_mode = state.approval_mode.get() == console_core::ApprovalMode::PlanMode;
    let branches = state.branches.get();
    let branch_choice = state.branch.get();

    let (project_label, project_is_none) = match projects
        .iter()
        .find(|p| Some(&p.id) == selected_project_id.as_ref())
    {
        Some(project) => (project.name.clone(), false),
        None => match selected_project_id.as_ref() {
            Some(_) => ("Select project".to_owned(), false),
            None => ("No project".to_owned(), true),
        },
    };

    let mut header = row().gap(6.).items_center();

    // Project chip + menu.
    let project_trigger = pill_trigger(
        if project_is_none {
            IconName::X
        } else {
            IconName::Folder
        },
        project_label,
        state.project_menu_open.clone(),
    );
    let project_rows: Vec<MenuRow> = {
        let on_choose = state.on_choose_project.get();
        let projects = projects.clone();
        let selected = selected_project_id.clone();
        let on_new = state.on_new_project.get();
        let on_none = state.on_no_project.get();
        let on_choose: StringAction = Rc::new(move |id| {
            if let Some(on_choose) = &on_choose {
                on_choose(id);
            }
        });
        let rows = project_menu_section(
            &projects,
            selected.clone(),
            true,
            &on_choose,
            Some(&ProjectMenuExtras {
                on_new_project: {
                    let on_new = on_new.clone();
                    Rc::new(move || {
                        if let Some(on_new) = &on_new {
                            on_new();
                        }
                    })
                },
                on_no_project: {
                    let on_none = on_none.clone();
                    Rc::new(move || {
                        if let Some(on_none) = &on_none {
                            on_none();
                        }
                    })
                },
                none_selected: selected.is_none(),
            }),
        );
        rows
    };
    header = header.child(
        popover(
            "floating-project-menu",
            state.project_menu_open.clone(),
            project_trigger,
        )
        .child(menu_rows(project_rows)),
    );

    // Branch chip: plain label until there is a project to read refs from.
    let branch_enabled = has_project && !branches.is_empty();
    let branch_label = if !has_project {
        "No branch".to_owned()
    } else if branches.is_empty() {
        "Loading…".to_owned()
    } else {
        branch_choice.label()
    };
    let branch_trigger = pill_trigger(
        IconName::GitBranch,
        branch_label,
        state.branch_menu_open.clone(),
    );
    let branch_control: View = if branch_enabled {
        let rows: Vec<MenuRow> = branch_menu_rows(&branches, &state);
        popover(
            "floating-branch-menu",
            state.branch_menu_open.clone(),
            branch_trigger,
        )
        .child(menu_rows(rows))
    } else {
        branch_trigger
    };
    header = header.child(branch_control);

    // Model chip.
    let model_label = state
        .selected_model
        .get()
        .as_ref()
        .map(|m| format_model_name(&m.model_id))
        .unwrap_or_else(|| "Model".to_owned());
    let model_trigger = pill_trigger(
        IconName::Sparkle,
        model_label,
        state.model_menu_open.clone(),
    );
    let selected_model = state.selected_model.get();
    let model_rows: Vec<MenuRow> = state
        .models_by_provider
        .get()
        .get(
            &selected_model
                .as_ref()
                .map(|m| m.provider.clone())
                .unwrap_or_default(),
        )
        .map(|models| {
            models
                .iter()
                .take(8)
                .map(|model| {
                    let model_id = model.id.clone();
                    let selected_signal = state.selected_model.clone();
                    let open = state.model_menu_open.clone();
                    MenuRow {
                        label: format_model_name(&model.id),
                        icon: None,
                        selected: selected_model
                            .as_ref()
                            .is_some_and(|s| s.model_id == model.id),
                        disabled: false,
                        on_click: Some(Rc::new(move || {
                            if let Some(selected) = selected_signal.get() {
                                let next = console_core::SelectedModel {
                                    provider: selected.provider,
                                    model_id: model_id.clone(),
                                };
                                selected_signal.set(Some(next));
                            }
                            open.set(false);
                        })),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    header = header.child(
        popover(
            "floating-model-menu",
            state.model_menu_open.clone(),
            model_trigger,
        )
        .child(menu_rows(model_rows)),
    );

    // Thinking-level chip.
    let thinking_label = state
        .thinking_level
        .get()
        .map(|level| format!("{level:?}"))
        .unwrap_or_else(|| "Thinking".to_owned());
    let thinking_trigger = pill_trigger(
        IconName::Brain,
        thinking_label,
        state.thinking_menu_open.clone(),
    );
    let thinking_rows: Vec<MenuRow> = state
        .supported_thinking_levels
        .get()
        .iter()
        .map(|level| {
            let level = *level;
            let level_signal = state.thinking_level.clone();
            let open = state.thinking_menu_open.clone();
            MenuRow {
                label: format!("{level:?}"),
                icon: None,
                selected: state.thinking_level.get() == Some(level),
                disabled: false,
                on_click: Some(Rc::new(move || {
                    level_signal.set(Some(level));
                    open.set(false);
                })),
            }
        })
        .collect();
    header = header.child(
        popover(
            "floating-thinking-menu",
            state.thinking_menu_open.clone(),
            thinking_trigger,
        )
        .child(menu_rows(thinking_rows)),
    );

    // Plan-mode stripes above the prompt, like the docked composer's.
    let mut card = column()
        .id("floating-composer-card")
        .w(640.)
        .rounded(12.)
        .border_1()
        .border_color(if plan_mode {
            gauge()
        } else {
            token("console.border").into()
        })
        .bg(token("console.composer"))
        .p(10.)
        .gap(8.)
        .child(header)
        .child(state.input.view());

    // Staged attachments and pending pastes as chips.
    let attachments = state.attachments.get();
    let pastes = state.pending_pastes.get();
    if !attachments.is_empty() || !pastes.is_empty() {
        let mut chips = row().gap(6.).flex_wrap();
        for _attachment in &attachments {
            chips = chips.child(
                row()
                    .px(8.)
                    .py(4.)
                    .rounded(6.)
                    .bg(token("console.overlay"))
                    .gap(6.)
                    .items_center()
                    .text_size(11.)
                    .text_color(token("console.text_secondary"))
                    .child(app_icon(IconName::File, 12.))
                    .child(text("image")),
            );
        }
        for paste in &pastes {
            chips = chips.child(
                row()
                    .px(8.)
                    .py(4.)
                    .rounded(6.)
                    .bg(token("console.overlay"))
                    .gap(6.)
                    .items_center()
                    .text_size(11.)
                    .text_color(token("console.text_secondary"))
                    .child(app_icon(IconName::DocumentAdd, 12.))
                    .child(text(paste.label.clone())),
            );
        }
        card = card.child(chips);
    }

    if let Some(error) = error {
        card = card.child(
            row()
                .w_full()
                .px(10.)
                .py(7.)
                .rounded(6.)
                .bg(token("console.surface"))
                .border(1.)
                .border_color(tinted(danger_rgb(), 0.35))
                .text_size(12.)
                .text_color(danger())
                .child(text(error)),
        );
    }

    // Footer: mic, approval mode, then Create.
    if state.mic_enabled.get() {
        let mic_state = MicState {
            enabled: true,
            recording: state.mic_recording.get(),
            elapsed_secs: 0,
            transcribing: state.mic_transcribing.get(),
        };
        card = card.child(mic_button(
            "floating",
            mic_state,
            Some(state_mic_toggle(state)),
        ));
    }
    let approval_label = state.approval_mode.get().label().to_owned();
    card = card.child(
        row()
            .items_center()
            .gap(6.)
            .child(
                row()
                    .px(8.)
                    .py(4.)
                    .rounded(6.)
                    .text_size(11.)
                    .text_color(token("console.text_tertiary"))
                    .child(text(approval_label)),
            )
            .child(div().grow())
            .child(
                row()
                    .id("floating-composer-create")
                    .px(10.)
                    .py(5.)
                    .rounded(7.)
                    .gap(6.)
                    .items_center()
                    .bg(token("console.accent"))
                    .cursor(Cursor::Pointer)
                    .on_click({
                        let action = floating_create_action(state);
                        move || action()
                    })
                    .text_size(12.)
                    .text_color(token("console.canvas"))
                    .child(text(if submitting { "Creating…" } else { "Create" }))
                    .child(app_icon(IconName::Return, 12.)),
            ),
    );

    div()
        .id("floating-composer")
        .absolute()
        .left(0.)
        .top(0.)
        .w_full()
        .h_full()
        .bg(tinted(rgb(0x000000), 0.5))
        .items_start()
        .justify_center()
        .pt(64.)
        .child(card)
}

/// The Create button's click action: run the state's submit through the
/// signals the closure can own. Returns whether a submit was built.
fn floating_create_action(state: &FloatingComposerState) -> Action {
    let open = state.open.clone();
    let submitting = state.submitting.clone();
    let error = state.error.clone();
    let text = state.input.value();
    let project_id = state.selected_project_id.clone();
    let projects = state.projects.clone();
    let server_id = state.server_id.clone();
    let branch = state.branch.clone();
    let worktree_base = state.worktree_base.clone();
    let model = state.selected_model.clone();
    let thinking_level = state.thinking_level.clone();
    let approval_mode = state.approval_mode.clone();
    let attachments = state.attachments.clone();
    let pending_pastes = state.pending_pastes.clone();
    let on_submit = state.on_submit.clone();
    Rc::new(move || {
        if !open.get() || submitting.get() || text.get().trim().is_empty() {
            return;
        }
        let project_id = project_id.get();
        let cwd = project_id.as_ref().and_then(|id| {
            projects
                .get()
                .iter()
                .find(|p| &p.id == id)
                .map(|p| p.path.clone())
        });
        let submit = FloatingSubmit {
            server_id: server_id.get(),
            prompt: text.get(),
            mentions: Vec::new(),
            attachments: attachments.get(),
            pending_pastes: pending_pastes.get(),
            project_id,
            cwd,
            branch: branch.get(),
            worktree_base: worktree_base.get(),
            model: model.get(),
            thinking_level: thinking_level.get(),
            approval_mode: approval_mode.get(),
        };
        submitting.set(true);
        error.set(None);
        if let Some(on_submit) = on_submit.get() {
            on_submit(submit);
        }
    })
}

fn state_mic_toggle(state: &FloatingComposerState) -> Action {
    let recording = state.mic_recording.clone();
    Rc::new(move || {
        recording.set(!recording.get());
    })
}

/// The plain pill trigger shared by the card's header chips.
fn pill_trigger(icon: IconName, label: String, open: Signal<bool>) -> View {
    row()
        .id(format!("pill-trigger-{label}"))
        .h(28.)
        .px(8.)
        .rounded(7.)
        .gap(6.)
        .items_center()
        .when(open.get(), |v| v.bg(token("console.overlay_strong")))
        .hover(|v| v.bg(token("console.overlay")))
        .text_size(11.5)
        .text_color(token("console.text_secondary"))
        .child(app_icon(icon, 12.))
        .child(text(label).truncate().max_w(190.))
}

/// Branch rows for the floating card's menu, honoring the current choice.
fn branch_menu_rows(
    branches: &[console_core::GitBranchInfo],
    state: &FloatingComposerState,
) -> Vec<MenuRow> {
    let mut rows: Vec<MenuRow> = branches
        .iter()
        .map(|branch| {
            let name = branch.name.clone();
            let branch_signal = state.branch.clone();
            let open = state.branch_menu_open.clone();
            MenuRow {
                label: name.clone(),
                icon: None,
                selected: matches!(&state.branch.get(), BranchChoice::FromBranch(n) if *n == name),
                disabled: false,
                on_click: Some(Rc::new(move || {
                    branch_signal.set(BranchChoice::FromBranch(name.clone()));
                    open.set(false);
                })),
            }
        })
        .collect();
    rows.push(MenuRow {
        label: "New worktree".to_owned(),
        icon: Some(IconName::GitBranch),
        selected: state.branch.get() == BranchChoice::NewWorktree,
        disabled: false,
        on_click: Some({
            let branch_signal = state.branch.clone();
            let open = state.branch_menu_open.clone();
            Rc::new(move || {
                branch_signal.set(BranchChoice::NewWorktree);
                open.set(false);
            })
        }),
    });
    rows.push(MenuRow {
        label: "Project branch".to_owned(),
        icon: None,
        selected: state.branch.get() == BranchChoice::Project,
        disabled: false,
        on_click: Some({
            let branch_signal = state.branch.clone();
            let open = state.branch_menu_open.clone();
            Rc::new(move || {
                branch_signal.set(BranchChoice::Project);
                open.set(false);
            })
        }),
    });
    rows
}
