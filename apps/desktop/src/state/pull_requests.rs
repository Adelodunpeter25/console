//! The pull requests page: opening it in place of the workspace.

use gpui::{AppContext, Context, Window};

use super::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// Show the pull requests page. The sidebar stays; the workspace is hidden
    /// behind it, so any chat, terminal or browser tab is exactly as it was.
    pub fn open_pull_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.client_for_selected_server();
        let projects = self.sidebar_filter_projects();
        let view = match &self.pull_requests_view {
            Some(view) => view.clone(),
            None => {
                let view =
                    cx.new(|cx| console_ui::PullRequestsView::new(client.clone(), window, cx));
                self.pull_requests_view = Some(view.clone());
                view
            }
        };
        let entity = cx.entity().downgrade();
        view.update(cx, |view, cx| {
            view.set_client(client);
            view.set_projects(projects);
            view.set_on_open_session(std::rc::Rc::new(move |session_id, _window, cx| {
                if let Some(app) = entity.upgrade() {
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
