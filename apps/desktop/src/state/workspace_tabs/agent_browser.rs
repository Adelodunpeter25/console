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
            let tabs = self
                .agent_browser_tabs
                .get(session_id)
                .cloned()
                .unwrap_or_default();
            view.update(cx, |view, cx| {
                view.set_client(self.client_for_server(&server));
                view.set_tab(tab_id.map(str::to_owned));
                view.set_tabs(tabs, cx);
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
        {
            let tabs = self
                .agent_browser_tabs
                .get(session_id)
                .cloned()
                .unwrap_or_default();
            view.update(cx, |view, cx| view.set_tabs(tabs, cx));
        }
        self.agent_browser_views.insert(key.clone(), view.clone());
        view
    }

    /// Show each agent-browser surface only while its tab is the active tab
    /// of a visible pane and settings are closed.
    pub(crate) fn sync_agent_browser_webview(&self, cx: &mut Context<Self>) {
        let visible_ids: std::collections::HashSet<String> =
            if self.settings_open || self.pull_requests_open {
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

    /// Fetch a chat's open agent tabs once. Called when the chat opens
    /// and again on every `browser_tabs` push from the server, so the
    /// Watch Browser pill follows tab changes without polling.
    pub(crate) fn refresh_agent_browser_tabs(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let session_id = session_id.to_string();
        let client =
            self.client_for_server(&self.env_id_for_session(&session_id).unwrap_or_default());
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_entity, cx| {
            let tabs = client.sessions.browser_tabs(&session_id).await.ok();
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Some(tabs) = tabs {
                            let changed = this.agent_browser_tabs.get(&session_id) != Some(&tabs);
                            this.agent_browser_tabs
                                .insert(session_id.clone(), tabs.clone());
                            if changed {
                                for view in this.agent_browser_views.values() {
                                    let session_tabs = tabs.clone();
                                    view.update(cx, |view, cx| view.set_tabs(session_tabs, cx));
                                }
                                cx.notify();
                            }
                        }
                    });
                }
            });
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
                    WorkspaceTabConfig::Chat {
                        session_id: sid, ..
                    } => sid == session_id,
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
                    WorkspaceTabConfig::Chat {
                        session_id: sid, ..
                    } => sid == session_id,
                    _ => false,
                })
            }) {
                return Some(leaf.id.clone());
            }
        }
        None
    }
}
