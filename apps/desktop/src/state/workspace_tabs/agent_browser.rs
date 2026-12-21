//! Agent browser tab: the live, read-only stream of a chat's server-side
//! agent tab, shown in its own workspace tab.

use console_core::WorkspaceTabConfig;
use console_ui::workspace::ops as workspace_ops;
use gpui::{AppContext, Context, Focusable as _, Window};

use crate::state::app::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// Open (or focus) the Watch-live tab for a chat. One tab per chat:
    /// the tab id is the session's, so reopening focuses the existing one.
    pub fn open_agent_browser_tab(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let server_id = self.env_id_for_session(session_id);
        let active_tab_id = self
            .agent_browser_tabs
            .get(session_id)
            .and_then(|tabs| tabs.iter().find(|t| t.active).or_else(|| tabs.first()))
            .map(|t| t.id.clone());
        let pane_id = self.target_subtab_pane_id();
        let tab = WorkspaceTabConfig::AgentBrowser {
            session_id: session_id.to_string(),
            server_id: server_id.clone(),
            tab_id: active_tab_id,
            title: "Agent browser".to_string(),
            project_id: self.pane_workspace_key(&pane_id),
            last_active_at_ms: Some(chrono::Utc::now().timestamp_millis()),
        };
        workspace_ops::open_tab(&mut self.workspace_root, &pane_id, tab);
        self.active_pane_id = Some(pane_id);
        self.persist_workspaces();
        self.save_current_session_layout(cx);
        self.sync_workspace_webviews(cx);
        cx.notify();
    }

    pub fn agent_browser_view(
        &mut self,
        session_id: &str,
        server_id: Option<&str>,
        tab_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Entity<console_ui::AgentBrowserViewer> {
        let server = server_id
            .map(str::to_owned)
            .filter(|s| !s.is_empty())
            .or_else(|| self.env_id_for_session(session_id))
            .unwrap_or_default();
        let key = format!("agentBrowser:{server}:{session_id}");
        if let Some(view) = self.agent_browser_views.get(&key) {
            view.update(cx, |view, cx| {
                view.set_client(self.client_for_server(&server));
                view.set_tab(tab_id.map(str::to_owned));
                let _ = cx;
            });
            return view.clone();
        }
        let client = self.client_for_server(&server);
        let view = cx.new(|cx| {
            console_ui::AgentBrowserViewer::new(
                client,
                session_id.to_string(),
                tab_id.map(str::to_owned),
                window,
                cx,
            )
        });
        self.agent_browser_views.insert(key.clone(), view.clone());
        view
    }

    /// Show each agent-browser surface only while its tab is the active tab
    /// of a visible pane and settings are closed.
    pub(crate) fn sync_agent_browser_webview(&self, cx: &mut Context<Self>) {
        let visible_ids: std::collections::HashSet<String> = if self.settings_open || self.pull_requests_open {
            std::collections::HashSet::new()
        } else {
            self.visible_leaves()
                .iter()
                .filter_map(|leaf| {
                    let active_id = leaf.active_tab_id.as_deref()?;
                    leaf.tabs.iter().find(|t| t.id() == active_id)
                })
                .map(|tab| tab.id())
                .collect()
        };
        for (key, view) in &self.agent_browser_views {
            let on_screen = visible_ids.contains(key);
            view.update(cx, |view, cx| view.sync_native_state(on_screen, cx));
        }
    }

    /// Close the surface behind a closed Watch-live tab and refocus the
    /// composer if the dropped view held it.
    pub(crate) fn close_agent_browser_view(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(view) = self.agent_browser_views.remove(key) {
            view.update(cx, |view, cx| view.close(cx));
            let entity = cx.entity().downgrade();
            cx.defer(move |cx| {
                if let Some(window) = cx.active_window() {
                    let _ = window.update(cx, |_, window, cx| {
                        if view.focus_handle(cx).is_focused(window)
                            && let Some(app) = entity.upgrade()
                        {
                            app.update(cx, |this, cx| this.focus_composer(window, cx));
                        }
                    });
                }
            });
        }
    }

    /// Drop surfaces whose tab is gone from every workspace.
    pub(crate) fn close_unused_agent_browser_views(&mut self, cx: &mut Context<Self>) {
        let mut open: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut roots: Vec<&console_core::WorkspaceNode> = vec![&self.workspace_root];
        roots.extend(self.project_workspace_roots.values());
        for root in roots {
            for leaf in root.leaves() {
                for tab in &leaf.tabs {
                    if matches!(tab, WorkspaceTabConfig::AgentBrowser { .. }) {
                        open.insert(tab.id());
                    }
                }
            }
        }
        let stale: Vec<String> = self
            .agent_browser_views
            .keys()
            .filter(|key| !open.contains(*key))
            .cloned()
            .collect();
        for key in stale {
            self.close_agent_browser_view(&key, cx);
        }
    }

    /// Start polling the server for a chat's open agent tabs, if not already
    /// running. The poll only feeds the Watch-live pill: while a run is
    /// working it keeps asking; once nothing has changed it backs off to a
    /// slower cadence. It stops when the chat is no longer open anywhere.
    pub(crate) fn ensure_agent_browser_poll(&mut self, session_id: &str, cx: &mut Context<Self>) {
        if self.agent_browser_polling.contains(session_id) {
            return;
        }
        self.agent_browser_polling.insert(session_id.to_string());
        let session_id = session_id.to_string();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            let mut failures = 0u32;
            loop {
                let (client, still_open) = match {
                    let session_id = session_id.clone();
                    cx.update(|cx| {
                        entity.upgrade().map(|app| {
                            let app = app.read(cx);
                            (
                                app.client_for_server(
                                    &app.env_id_for_session(&session_id).unwrap_or_default(),
                                ),
                                app.session_is_open(&session_id),
                            )
                        })
                    })
                } {
                    Some(pair) => pair,
                    None => return,
                };
                if !still_open {
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.agent_browser_polling.remove(&session_id);
                                this.agent_browser_tabs.remove(&session_id);
                            });
                        }
                    });
                    return;
                }
                let tabs = client.sessions.browser_tabs(&session_id).await.ok();
                let work: bool = {
                    let session_id = session_id.clone();
                    cx.update(|cx| {
                        entity.upgrade().map(|app| app.read(cx).pane_of_session(&session_id).map(|pane| app.read(cx).is_active_session_running_for_pane(&pane)).unwrap_or(false))
                    })
                    .unwrap_or(false)
                };
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            let changed = match (&tabs, this.agent_browser_tabs.get(&session_id)) {
                                (Some(new), Some(old)) => new != old,
                                (Some(_), None) => true,
                                (None, Some(_)) => false,
                                (None, None) => false,
                            };
                            if let Some(tabs) = &tabs {
                                this.agent_browser_tabs.insert(session_id.clone(), tabs.clone());
                            }
                            if changed {
                                cx.notify();
                            }
                        });
                    }
                });
                let delay_ms = match (&tabs, work) {
                    (None, _) => std::cmp::min(1000 * (1 << failures.min(5)), 30_000),
                    (Some(list), true) => if list.is_empty() { 2_000 } else { 1_000 },
                    (Some(_), false) => 10_000,
                };
                if tabs.is_none() {
                    failures = failures.saturating_add(1);
                } else {
                    failures = 0;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(delay_ms))
                    .await;
            }
        })
        .detach();
    }

    /// Whether a chat tab for this session is open in any workspace.
    pub(crate) fn session_is_open(&self, session_id: &str) -> bool {
        let mut roots: Vec<&console_core::WorkspaceNode> = vec![&self.workspace_root];
        roots.extend(self.project_workspace_roots.values());
        roots.iter().any(|root| {
            root.leaves().iter().any(|leaf| {
                leaf.tabs.iter().any(|tab| match tab {
                    WorkspaceTabConfig::Chat { session_id: sid, .. } => sid == session_id,
                    _ => false,
                })
            })
        })
    }

    /// The pane showing a chat, for its run state. Falls back to the main
    /// pane lookup when the chat is only in a stashed workspace.
    pub(crate) fn pane_of_session(&self, session_id: &str) -> Option<String> {
        let mut roots: Vec<&console_core::WorkspaceNode> = vec![&self.workspace_root];
        roots.extend(self.project_workspace_roots.values());
        for root in roots {
            if let Some(leaf) = root.leaves().iter().find(|leaf| {
                leaf.tabs.iter().any(|tab| match tab {
                    WorkspaceTabConfig::Chat { session_id: sid, .. } => sid == session_id,
                    _ => false,
                })
            }) {
                return Some(leaf.id.clone());
            }
        }
        None
    }
}
