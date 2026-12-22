//! Agent browser tab: the live, read-only stream of a chat's server-side
//! agent tab, shown in its own workspace tab.

use console_core::WorkspaceTabConfig;
use console_ui::workspace::ops as workspace_ops;
use gpui::{AppContext, Context};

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
        cx: &mut Context<Self>,
    ) -> gpui::Entity<console_ui::AgentBrowserViewer> {
        let server = server_id
            .map(str::to_owned)
            .filter(|s| !s.is_empty())
            .or_else(|| self.env_id_for_session(session_id))
            .unwrap_or_default();
        let key = format!("agentBrowser:{server}:{session_id}");
        let client = self.client_for_server(&server);
        let view = match self.agent_browser_views.get(&key) {
            Some(view) => view.clone(),
            None => {
                let client = client.clone();
                let view = cx.new(|cx| {
                    console_ui::AgentBrowserViewer::new(client, session_id.to_string(), cx)
                });
                self.agent_browser_views.insert(key, view.clone());
                view
            }
        };
        let tabs = self
            .agent_browser_tabs
            .get(session_id)
            .cloned()
            .unwrap_or_default();
        view.update(cx, |view, cx| {
            view.set_client(client, cx);
            view.set_tabs(tabs, cx);
        });
        view
    }

    /// The floating browser card for a chat, when it should be on screen. It
    /// appears by itself once the agent browses during a run; tabs left over
    /// from an earlier run only show the pill.
    pub(crate) fn agent_browser_preview(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Entity<console_ui::AgentBrowserPreview>> {
        let tabs = self
            .agent_browser_tabs
            .get(session_id)
            .filter(|tabs| !tabs.is_empty())?
            .clone();
        let working = self.is_session_running(session_id);
        if working && !self.agent_browser_previews.contains_key(session_id) {
            self.show_agent_browser_preview(session_id, cx);
        }
        let preview = self.agent_browser_previews.get(session_id)?.clone();
        if preview.read(cx).mode() == console_ui::PreviewMode::Closed
            || self.agent_browser_tab_visible(session_id)
        {
            return None;
        }
        preview.update(cx, |preview, cx| preview.set_context(&tabs, working, cx));
        Some(preview)
    }

    fn show_agent_browser_preview(&mut self, session_id: &str, cx: &mut Context<Self>) {
        if let Some(preview) = self.agent_browser_previews.get(session_id) {
            preview.update(cx, |preview, cx| {
                preview.set_mode(console_ui::PreviewMode::Open, cx)
            });
            return;
        }
        let client =
            self.client_for_server(&self.env_id_for_session(session_id).unwrap_or_default());
        let id = session_id.to_string();
        let preview = cx.new(|cx| console_ui::AgentBrowserPreview::new(client, id.clone(), cx));
        cx.subscribe(&preview, move |this, _, event, cx| match event {
            console_ui::AgentBrowserPreviewEvent::OpenFull => this.open_agent_browser_tab(&id, cx),
        })
        .detach();
        self.agent_browser_previews
            .insert(session_id.to_string(), preview);
    }

    /// The Watch Browser pill: brings a hidden card back, and opens the full
    /// tab once the card is already there.
    pub(crate) fn watch_agent_browser(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let open = self
            .agent_browser_previews
            .get(session_id)
            .is_some_and(|preview| preview.read(cx).mode() == console_ui::PreviewMode::Open);
        if open || self.agent_browser_tab_visible(session_id) {
            self.open_agent_browser_tab(session_id, cx);
        } else {
            self.show_agent_browser_preview(session_id, cx);
            cx.notify();
        }
    }

    fn agent_browser_tab_visible(&self, session_id: &str) -> bool {
        self.visible_leaves().iter().any(|leaf| {
            leaf.tabs.iter().any(|tab| {
                leaf.active_tab_id.as_deref() == Some(tab.id().as_str())
                    && matches!(tab, WorkspaceTabConfig::AgentBrowser { session_id: sid, .. } if sid == session_id)
            })
        })
    }

    /// Drop surfaces whose tab is gone from every workspace.
    pub(crate) fn close_unused_agent_browser_views(&mut self) {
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
        self.agent_browser_views.retain(|key, _| open.contains(key));
    }

    /// Recheck a chat's agent tabs from render. The push from the server is
    /// the fast path; this is the floor under a missed one, and must stay
    /// rate-limited because a live card redraws the chat with every frame.
    pub(crate) fn refresh_stale_agent_browser_tabs(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        const TTL: std::time::Duration = std::time::Duration::from_secs(20);
        let fresh = self
            .agent_browser_tabs_fetched_at
            .get(session_id)
            .is_some_and(|at| at.elapsed() < TTL);
        if !fresh {
            self.refresh_agent_browser_tabs(session_id, cx);
        }
    }

    /// Fetch a chat's open agent tabs once. Called when the chat opens
    /// and again on every `browser_tabs` push from the server, so the
    /// Watch Browser pill follows tab changes without polling.
    pub(crate) fn refresh_agent_browser_tabs(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let session_id = session_id.to_string();
        self.agent_browser_tabs_fetched_at
            .insert(session_id.clone(), std::time::Instant::now());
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
                            this.agent_browser_tabs.insert(session_id.clone(), tabs);
                            if changed {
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
