//! The pull requests page: opening it in place of the workspace.

use std::rc::Rc;

use console_core::WorkspaceTabConfig;
use console_core::types::LinkedPullRequest;
use console_ui::PullRequestServer;
use console_ui::workspace::ops as workspace_ops;
use gpui::{AppContext, Context, Window};

use super::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// Every saved server with its client and its own projects. The page binds to
    /// one of them at a time, so a project is only ever offered to the server it
    /// lives on.
    fn pull_request_servers(&self) -> Vec<PullRequestServer> {
        self.environments
            .iter()
            .map(|env| PullRequestServer {
                id: env.id.clone(),
                name: env.name.clone(),
                client: self.client_for_server(&env.id),
                projects: self
                    .projects_by_env
                    .get(&env.id)
                    .map(|projects| projects.to_vec())
                    .unwrap_or_default(),
            })
            .collect()
    }

    /// Where the page starts when nothing has been picked on it yet: the server
    /// of the chat opened last, else the starting server.
    fn pull_requests_default_server(&self) -> Option<String> {
        self.pull_requests_server_id
            .clone()
            .or_else(|| self.last_chat_server_id.clone())
            .filter(|id| self.environments.iter().any(|env| &env.id == id))
            .or_else(|| self.starting_server_id())
    }

    /// Remember a server picked on the page, so the next launch starts there.
    pub(crate) fn note_pull_requests_server(&mut self, server_id: &str) {
        if self.pull_requests_server_id.as_deref() == Some(server_id) {
            return;
        }
        self.pull_requests_server_id = Some(server_id.to_string());
        self.save_persisted_environments();
    }

    /// Show the pull requests page. The sidebar stays; the workspace is hidden
    /// behind it, so any chat, terminal or browser tab is exactly as it was.
    pub fn open_pull_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let servers = self.pull_request_servers();
        let preferred = self.pull_requests_default_server();
        let entity = cx.entity().downgrade();
        let on_pick: console_ui::PickedServer = Rc::new(move |server_id, cx| {
            if let Some(app) = entity.upgrade() {
                let server_id = server_id.to_string();
                app.update(cx, |this, _| this.note_pull_requests_server(&server_id));
            }
        });
        let first_open = self.pull_requests_view.is_none();
        let view = match &self.pull_requests_view {
            Some(view) => view.clone(),
            None => {
                let view = cx.new(|cx| console_ui::PullRequestsView::new(window, cx));
                self.pull_requests_view = Some(view.clone());
                view
            }
        };
        let open_entity = cx.entity().downgrade();
        let saved_filters = self.pull_requests_filters.clone();
        let filters_entity = cx.entity().downgrade();
        let on_filters: console_ui::FiltersChanged = Rc::new(move |filters, cx| {
            if let Some(app) = filters_entity.upgrade() {
                app.update(cx, |this, _| {
                    this.pull_requests_filters = Some(filters);
                    this.save_persisted_environments();
                });
            }
        });
        view.update(cx, |view, cx| {
            if first_open {
                view.set_filters(saved_filters, on_filters);
            }
            view.set_servers(servers, preferred, on_pick);
            view.set_on_open_session(std::rc::Rc::new(move |session_id, _window, cx| {
                if let Some(app) = open_entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.pull_requests_open = false;
                        this.select_and_open_session(session_id, cx);
                        this.sync_workspace_webviews(cx);
                        cx.notify();
                    });
                }
            }));
            view.reload(cx);
        });
        self.pull_requests_open = true;
        // Native webviews paint above GPUI, so they are hidden rather than left
        // at their old bounds behind the page.
        self.sync_workspace_webviews(cx);
        cx.notify();
    }

    /// Hand the window back to the workspace.
    pub fn close_pull_requests(&mut self, cx: &mut Context<Self>) {
        if !self.pull_requests_open {
            return;
        }
        self.pull_requests_open = false;
        self.sync_workspace_webviews(cx);
        cx.notify();
    }
    /// Load the PRs linked to one session for its composer chips. A fetch
    /// already running for the session collapses the triggers into one
    /// request.
    pub fn load_session_pull_requests(&mut self, session_id: String, cx: &mut Context<Self>) {
        if session_id.is_empty()
            || !self
                .session_pull_requests_loading
                .insert(session_id.clone())
        {
            return;
        }
        let client = self.client_for_session(&session_id);
        cx.spawn(async move |entity, cx| {
            let result = client
                .pull_requests
                .session_pull_requests(&session_id)
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.session_pull_requests_loading.remove(&session_id);
                        match result {
                            Ok(list) => {
                                let rows: Rc<[LinkedPullRequest]> = Rc::from(list.pull_requests);
                                this.session_pull_requests.insert(session_id.clone(), rows);
                                this.session_pull_requests_fetched_at
                                    .insert(session_id, std::time::Instant::now());
                            }
                            Err(err) => {
                                log::debug!("Failed to load session pull requests: {err:#}")
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Re-fetch a session's chips when the cached row is older than
    /// `pr_chip_refresh_ttl`. A merge that happened outside the server can
    /// miss the event bus entirely, so anything showing a chip rechecks on a
    /// slow clock instead of trusting one delivery.
    pub(crate) fn refresh_stale_session_pull_requests(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        const PR_CHIP_REFRESH_TTL: std::time::Duration = std::time::Duration::from_secs(60);
        // Nothing showing: a session with no linked PRs never rechecks on
        // the clock, so an idle chat costs no GitHub reads.
        if self
            .session_pull_requests
            .get(session_id)
            .is_none_or(|rows| rows.is_empty())
        {
            return;
        }
        let fresh = self
            .session_pull_requests_fetched_at
            .get(session_id)
            .is_some_and(|at| at.elapsed() < PR_CHIP_REFRESH_TTL);
        if !fresh {
            self.load_session_pull_requests(session_id.to_string(), cx);
        }
    }

    /// Open a linked PR as a normal workspace tab beside the chat.
    pub fn open_linked_pull_request(
        &mut self,
        session_id: &str,
        owner: String,
        repo: String,
        number: u32,
        cx: &mut Context<Self>,
    ) {
        let server_id = self
            .env_id_for_session(session_id)
            .or_else(|| self.pull_requests_default_server())
            .unwrap_or_default();
        let linked = self.session_pull_requests.get(session_id).and_then(|rows| {
            rows.iter().find(|pr| {
                pr.repo_owner.eq_ignore_ascii_case(&owner)
                    && pr.repo_name.eq_ignore_ascii_case(&repo)
                    && pr.number == number
            })
        });
        let summary = linked.and_then(|pr| pr.summary.as_ref());
        let title = summary
            .map(|s| s.title.clone())
            .unwrap_or_else(|| format!("#{} · {}/{}", number, owner, repo));
        let state = summary
            .map(|s| s.state.clone())
            .unwrap_or_else(|| "open".into());
        let is_draft = summary.is_some_and(|s| s.is_draft);
        let mut tab = WorkspaceTabConfig::PullRequest {
            server_id,
            owner,
            repo,
            number,
            title,
            state,
            is_draft,
            project_id: None,
            last_active_at_ms: Some(chrono::Utc::now().timestamp_millis()),
        };
        let tab_id = tab.id();
        let last_active_at_ms = tab.last_active_at_ms();
        if let Some(existing_pane_id) =
            workspace_ops::focus_tab(&mut self.workspace_root, &tab_id, last_active_at_ms)
        {
            self.active_pane_id = Some(existing_pane_id);
        } else {
            let pane_id = self.target_subtab_pane_id();
            tab.set_project_id(self.pane_workspace_key(&pane_id));
            workspace_ops::open_tab(&mut self.workspace_root, &pane_id, tab);
            self.active_pane_id = Some(pane_id);
        }
        self.sync_workspace_webviews(cx);
        self.persist_workspaces();
        cx.notify();
    }
}
