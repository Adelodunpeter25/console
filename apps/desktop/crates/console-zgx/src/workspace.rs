use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use console_core::{SplitDirection, WorkspaceTabConfig};
use zgx::{compose::prelude::*, platform::PlatformService, theme::token};

use crate::{
    components::{
        chat::{
            CopyHandler, ForkHandler, OpenChangeHandler, ToolCallsAction, TranscriptRowState,
            cite_popup, group_turn_changes, transcript_row,
        },
        common::{self, Action, ComposerInput, ComposerView},
        editor,
        inspector::{GitBadge, render_file_tree},
        markdown,
        terminal::TerminalPane,
        workspace::{
            ContentRenderer, MenuAction, NewTabMenuProvider, WorkspaceDrag, WorkspaceDropAction,
            WorkspacePane, WorkspaceTabMenuAction,
        },
    },
    icons::IconName,
    state::{AppState, panes::now_ms},
};
use zgx::terminal::TerminalOptions;

fn chat_content(state: &AppState, session_id: Option<&str>) -> View {
    let sessions = state.sessions.get();
    let selected = state.selected_session.get();
    let active_session = session_id.map(str::to_owned).or_else(|| selected.clone());
    let session = active_session
        .as_deref()
        .and_then(|id| sessions.iter().find(|session| session.id == id));
    let chat = state.chat.get();
    let showing_loaded_chat = chat
        .session_id
        .as_deref()
        .is_some_and(|id| Some(id) == active_session.as_deref());

    let transcript = if showing_loaded_chat && !chat.turns.is_empty() {
        let turns = chat.turns.clone();
        let changes = chat.changes.clone();
        let scroll_to = state.chat_scroll.clone();
        let app = state.clone();
        let fork_from = active_session.clone().unwrap_or_default();
        component(move |cx| {
            let platform = cx.try_service::<PlatformService>();
            let on_copy: CopyHandler = Rc::new(move |text| {
                if let Some(platform) = &platform {
                    platform.0.set_clipboard_text(text);
                }
            });
            let tasks = cx.tasks();
            let fork_app = app.clone();
            let fork_session = fork_from.clone();
            let on_fork: ForkHandler = Rc::new(move |message_id| {
                let app = fork_app.clone();
                let session_id = fork_session.clone();
                let tasks = tasks.clone();
                tasks.spawn(async move {
                    app.fork_session(&session_id, &message_id).await;
                });
            });
            let turn_changes = group_turn_changes(&changes);
            let expanded_user_messages = app.expanded_user_messages.borrow().clone();
            let changes_expanded = app.changes_expanded.borrow().clone();

            let tc_state = app.tool_calls_state.clone();
            let tc_rev = app.transcript_ui_rev.clone();
            let on_tool_calls_action = Rc::new(move |action: ToolCallsAction| {
                let mut state = tc_state.borrow_mut();
                match action {
                    ToolCallsAction::ToggleRun { run_id, expanded } => {
                        if expanded {
                            state.expanded_runs.insert(run_id.clone());
                            state.collapsed_runs.remove(&run_id);
                        } else {
                            state.expanded_runs.remove(&run_id);
                            state.collapsed_runs.insert(run_id);
                        }
                    }
                    ToolCallsAction::ShowAllRun { run_id } => {
                        state.show_all_runs.insert(run_id);
                    }
                    ToolCallsAction::ToggleCall { call_id, expanded } => {
                        if expanded {
                            state.expanded_calls.insert(call_id);
                        } else {
                            state.expanded_calls.remove(&call_id);
                        }
                    }
                    ToolCallsAction::ToggleThinking { id, expanded } => {
                        if expanded {
                            state.thinking_expanded.insert(id);
                        } else {
                            state.thinking_expanded.remove(&id);
                        }
                    }
                    ToolCallsAction::ViewSubagentInPanel { .. } => {}
                }
                drop(state);
                tc_rev.update(|r| *r += 1);
            });

            let th_state = app.thinking_expanded.clone();
            let th_rev = app.transcript_ui_rev.clone();
            let on_thinking_toggle = Rc::new(move |id: String, expanded: bool| {
                let mut set = th_state.borrow_mut();
                if expanded {
                    set.insert(id);
                } else {
                    set.remove(&id);
                }
                drop(set);
                th_rev.update(|r| *r += 1);
            });

            let um_state = app.expanded_user_messages.clone();
            let um_rev = app.transcript_ui_rev.clone();
            let on_toggle_user_expand = Rc::new(move |key: String| {
                let mut set = um_state.borrow_mut();
                if !set.remove(&key) {
                    set.insert(key);
                }
                drop(set);
                um_rev.update(|r| *r += 1);
            });

            let ch_state = app.changes_expanded.clone();
            let ch_rev = app.transcript_ui_rev.clone();
            let on_toggle_turn_changes = Rc::new(move |key: String| {
                let mut set = ch_state.borrow_mut();
                if !set.remove(&key) {
                    set.insert(key);
                }
                drop(set);
                ch_rev.update(|r| *r += 1);
            });

            let open_change_app = app.clone();
            let open_change_tasks = cx.tasks();
            let on_open_change: OpenChangeHandler = Rc::new(move |path, turn_index, _diff| {
                let title = std::path::Path::new(&path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&path)
                    .to_owned();
                open_change_app.open_secondary_tab(WorkspaceTabConfig::Diff {
                    path: path.clone(),
                    title,
                    project_id: None,
                    last_active_at_ms: Some(now_ms()),
                });
                let load_app = open_change_app.clone();
                open_change_tasks.spawn(async move {
                    load_app.load_diff(&path, Some(turn_index)).await;
                });
            });

            let rows_state = TranscriptRowState {
                turn_changes: &turn_changes,
                expanded_user_messages: &expanded_user_messages,
                thinking_expanded: app.thinking_expanded.clone(),
                tool_calls_state: app.tool_calls_state.clone(),
                changes_expanded,
                on_toggle_user_expand: Some(on_toggle_user_expand),
                on_toggle_turn_changes: Some(on_toggle_turn_changes),
                on_open_change: Some(on_open_change),
                on_thinking_toggle: Some(on_thinking_toggle),
                on_tool_calls_action: Some(on_tool_calls_action),
                on_fork: Some(on_fork),
                on_copy: Some(on_copy),
            };
            let rows: Vec<View> = (0..turns.len())
                .map(|index| transcript_row(&turns, index, &rows_state))
                .collect();

            let selection_popup = cx.state(None::<(f32, f32, String)>);
            let popup_for_event = selection_popup.clone();
            let ui_for_event = app.ui.clone();
            let transcript_scroll = scroll(scroll_to.clone())
                .grow()
                .min_h(0.)
                .scrollbar(true)
                .selectable(true)
                .on_event(move |cx| {
                    if cx.phase == zgx::input::EventPhase::Capture {
                        return;
                    }
                    if let zgx::input::InputEvent::PointerUp {
                        x,
                        y,
                        button: zgx::input::PointerButton::Primary,
                    } = cx.event
                    {
                        if let Some(ui) = ui_for_event.upgrade() {
                            if ui.has_text_selection() {
                                let selected = ui.selected_text();
                                if !selected.trim().is_empty() {
                                    let b = ui.scene.borrow().bounds(cx.current_target);
                                    let origin = (b.x, b.y);
                                    let rel_x = (x - origin.0 - 30.).max(8.);
                                    let rel_y = (y - origin.1 - 40.).max(8.);
                                    popup_for_event.set(Some((rel_x, rel_y, selected)));
                                    return;
                                }
                            }
                        }
                        popup_for_event.set(None);
                    }
                })
                .child(column().w_full().gap(10.).p(18.).children(rows));

            let popup_state = selection_popup.get();
            let mut container = div()
                .relative()
                .w_full()
                .grow()
                .min_h(0.)
                .flex()
                .flex_col()
                .child(transcript_scroll);

            if let Some((px, py, selected_text)) = popup_state {
                let cite_app = app.clone();
                let cite_popup_sig = selection_popup.clone();
                let cite_ui = app.ui.clone();
                let cite_text = selected_text.clone();
                let on_cite: Rc<dyn Fn()> = Rc::new(move || {
                    let quoted = cite_text
                        .lines()
                        .map(|line| format!("> {line}"))
                        .collect::<Vec<_>>()
                        .join("
");
                    cite_app.composer_text.update(|buf| {
                        if !buf.is_empty() && !buf.ends_with('\n') {
                            buf.push('\n');
                        }
                        buf.push_str(&quoted);
                        buf.push_str("\n\n");
                    });
                    if let Some(ui) = cite_ui.upgrade() {
                        ui.clear_text_selection();
                    }
                    cite_popup_sig.set(None);
                });

                let copy_platform = cx.try_service::<PlatformService>();
                let copy_popup_sig = selection_popup.clone();
                let copy_ui = app.ui.clone();
                let copy_text = selected_text;
                let on_copy_sel: Rc<dyn Fn()> = Rc::new(move || {
                    if let Some(platform) = &copy_platform {
                        platform.0.set_clipboard_text(copy_text.clone());
                    }
                    if let Some(ui) = copy_ui.upgrade() {
                        ui.clear_text_selection();
                    }
                    copy_popup_sig.set(None);
                });

                container = container.child(cite_popup(px, py, on_cite, on_copy_sel));
            }

            container
        })
    } else if chat.error.is_empty() && (chat.loading || (!showing_loaded_chat && active_session.is_some())) {
        common::chat_loading_skeleton()
    } else {
        let markdown_text = if !chat.error.is_empty() {
            format!("# Transcript failed to load\n\n{}", chat.error)
        } else if showing_loaded_chat && !chat.loading {
            session
                .map(|session| {
                    format!(
                        "# {}\n\n{} · {} · {}\n\nNo messages in this session yet.",
                        session.display_title(),
                        session.server,
                        session.project(),
                        session.status
                    )
                })
                .unwrap_or_else(|| "## No session selected\n\nSelect a chat in the sidebar.".into())
        } else {
            "## No session selected\n\nSelect a chat in the sidebar.".into()
        };
        column()
            .w_full()
            .grow()
            .p(18.)
            .child(markdown::render_blocks(markdown::parse_blocks(&markdown_text)).grow())
    };

    column()
        .w_full()
        .grow()
        .min_h(0.)
        .bg(token("console.chat"))
        .child(transcript)
        .child({
            let composer_state = state.clone();
            let composer_session = active_session.clone();
            let is_working = chat.is_working();
            let model_label = chat
                .header
                .as_ref()
                .map(|h| h.model_id.clone())
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| "Select Model".into());
            component(move |cx| {
                let input = Rc::new(ComposerInput::with_value(
                    cx,
                    composer_state.composer_text.clone(),
                ));
                let tasks = cx.tasks();
                let send_state = composer_state.clone();
                let send_session = composer_session.clone();
                let send_input = input.clone();
                let send_tasks = tasks.clone();
                let on_send: Action = Rc::new(move || {
                    let Some(session_id) = send_session.clone() else {
                        return;
                    };
                    let text = send_input.content();
                    if text.trim().is_empty() {
                        return;
                    }
                    let app = send_state.clone();
                    send_tasks.spawn(async move {
                        app.send_prompt(&session_id, text).await;
                    });
                });
                let abort_state = composer_state.clone();
                let abort_session = composer_session.clone();
                let abort_tasks = tasks.clone();
                let on_abort: Action = Rc::new(move || {
                    let Some(session_id) = abort_session.clone() else {
                        return;
                    };
                    let app = abort_state.clone();
                    abort_tasks.spawn(async move {
                        app.abort_run(&session_id).await;
                    });
                });
                let noop: Action = Rc::new(|| {});
                let open = cx.state(false);
                ComposerView::new(cx, input, on_send, on_abort, noop)
                    .running(is_working)
                    .model_menu(model_label.clone(), open, None)
                    .view()
            })
            .w_full()
            .h(112.)
            .shrink_0()
        })
}

fn changes_content() -> View {
    let path = "docs/plan/zgx-port.md";
    let text = include_str!("../../../../../docs/plan/zgx-port.md");
    editor::file_viewer(path, text.to_owned(), true)
}

fn terminal_content(state: &AppState) -> View {
    let selected = state.selected_session.get();
    let cwd = state.sessions.with_untracked(|sessions| {
        selected
            .as_deref()
            .and_then(|id| sessions.iter().find(|session| session.id == id))
            .map(|session| session.cwd.clone())
    });
    let server = selected
        .as_deref()
        .and_then(|id| state.server_for_session(id))
        .or_else(|| state.servers.first().cloned());
    let Some(server) = server else {
        return common::empty_state(
            IconName::Terminal,
            "No server selected",
            "Pair a Console server before opening a terminal.",
        );
    };
    let cwd = cwd
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok());
    let exe = std::env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| "console-zgx".into());
    let options = TerminalOptions {
        command: Some(format!("{exe} --terminal-bridge")),
        working_directory: cwd.clone(),
        env: vec![
            ("CONSOLE_ZGX_TERMINAL_URL".into(), server.url.clone()),
            ("CONSOLE_ZGX_TERMINAL_TOKEN".into(), server.token.clone()),
            (
                "CONSOLE_ZGX_TERMINAL_CWD".into(),
                cwd.map(|path| path.display().to_string())
                    .unwrap_or_else(|| "/".into()),
            ),
        ],
        font_size: Some(12.),
    };

    component(move |cx| {
        let pane = TerminalPane::new(cx, options.clone());
        pane.view()
    })
    .w_full()
    .h_full()
}

fn files_content(state: &AppState) -> View {
    let entries = state.file_tree.entries.get();
    let expanded = Rc::new(state.file_tree.expanded.get());
    let selected = state.file_tree.selected.get();
    let error = state.file_tree.error.get();
    if entries.is_empty() && !error.is_empty() {
        return common::empty_state(IconName::Folder, "Files", error);
    }

    let toggle_state = state.clone();
    let on_toggle: Rc<dyn Fn(String)> = Rc::new(move |path| {
        toggle_state.file_tree.expanded.update(|expanded| {
            if !expanded.remove(&path) {
                expanded.insert(path);
            }
        });
    });

    let open_state = state.clone();
    let on_open: Rc<dyn Fn(String)> = Rc::new(move |path| {
        open_state.file_tree.selected.set(Some(path.clone()));
        let title = std::path::Path::new(&path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&path)
            .to_owned();
        open_state.open_secondary_tab(WorkspaceTabConfig::File {
            path,
            title,
            project_id: None,
            last_active_at_ms: Some(now_ms()),
        });
    });

    render_file_tree(
        &entries,
        expanded,
        selected,
        String::new(),
        Rc::new(HashMap::<String, GitBadge>::new()),
        on_toggle,
        on_open,
        state.file_tree.offset.clone(),
    )
}

fn content_for(state: &AppState, tab: Option<&WorkspaceTabConfig>) -> View {
    match tab {
        Some(WorkspaceTabConfig::Chat { session_id, .. }) => {
            chat_content(state, Some(session_id.as_str()))
        }
        Some(WorkspaceTabConfig::Terminal { .. }) => terminal_content(state),
        Some(WorkspaceTabConfig::ChangesReview { .. }) => changes_content(),
        Some(WorkspaceTabConfig::FileTree { .. }) => files_content(state),
        Some(WorkspaceTabConfig::File { path, .. }) => {
            let cached = state.open_files.with_untracked(|map| map.get(path).cloned());
            match cached {
                Some(Ok(content)) => {
                    let is_md = path.ends_with(".md") || path.ends_with(".markdown");
                    if is_md {
                        let is_preview = !state
                            .markdown_source_paths
                            .with_untracked(|set| set.contains(path));
                        let preview_paths = state.markdown_source_paths.clone();
                        let preview_key = path.clone();
                        let source_paths = state.markdown_source_paths.clone();
                        let source_key = path.clone();
                        let header = row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .pr(12.)
                            .bg(zgx::scene::Color(0, 0, 0, 255))
                            .child(
                                div()
                                    .grow()
                                    .min_w(0.)
                                    .child(crate::components::viewer::file_path_header(path)),
                            )
                            .child(
                                row()
                                    .shrink_0()
                                    .gap(4.)
                                    .p(2.)
                                    .rounded(6.)
                                    .bg(token("console.surface"))
                                    .child(
                                        row()
                                            .id("md-toggle-preview")
                                            .px(8.)
                                            .py(3.)
                                            .rounded(4.)
                                            .cursor(zgx::cursor::Cursor::Pointer)
                                            .when(is_preview, |s| {
                                                s.bg(token("console.overlay_strong"))
                                                    .text_color(token("console.text"))
                                            })
                                            .when(!is_preview, |s| {
                                                s.text_color(token("console.text_tertiary"))
                                            })
                                            .child(text("Preview").text_size(11.5))
                                            .on_click(move || {
                                                preview_paths.update(|set| {
                                                    set.remove(&preview_key);
                                                });
                                            }),
                                    )
                                    .child(
                                        row()
                                            .id("md-toggle-source")
                                            .px(8.)
                                            .py(3.)
                                            .rounded(4.)
                                            .cursor(zgx::cursor::Cursor::Pointer)
                                            .when(!is_preview, |s| {
                                                s.bg(token("console.overlay_strong"))
                                                    .text_color(token("console.text"))
                                            })
                                            .when(is_preview, |s| {
                                                s.text_color(token("console.text_tertiary"))
                                            })
                                            .child(text("Source").text_size(11.5))
                                            .on_click(move || {
                                                source_paths.update(|set| {
                                                    set.insert(source_key.clone());
                                                });
                                            }),
                                    ),
                            );
                        let body = if is_preview {
                            crate::components::viewer::MarkdownViewer::new(path, content).view()
                        } else {
                            editor::file_viewer_body(path, content, false)
                        };
                        column()
                            .w_full()
                            .h_full()
                            .min_h(0.)
                            .child(header)
                            .child(div().w_full().grow().min_h(0.).child(body))
                    } else {
                        editor::file_viewer(path, content, false)
                    }
                }
                Some(Err(err)) => common::empty_state(IconName::File, path.clone(), err),
                None => {
                    let load_state = state.clone();
                    let load_path = path.clone();
                    component(move |cx| {
                        let app = load_state.clone();
                        let p = load_path.clone();
                        cx.tasks().spawn(async move {
                            app.load_file(&p).await;
                        });
                        column()
                            .w_full()
                            .h_full()
                            .min_h(0.)
                            .child(crate::components::viewer::file_path_header(&load_path))
                            .child(
                                column()
                                    .w_full()
                                    .grow()
                                    .p(18.)
                                    .gap(10.)
                                    .children([0.45_f32, 0.72, 0.60, 0.85, 0.38, 0.66].into_iter().map(|w| {
                                        div()
                                            .w_percent(w * 100.)
                                            .h(12.)
                                            .rounded(4.)
                                            .bg(zgx::scene::Color(0x20, 0x20, 0x24, 0x99))
                                    })),
                            )
                    })
                }
            }
        }
        Some(WorkspaceTabConfig::Diff { path, .. }) => {
            let cached = state.open_diffs.with_untracked(|map| map.get(path).cloned());
            match cached {
                Some(Ok(diff_text)) => {
                    let parsed = console_core::parse_unified_diff(&diff_text);
                    let lines: Rc<[crate::components::viewer::CodeViewerLine]> =
                        crate::components::viewer::build_diff_lines(path, &parsed).into();
                    crate::components::viewer::DiffViewer::new(lines)
                        .path(path.clone())
                        .view()
                }
                Some(Err(err)) => common::empty_state(IconName::FileDiff, path.clone(), err),
                None => {
                    let load_state = state.clone();
                    let load_path = path.clone();
                    component(move |cx| {
                        let app = load_state.clone();
                        let p = load_path.clone();
                        cx.tasks().spawn(async move {
                            app.load_diff(&p, None).await;
                        });
                        column()
                            .w_full()
                            .h_full()
                            .min_h(0.)
                            .child(crate::components::viewer::file_path_header(&load_path))
                            .child(
                                column()
                                    .w_full()
                                    .grow()
                                    .p(18.)
                                    .gap(10.)
                                    .children([0.55_f32, 0.80, 0.42, 0.70].into_iter().map(|w| {
                                        div()
                                            .w_percent(w * 100.)
                                            .h(12.)
                                            .rounded(4.)
                                            .bg(zgx::scene::Color(0x20, 0x20, 0x24, 0x99))
                                    })),
                            )
                    })
                }
            }
        }
        Some(WorkspaceTabConfig::Browser { url, .. }) => {
            let initial_url = url.clone();
            component(move |cx| {
                let browser = crate::components::browser::BrowserView::new(cx);
                browser.sync_native_state(true);
                if !initial_url.trim().is_empty() {
                    browser.navigate_to_url(initial_url.clone());
                }
                browser.view()
            })
            .w_full()
            .h_full()
            .min_h(0.)
        }
        Some(WorkspaceTabConfig::Device { .. }) => common::empty_state(
            IconName::Smartphone,
            "Devices",
            "The device tab is available through the workspace model.",
        ),
        Some(WorkspaceTabConfig::Computer { .. }) => common::empty_state(
            IconName::Computer,
            "Computer",
            "The computer tab is available through the workspace model.",
        ),
        Some(WorkspaceTabConfig::Settings { .. }) => {
            let settings_state = state.clone();
            component(move |cx| {
                use crate::components::settings::{
                    EnvironmentRow, ProbeState, ServersPage, SettingsShell, SettingsTab,
                };
                let active_tab = cx.state(SettingsTab::Servers);
                let scroll_offset = cx.state(0.0_f32);
                let tab = active_tab.get();
                let envs: Vec<EnvironmentRow> = settings_state
                    .servers
                    .iter()
                    .map(|s| EnvironmentRow {
                        id: s.name.clone(),
                        name: s.name.clone(),
                        url: s.url.clone(),
                        probe_state: ProbeState::Ok,
                    })
                    .collect();
                let noop1: Rc<dyn Fn(String)> = Rc::new(|_| {});
                let noop_bool: Rc<dyn Fn(bool)> = Rc::new(|_| {});
                let noop: Rc<dyn Fn()> = Rc::new(|| {});
                let content = match tab {
                    SettingsTab::Servers => ServersPage {
                        environments: envs,
                        on_toggle_add: noop_bool,
                        on_pair_device: noop,
                        on_probe: noop1.clone(),
                        on_edit: noop1.clone(),
                        on_remove: noop1,
                    }
                    .view(),
                    other => common::empty_state(
                        IconName::Settings,
                        other.title(),
                        "Settings section ready.",
                    ),
                };
                let set_tab = active_tab.clone();
                SettingsShell {
                    active_tab: tab,
                    on_select_tab: Rc::new(move |next| {
                        set_tab.set(next);
                    }),
                    content,
                    server_selector: None,
                    scroll_offset,
                }
                .view()
            })
        }
        None => common::empty_state(
            IconName::ChatRoundLine,
            "No tab open",
            "Open a chat from the sidebar or add a tab with +.",
        ),
    }
}

fn new_tab_menu(state: &AppState) -> NewTabMenuProvider {
    let state = state.clone();
    Rc::new(move |_pane_id| {
        let chat = state.clone();
        let files = state.clone();
        let changes = state.clone();
        let terminal = state.clone();
        let browser = state.clone();
        let items: Vec<(String, MenuAction)> = vec![
            ("Chat".into(), Rc::new(move || add_chat_tab(&chat))),
            (
                "Files".into(),
                Rc::new(move || {
                    let project = files
                        .selected_session
                        .get()
                        .and_then(|id| {
                            files
                                .sessions
                                .get()
                                .into_iter()
                                .find(|session| session.id == id)
                        })
                        .and_then(|session| session.row.project_id);
                    files.open_secondary_tab(WorkspaceTabConfig::FileTree {
                        title: "Files".into(),
                        project_id: project,
                        last_active_at_ms: Some(now_ms()),
                    });
                }),
            ),
            ("Changes".into(), Rc::new(move || open_changes(&changes))),
            (
                "Terminal".into(),
                Rc::new(move || {
                    terminal.open_secondary_tab(WorkspaceTabConfig::Terminal {
                        terminal_id: format!("terminal-{}", now_ms()),
                        title: "Terminal".into(),
                        project_id: None,
                        last_active_at_ms: Some(now_ms()),
                    });
                }),
            ),
            (
                "Browser".into(),
                Rc::new(move || {
                    browser.open_secondary_tab(WorkspaceTabConfig::Browser {
                        browser_id: format!("browser-{}", now_ms()),
                        url: "https://example.com".into(),
                        title: "Browser".into(),
                        session_id: None,
                        project_id: None,
                        last_active_at_ms: Some(now_ms()),
                    });
                }),
            ),
        ];
        Some(items)
    })
}

fn add_chat_tab(state: &AppState) {
    let selected = state.selected_session.get();
    let session = selected.as_deref().and_then(|id| {
        state
            .sessions
            .get()
            .into_iter()
            .find(|session| session.id == id)
    });
    let Some(session) = session else {
        return;
    };
    let pane_id = state
        .panes
        .with_untracked(|panes| panes.active_pane_id.clone())
        .unwrap_or_else(|| "pane-main".into());
    let config = WorkspaceTabConfig::Chat {
        session_id: session.id.clone(),
        title: session.display_title(),
        provider: (!session.provider.is_empty()).then(|| session.provider.clone()),
        project_id: session.row.project_id.clone(),
        last_active_at_ms: Some(now_ms()),
    };
    state.panes.update(|panes| {
        panes.open_tab(&pane_id, config, now_ms());
    });
    state.save_workspace_layout();
}

fn open_changes(state: &AppState) {
    let selected = state.selected_session.get();
    let (session_id, server_id, project_id) = selected
        .as_deref()
        .and_then(|id| {
            state
                .sessions
                .get()
                .into_iter()
                .find(|session| session.id == id)
                .map(|session| {
                    (
                        session.id.clone(),
                        Some(session.server.clone()),
                        session.row.project_id.clone(),
                    )
                })
        })
        .unwrap_or_else(|| ("".into(), None, None));
    state.open_secondary_tab(WorkspaceTabConfig::ChangesReview {
        session_id,
        commit: None,
        server_id,
        title: "Changes".into(),
        project_id,
        last_active_at_ms: Some(now_ms()),
    });
}

fn tab_menu(state: &AppState) -> impl Fn(&str, &str, WorkspaceTabMenuAction) + 'static {
    let state = state.clone();
    move |pane_id, tab_id, action| {
        let tab = state.panes.with_untracked(|panes| {
            panes
                .leaf(pane_id)
                .and_then(|leaf| leaf.tabs.iter().find(|tab| tab.id() == tab_id).cloned())
        });
        let Some(tab) = tab else {
            return;
        };
        state.panes.update(|panes| match action {
            WorkspaceTabMenuAction::ToggleZoom => {
                panes.toggle_zoom(pane_id);
            }
            WorkspaceTabMenuAction::MoveToCenter => {
                if let Some((chat_pane, _)) = panes.workspace_chat() {
                    panes.move_tab_to_pane(&chat_pane, Some(pane_id), tab);
                }
            }
            WorkspaceTabMenuAction::SplitRight => {
                panes.move_tab_to_split(
                    pane_id,
                    Some(pane_id),
                    tab,
                    SplitDirection::Horizontal,
                    false,
                );
            }
            WorkspaceTabMenuAction::SplitLeft => {
                panes.move_tab_to_split(
                    pane_id,
                    Some(pane_id),
                    tab,
                    SplitDirection::Horizontal,
                    true,
                );
            }
            WorkspaceTabMenuAction::SplitUp => {
                panes.move_tab_to_split(
                    pane_id,
                    Some(pane_id),
                    tab,
                    SplitDirection::Vertical,
                    true,
                );
            }
            WorkspaceTabMenuAction::SplitDown => {
                panes.move_tab_to_split(
                    pane_id,
                    Some(pane_id),
                    tab,
                    SplitDirection::Vertical,
                    false,
                );
            }
        });
        state.save_workspace_layout();
    }
}

fn build_workspace(build: &AppState) -> View {
    let state = build.clone();
    let panes = state.panes.get();
    let content_state = state.clone();
    let render_content: ContentRenderer =
        Rc::new(move |_pane_id, tab| content_for(&content_state, tab));

    let select_state = state.clone();
    let on_select = move |pane_id: &str, tab_id: &str| {
        let chat = select_state.panes.with_untracked(|panes| {
            panes
                .leaf(pane_id)
                .and_then(|leaf| leaf.tabs.iter().find(|tab| tab.id() == tab_id))
                .and_then(|tab| match tab {
                    WorkspaceTabConfig::Chat { session_id, .. } => Some(session_id.clone()),
                    _ => None,
                })
        });
        select_state.panes.update(|panes| {
            panes.select_tab(pane_id, tab_id, now_ms());
        });
        if let Some(session_id) = chat {
            select_state.selected_session.set(Some(session_id));
        }
        select_state.save_workspace_layout();
    };

    let close_state = state.clone();
    let on_close = move |pane_id: &str, tab_id: &str| {
        close_state.panes.update(|panes| {
            panes.close_tab(pane_id, tab_id);
        });
        close_state.save_workspace_layout();
    };

    let drop_state = state.clone();
    let on_drop = move |target_pane_id: &str, drag: WorkspaceDrag, action: WorkspaceDropAction| {
        let source = drag.source_pane_id.clone();
        let tab = drag.tab.clone();
        drop_state.panes.update(|panes| match action {
            WorkspaceDropAction::AddTab => {
                panes.move_tab_to_pane(target_pane_id, source.as_deref(), tab);
            }
            WorkspaceDropAction::SplitLeft => {
                panes.move_tab_to_split(
                    target_pane_id,
                    source.as_deref(),
                    tab,
                    SplitDirection::Horizontal,
                    true,
                );
            }
            WorkspaceDropAction::SplitRight => {
                panes.move_tab_to_split(
                    target_pane_id,
                    source.as_deref(),
                    tab,
                    SplitDirection::Horizontal,
                    false,
                );
            }
            WorkspaceDropAction::SplitTop => {
                panes.move_tab_to_split(
                    target_pane_id,
                    source.as_deref(),
                    tab,
                    SplitDirection::Vertical,
                    true,
                );
            }
            WorkspaceDropAction::SplitBottom => {
                panes.move_tab_to_split(
                    target_pane_id,
                    source.as_deref(),
                    tab,
                    SplitDirection::Vertical,
                    false,
                );
            }
        });
        drop_state.save_workspace_layout();
    };

    let close_pane_state = state.clone();
    let on_close_pane = move |pane_id: &str| {
        close_pane_state.panes.update(|panes| {
            panes.close_pane(pane_id);
        });
        close_pane_state.save_workspace_layout();
    };

    let focus_state = state.clone();
    let on_focus = move |pane_id: &str| {
        focus_state.panes.update(|panes| {
            panes.focus_pane(pane_id);
        });
    };

    let menu = tab_menu(&state);
    let provider = new_tab_menu(&state);
    let new_tab = move |pane_id: &str| provider(pane_id);
    let zoomed = panes.zoomed_pane_id();
    WorkspacePane::new(
        panes.root.clone(),
        panes.active_pane_id.clone(),
        render_content,
        on_select,
        on_close,
        on_drop,
        on_close_pane,
        on_focus,
    )
    .with_new_tab_menu(new_tab)
    .with_tab_menu(menu)
    .with_zoomed_pane(zoomed)
    .with_dirty_paths(HashSet::new())
    .render()
    .w_full()
    .h_full()
}

pub fn workspace(state: &AppState) -> View {
    let keys = state.clone();
    let build = state.clone();
    keyed(
        move || {
            let panes = keys.panes.get();
            let sessions = keys.sessions.get();
            let selected = keys.selected_session.get();
            let files = keys.file_tree.entries.get();
            let expanded = keys.file_tree.expanded.get();
            let file_selected = keys.file_tree.selected.get();
            let file_error = keys.file_tree.error.get();
            let chat = keys.chat.get();
            let ui_rev = keys.transcript_ui_rev.get();
            let open_files_len = keys.open_files.get().len();
            let open_diffs_len = keys.open_diffs.get().len();
            let md_sources = keys.markdown_source_paths.get().len();
            vec![format!(
                "{:?}:{}:{:?}:{}:{}:{:?}:{file_error}:{}:{:?}:{}:{}:{}:{}:{}:{}",
                panes.root,
                sessions.len(),
                selected,
                files.len(),
                expanded.len(),
                file_selected,
                chat.turns.len(),
                chat.session_id,
                chat.error,
                chat.loading,
                ui_rev,
                open_files_len,
                open_diffs_len,
                md_sources
            )]
        },
        move |_key: String, _| build_workspace(&build),
    )
    .w_full()
    .h_full()
}
