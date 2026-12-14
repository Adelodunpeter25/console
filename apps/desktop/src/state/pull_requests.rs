//! The pull requests page: opening it in place of the workspace.

use std::rc::Rc;

use console_ui::PullRequestServer;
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
        let view = match &self.pull_requests_view {
            Some(view) => view.clone(),
            None => {
                let view = cx.new(|cx| console_ui::PullRequestsView::new(window, cx));
                self.pull_requests_view = Some(view.clone());
                view
            }
        };
        let open_entity = cx.entity().downgrade();
        view.update(cx, |view, cx| {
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
}
