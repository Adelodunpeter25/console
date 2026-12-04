use console_core::{TerminalStatus, WorkspaceTabConfig};
use console_ui::terminal::TerminalView;
use console_ui::workspace::ops as workspace_ops;
use gpui::{App, AppContext, Context, Entity, Focusable as _, PromptLevel, Window};

use crate::state::app::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// Open a new Terminal tab in the active pane. The PTY cwd is the pane's
    /// selected project path. No fallback: without an explicit project
    /// selection there is no safe cwd to send to the server (process cwd or
    /// "." may not exist there, especially after switching servers).
    pub fn open_terminal_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane_id = self.target_subtab_pane_id();
        self.open_terminal_tab_for_pane_project(&pane_id, window, cx);
    }

    /// Open a Terminal tab in `pane_id`, at that pane's selected project.
    pub fn open_terminal_tab_for_pane_project(
        &mut self,
        pane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane_id = pane_id.to_string();
        let Some(cwd) = self
            .selected_project_for_pane(&pane_id)
            .map(|project| project.path)
        else {
            self.set_project_required_error("Select a project before opening a terminal.", cx);
            return;
        };
        self.open_terminal_tab_in_pane(&pane_id, cwd, window, cx);
    }

    /// Open a Terminal tab running at `cwd` in a specific pane.
    pub fn open_terminal_tab_in_pane(
        &mut self,
        pane_id: &str,
        cwd: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let terminal_id = format!(
            "term-{}-{}",
            chrono::Utc::now().timestamp_millis(),
            self.terminals.len(),
        );
        let view = self.get_or_create_terminal_view(&terminal_id, cwd, window, cx);
        let tab = WorkspaceTabConfig::Terminal {
            terminal_id: terminal_id.clone(),
            title: "Terminal".into(),
            project_id: self.pane_workspace_key(pane_id),
            last_active_at_ms: Some(chrono::Utc::now().timestamp_millis()),
        };
        workspace_ops::open_tab(&mut self.workspace_root, pane_id, tab);
        self.active_pane_id = Some(pane_id.to_string());
        self.sync_workspace_webviews(cx);
        self.persist_workspaces();
        // Focus the terminal so keyboard input works immediately
        window.focus(&view.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    /// Retrieve an existing `TerminalView` entity for `terminal_id` or instantiate a
    /// new one, observing its dynamic title updates to synchronize back to the
    /// workspace tab strip.
    pub fn get_or_create_terminal_view(
        &mut self,
        terminal_id: &str,
        cwd: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TerminalView> {
        if let Some(view) = self.terminals.get(terminal_id) {
            return view.clone();
        }

        let view = cx.new(|cx| {
            TerminalView::with_cwd(cwd, self.client_for_desk(), self.transport, window, cx)
        });

        let tid = terminal_id.to_string();
        let sub = cx.observe(&view, move |this, view, cx| {
            let tv = view.read(cx);
            let new_title = if tv.status() == console_core::types::terminal::TerminalStatus::Exited
            {
                "Terminal".to_string()
            } else {
                tv.title()
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or("Terminal")
                    .to_string()
            };
            let mut changed = false;
            for leaf in this.workspace_root.leaves_mut() {
                for tab in &mut leaf.tabs {
                    if let WorkspaceTabConfig::Terminal {
                        terminal_id: id,
                        title,
                        ..
                    } = tab
                        && id == &tid
                        && *title != new_title
                    {
                        *title = new_title.clone();
                        changed = true;
                    }
                }
            }
            for root in this.project_workspace_roots.values_mut() {
                for leaf in root.leaves_mut() {
                    for tab in &mut leaf.tabs {
                        if let WorkspaceTabConfig::Terminal {
                            terminal_id: id,
                            title,
                            ..
                        } = tab
                            && id == &tid
                            && *title != new_title
                        {
                            *title = new_title.clone();
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                this.persist_workspaces();
                cx.notify();
            }
        });
        self._subscriptions.push(sub);

        self.terminals.insert(terminal_id.to_string(), view.clone());
        view
    }

    /// True when this tab owns a terminal whose shell has not exited.
    pub(crate) fn is_terminal_running(&self, tab_id: &str, cx: &App) -> bool {
        let terminal_id = console_ui::workspace::ops::find_tab(&self.workspace_root, tab_id)
            .and_then(|tab| match tab {
                WorkspaceTabConfig::Terminal { terminal_id, .. } => Some(terminal_id),
                _ => None,
            });
        let Some(terminal_id) = terminal_id else {
            return false;
        };
        self.terminals
            .get(&terminal_id)
            .is_some_and(|view| view.read(cx).status() != TerminalStatus::Exited)
    }

    /// Number of live shells in a pane, for the warning before a pane close.
    pub(crate) fn running_terminal_count(&self, pane_id: &str, cx: &App) -> usize {
        self.workspace_root
            .leaves()
            .iter()
            .find(|leaf| leaf.id == pane_id)
            .map(|leaf| {
                leaf.tabs
                    .iter()
                    .filter(|tab| match tab {
                        WorkspaceTabConfig::Terminal { terminal_id, .. } => self
                            .terminals
                            .get(terminal_id)
                            .is_some_and(|view| view.read(cx).status() != TerminalStatus::Exited),
                        _ => false,
                    })
                    .count()
            })
            .unwrap_or(0)
    }

    /// Ask before discarding a live shell. The prompt runs a modal loop, so it
    /// is presented off the click stack; on confirm we replay the close.
    pub(crate) fn confirm_close_running_terminals(
        &mut self,
        pane_id: &str,
        tab_id: &str,
        detail: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(handle) = cx.active_window() else {
            log::warn!("No active window to confirm killing a running terminal; leaving it open.");
            return;
        };
        let entity = cx.entity().downgrade();
        let detail = detail.to_string();
        let (pane, tab) = (pane_id.to_string(), tab_id.to_string());
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let reply = window.prompt(
                    PromptLevel::Warning,
                    "A running terminal will be stopped. Close it anyway?",
                    Some(&detail),
                    &["Close", "Cancel"],
                    cx,
                );
                cx.spawn(async move |cx| {
                    let Ok(answer) = reply.await else {
                        return;
                    };
                    if answer != 0 {
                        return;
                    }
                    let Some(app) = entity.upgrade() else {
                        return;
                    };
                    app.update(cx, |this, cx| {
                        if tab.is_empty() {
                            this.close_workspace_pane_confirmed(&pane, cx);
                        } else {
                            this.close_tab_and_sync_pane(&pane, &tab, cx);
                        }
                    });
                })
                .detach();
            });
        });
    }
}
