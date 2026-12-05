//! "View all" Changes review tab: which commit it shows, the file list for
//! that selection, the commit picker that drives it, and the live working-tree
//! status behind both.
//!
//! Git is the only source. The recorded per-session diff is gone: with
//! code-mode active the agent writes through the JavaScript REPL, so that diff
//! no longer reflects what actually changed, and keeping both invited the
//! wrong one.
//!
//! Split by job, all on the same `impl ConsoleDesktopApp` (Rust allows the impl
//! to span files):
//!
//! - this file: the tab itself — opening it, what it shows, and row expansion;
//! - [`files`]: selection, the live status stream, the pill's file list, diffs;
//! - [`history`]: the commit list — paging, search, the live head, eviction.

mod files;
mod history;

use console_core::WorkspaceTabConfig;
use console_ui::workspace::ops as workspace_ops;
use gpui::Context;

use crate::state::app::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// Open (or focus) the review tab for a session, on whatever it was last
    /// showing. Reopening used to reset to the working tree, which silently threw
    /// away the commit the user had picked.
    pub fn open_changes_review_tab(&mut self, session_id: String, cx: &mut Context<Self>) {
        let commit = self.changes_review_selected_commit(&session_id);
        self.set_changes_review_commit(session_id, commit, cx);
    }

    /// Switch a review tab to a commit, or back to the working tree with `None`.
    ///
    /// The tab is per chat, so this rewrites the open tab rather than opening a
    /// second one: the commit is a filter the tab holds, and picking another
    /// should replace what it shows. The tab id ignores the commit for exactly
    /// this reason.
    pub fn set_changes_review_commit(
        &mut self,
        session_id: String,
        commit: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let pane_id = self.target_subtab_pane_id();
        self.changes_review_selection
            .insert(session_id.clone(), commit.clone());
        let tab = WorkspaceTabConfig::ChangesReview {
            server_id: self.changes_review_server_id(&session_id),
            title: self.changes_review_title(commit.as_deref()),
            session_id,
            commit,
            project_id: self.pane_workspace_key(&pane_id),
            last_active_at_ms: Some(chrono::Utc::now().timestamp_millis()),
        };
        let tab_id = tab.id();
        // Replaced in place rather than opened. The tab id deliberately ignores
        // the commit, so `open_tab` would find the existing tab, treat it as
        // already open and keep the old selection: picking a commit did nothing.
        let leaf = workspace_ops::active_leaf(&mut self.workspace_root, Some(&pane_id));
        match leaf.tabs.iter_mut().find(|t| t.id() == tab_id) {
            Some(existing) => {
                let last_active = tab.last_active_at_ms();
                *existing = tab;
                existing.set_last_active_at_ms(last_active);
            }
            None => leaf.tabs.push(tab),
        }
        leaf.active_tab_id = Some(tab_id);

        self.active_pane_id = Some(pane_id);
        self.sync_workspace_webviews(cx);
        self.persist_workspaces();
        cx.notify();
    }

    /// The title a review tab shows for a selection: the commit's subject when
    /// one is picked, else the working tree.
    pub(crate) fn changes_review_title(&self, commit: Option<&str>) -> String {
        let label = match commit {
            None => "Working tree".to_string(),
            Some(sha) => self
                .changes_review_commits
                .values()
                .flat_map(|commits| commits.iter())
                .find(|c| c.sha == sha)
                .map(|c| c.subject.clone())
                .unwrap_or_else(|| sha.chars().take(7).collect()),
        };
        format!("Changes: {label}")
    }

    /// The server a review tab belongs to: the server its chat runs on.
    ///
    /// A Changes tab only ever opens from a chat, so the chat decides the
    /// server — there is no case where this needs a fallback to the front
    /// server. `None` only while the chat is on no known server yet (just
    /// created), which the caller treats as the default server.
    pub(crate) fn changes_review_server_id(&self, session_id: &str) -> Option<String> {
        self.env_id_for_session(session_id)
    }

    /// The client for a review tab's server.
    ///
    /// Taken as the resolved id rather than looked up again, so the client and
    /// the cache key always come from the same server.
    fn changes_review_client(&self, server_id: Option<&str>) -> console_core::ConsoleClient {
        server_id
            .map(|id| self.client_for_server(id))
            .unwrap_or_else(|| self.client.clone())
    }

    /// Key for a checkout's shared history: server id + checkout path.
    ///
    /// Two servers can serve the same path (a clone on each), so a checkout is
    /// identified by server *and* path — keyed on the path alone, one server's
    /// commits would show up under the other's tab.
    pub(crate) fn changes_review_checkout_key(
        &self,
        server_id: Option<&str>,
        repo_path: &str,
    ) -> String {
        // A newline cannot appear in a path, so it separates the two parts
        // without a path ever colliding with a server id.
        format!("{}\n{repo_path}", server_id.unwrap_or("local"))
    }

    /// Toggle a file row expanded within a review tab.
    pub fn toggle_changes_review_expanded(
        &mut self,
        tab_id: &str,
        path: &str,
        cx: &mut Context<Self>,
    ) {
        let set = self
            .changes_review_expanded
            .entry(tab_id.to_string())
            .or_default();
        if !set.remove(path) {
            set.insert(path.to_string());
        }
        cx.notify();
    }
}
