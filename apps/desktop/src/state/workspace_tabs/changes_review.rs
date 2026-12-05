//! "View all" changes review tab: which commit it shows, the file list for
//! that selection, and the commit picker that drives it.
//!
//! Git is the only source. The recorded per-session diff is gone: with
//! code-mode active the agent writes through the JavaScript REPL, so that diff
//! no longer reflects what actually changed, and keeping both invited the
//! wrong one.

use console_core::WorkspaceTabConfig;
use console_core::types::{COMMIT_PAGE_SIZE, GitCommit, git_change_rows};
use console_ui::workspace::ops as workspace_ops;
use gpui::Context;
use std::rc::Rc;

use crate::state::app::ConsoleDesktopApp;

/// How long typing must pause before the picker searches. Long enough that a
/// typed word costs one request, short enough not to feel laggy.
const SEARCH_DEBOUNCE_MS: u64 = 220;

impl ConsoleDesktopApp {
    /// Open (or focus) the review tab for a session, on whatever it was last
    /// showing. Reopening used to reset to the working tree, which silently threw
    /// away the commit the user had picked.
    pub fn open_changes_review_tab(&mut self, session_id: String, cx: &mut Context<Self>) {
        let commit = self.changes_review_selected_commit(&session_id);
        self.set_changes_review_commit(session_id, commit, cx);
    }

    /// What a chat's Changes view is showing: `None` for the working tree.
    pub(crate) fn changes_review_selected_commit(&self, session_id: &str) -> Option<String> {
        self.changes_review_selection
            .get(session_id)
            .cloned()
            .flatten()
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

    /// Key for one list of history: the checkout plus the query it was fetched
    /// with. Empty query is the unfiltered list, which is the one the live
    /// stream maintains and the one a picker shows before anything is typed.
    pub(crate) fn changes_review_history_key(checkout_key: &str, query: &str) -> String {
        format!("{checkout_key}\x00{}", query.trim())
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

    /// Fetch the file list for a review tab: the working tree, or one commit.
    pub(crate) fn fetch_changes_review_data(
        &mut self,
        tab_id: &str,
        server_id: Option<&str>,
        repo_path: String,
        commit: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let client = self.changes_review_client(server_id);
        let key = Self::changes_review_rows_key(tab_id, commit.as_deref());
        let checkout_key = self.changes_review_checkout_key(server_id, &repo_path);
        cx.spawn(async move |entity, cx| {
            let files = match &commit {
                None => client
                    .git
                    .get_status(Some(&repo_path))
                    .await
                    .map(|summary| summary.files),
                Some(sha) => client
                    .git
                    .commit_files(&repo_path, sha)
                    .await
                    .map(|response| response.files),
            };
            let files = match files {
                Ok(files) => files,
                Err(err) => {
                    log::warn!("Failed to fetch changes review data: {err}");
                    Vec::new()
                }
            };
            let rows = git_change_rows(&files, Some(&repo_path));
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        // The working tree's entries are kept as the live list
                        // too: it is the same fetch, and the pill and the review
                        // tab must not disagree about the same checkout.
                        if commit.is_none() {
                            this.changes_review_status
                                .insert(checkout_key, std::rc::Rc::from(files));
                        }
                        this.changes_review_data
                            .insert(key, std::rc::Rc::from(rows));
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Keep one checkout's working-tree status live, driven by the server's
    /// status stream. Called every render so it follows the checkout on screen;
    /// re-claiming an already-watched checkout costs nothing.
    ///
    /// Only the working tree is watched. A commit cannot change, so its file
    /// list is fetched once and left alone.
    pub(crate) fn watch_changes_review_status(
        &mut self,
        server_id: Option<&str>,
        repo_path: String,
        cx: &mut Context<Self>,
    ) {
        let checkout_key = self.changes_review_checkout_key(server_id, &repo_path);
        if let Some((watched, _)) = &self.changes_review_status_watch
            && watched == &checkout_key
        {
            return;
        }
        self.changes_review_status_watch = None;

        let client = self.changes_review_client(server_id);
        let transport = self.transport;
        let watch_path = repo_path.clone();
        let watched_key = checkout_key.clone();
        let task = cx.spawn(async move |entity, cx| {
            use futures_util::StreamExt;
            let mut stream = match transport.watch_git_status(&client, &watch_path).await {
                Ok(stream) => stream,
                Err(err) => {
                    log::warn!("Failed to connect to changes status watch: {err}");
                    return;
                }
            };
            while let Some(Ok(status)) = stream.next().await {
                let watched_key = watched_key.clone();
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.changes_review_status
                                .insert(watched_key, std::rc::Rc::from(status.files));
                            cx.notify();
                        });
                    }
                });
            }
        });
        self.changes_review_status_watch = Some((checkout_key, task));
    }

    /// The file list for whatever a checkout is currently showing: the live
    /// working tree, or the commit that is selected.
    pub(crate) fn changes_review_files(
        &self,
        server_id: Option<&str>,
        repo_path: &str,
        commit: Option<&str>,
    ) -> Rc<[console_core::types::GitFileEntry]> {
        let checkout_key = self.changes_review_checkout_key(server_id, repo_path);
        match commit {
            None => self
                .changes_review_status
                .get(&checkout_key)
                .cloned()
                .unwrap_or_else(|| Rc::from([])),
            Some(sha) => {
                let key = format!("{checkout_key}\n{sha}");
                self.changes_review_commit_files
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| Rc::from([]))
            }
        }
    }

    /// Fetch one commit's file list, for the pill.
    ///
    /// The review tab already loads the selected commit's rows, but the pill has
    /// to read them while the chat tab is on screen, with no review tab open.
    /// Cached per checkout + commit, so paging back to a commit costs nothing.
    pub(crate) fn ensure_changes_review_commit_files(
        &mut self,
        server_id: Option<&str>,
        repo_path: String,
        sha: String,
        cx: &mut Context<Self>,
    ) {
        let checkout_key = self.changes_review_checkout_key(server_id, &repo_path);
        let key = format!("{checkout_key}\n{sha}");
        if self.changes_review_commit_files.contains_key(&key) {
            return;
        }
        self.changes_review_commit_files
            .insert(key.clone(), Rc::from([]));
        let client = self.changes_review_client(server_id);
        cx.spawn(async move |entity, cx| {
            let files = client
                .git
                .commit_files(&repo_path, &sha)
                .await
                .map(|response| response.files)
                .unwrap_or_else(|err| {
                    log::warn!("Failed to fetch commit files: {err}");
                    Vec::new()
                });
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.changes_review_commit_files
                            .insert(key, std::rc::Rc::from(files));
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Debounce a keystroke in the picker's search into one server query.
    ///
    /// Each keystroke restarts the wait, so a burst of typing costs one request
    /// when it stops rather than one per character. A search is a different
    /// list from the unfiltered history, so its rows start empty and page one
    /// of the matches replaces them.
    pub(crate) fn schedule_changes_review_search(&mut self, cx: &mut Context<Self>) {
        // Bumped per keystroke: a timer that wakes up after a later keystroke
        // has superseded it stays silent.
        self.changes_review_search_seq += 1;
        let seq = self.changes_review_search_seq;
        let query = self.changes_review_search.read(cx).content().to_owned();
        cx.spawn(async move |entity, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(SEARCH_DEBOUNCE_MS))
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        // A later keystroke owns the query now.
                        if this.changes_review_search_seq != seq {
                            return;
                        }
                        this.apply_changes_review_search(query, cx);
                    });
                }
            });
        })
        .detach();
    }

    /// Point the picker's history at the server's matches for `query`.
    ///
    /// The query decides the cache key, so a search and the unfiltered list are
    /// separate entries: switching back to an empty query shows the rows the
    /// live stream was maintaining all along, and page two of a search resumes
    /// from its own cursor.
    fn apply_changes_review_search(&mut self, query: String, cx: &mut Context<Self>) {
        self.changes_review_query = query.trim().to_string();
        cx.notify();
    }

    /// Load the first page of history for a repository.
    ///
    /// Every tab reading the same checkout shares this one list, so a picker
    /// opened in three panes costs one fetch.
    pub(crate) fn fetch_changes_review_commits(
        &mut self,
        server_id: Option<&str>,
        repo_path: String,
        query: String,
        cx: &mut Context<Self>,
    ) {
        let client = self.changes_review_client(server_id);
        let checkout_key = self.changes_review_checkout_key(server_id, &repo_path);
        let key = Self::changes_review_history_key(&checkout_key, &query);
        let searching = !query.trim().is_empty();
        cx.spawn(async move |entity, cx| {
            let page = client
                .git
                .log(
                    &repo_path,
                    COMMIT_PAGE_SIZE,
                    None,
                    searching.then_some(query.as_str()),
                )
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Ok(page) = page {
                            this.changes_review_commits
                                .insert(key.clone(), std::rc::Rc::from(page.commits.clone()));
                            this.changes_review_more
                                .insert(key, (page.next_cursor.clone(), page.has_more));
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Fetch one row's patch, for an expanded row in a review tab.
    ///
    /// Rows carry only git's file list, so the patch is asked for on expand and
    /// cached per tab + path. `commit` selects the commit's patch; without it
    /// the call resolves to the working tree.
    pub(crate) fn fetch_changes_review_diff(
        &mut self,
        tab_id: &str,
        server_id: Option<&str>,
        repo_path: String,
        commit: Option<String>,
        path: String,
        cx: &mut Context<Self>,
    ) {
        let key = Self::changes_review_diff_key(tab_id, commit.as_deref(), &path);
        if self.changes_review_diffs.contains_key(&key) {
            return;
        }
        // Claimed before the fetch, so a re-render during the round-trip does
        // not spawn a second call for the same file.
        self.changes_review_diffs.insert(key.clone(), String::new());
        let client = self.changes_review_client(server_id);
        cx.spawn(async move |entity, cx| {
            let diff = client
                .git
                .get_diff(Some(&repo_path), Some(&path), commit.as_deref())
                .await
                .map(|resp| resp.diff)
                .unwrap_or_default();
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.changes_review_diffs.insert(key, diff);
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Cache key for one tab's rows: the tab id plus its selection. The tab id
    /// no longer carries the commit, so this is what keeps a commit's file list
    /// from being read back for the working tree after a switch.
    pub(crate) fn changes_review_rows_key(tab_id: &str, commit: Option<&str>) -> String {
        format!("{tab_id}|{}", commit.unwrap_or("worktree"))
    }

    pub(crate) fn changes_review_diff_key(
        tab_id: &str,
        commit: Option<&str>,
        path: &str,
    ) -> String {
        format!("{tab_id}|{}|{path}", commit.unwrap_or("worktree"))
    }

    /// The patch cache key, for the renderer to look a fetched patch up with.
    pub(crate) fn changes_review_diff_lookup(
        tab_id: &str,
        commit: Option<&str>,
        path: &str,
    ) -> String {
        Self::changes_review_diff_key(tab_id, commit, path)
    }

    /// Fetch the next page of history for a repository, filtered by `query`.
    ///
    /// A search is paged like any list. The server walks history and returns
    /// the first page of matches with its own cursor, so page two of a search
    /// resumes from the last matching sha — there is nothing special about
    /// appending to a filtered list, and treating it as "reload from the top"
    /// would refetch page one on every scroll.
    pub(crate) fn fetch_more_changes_review_commits(
        &mut self,
        server_id: Option<&str>,
        repo_path: String,
        query: String,
        cx: &mut Context<Self>,
    ) {
        let checkout_key = self.changes_review_checkout_key(server_id, &repo_path);
        let key = Self::changes_review_history_key(&checkout_key, &query);
        // Scroll paging can ask again every frame it redraws, so a page already
        // on its way must not be asked for twice.
        if !self.changes_review_paging.insert(key.clone()) {
            return;
        }
        let before = match self.changes_review_more.get(&key) {
            // Known end of history: nothing to append.
            Some((_, false)) => {
                self.changes_review_paging.remove(&key);
                return;
            }
            Some((cursor, true)) => cursor.clone(),
            None => None,
        };
        let searching = !query.trim().is_empty();
        let client = self.changes_review_client(server_id);
        cx.spawn(async move |entity, cx| {
            let page = client
                .git
                .log(
                    &repo_path,
                    COMMIT_PAGE_SIZE,
                    before.as_deref(),
                    searching.then_some(query.as_str()),
                )
                .await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Ok(page) = page {
                            // A search starts a list of its own: the rows on
                            // screen are the unfiltered ones and appending to
                            // them would mix two different lists together.
                            let base: Vec<GitCommit> = if searching {
                                Vec::new()
                            } else {
                                this.changes_review_commits
                                    .get(&key)
                                    .map(|rows| rows.as_ref().to_vec())
                                    .unwrap_or_default()
                            };
                            // Merge by sha: the live stream only ever sends the
                            // head, so a page can overlap what we hold.
                            let seen: std::collections::HashSet<String> =
                                base.iter().map(|c| c.sha.clone()).collect();
                            let mut merged = base;
                            merged.extend(
                                page.commits
                                    .iter()
                                    .filter(|c| !seen.contains(&c.sha))
                                    .cloned(),
                            );
                            this.changes_review_commits
                                .insert(key.clone(), std::rc::Rc::from(merged));
                            this.changes_review_more
                                .insert(key.clone(), (page.next_cursor.clone(), page.has_more));
                        }
                        // Cleared whether the page arrived or not: a failed
                        // fetch must not leave paging stuck shut.
                        this.changes_review_paging.remove(&key);
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Follow the head of history for a repository over SSE.
    ///
    /// One stream per checkout, not one per tab: the payload is identical for
    /// every tab reading it, and per-tab streams would multiply subscriptions
    /// for the same frames.
    pub(crate) fn ensure_changes_review_commit_watch(
        &mut self,
        server_id: Option<&str>,
        repo_path: String,
        cx: &mut Context<Self>,
    ) {
        let key = self.changes_review_checkout_key(server_id, &repo_path);
        if let Some((watched, _)) = &self.changes_review_commit_watch
            && watched == &key
        {
            return;
        }
        self.changes_review_commit_watch = None;

        let client = self.changes_review_client(server_id);
        let transport = self.transport;
        let watch_path = repo_path.clone();
        let headline = key.clone();
        let task = cx.spawn(async move |entity, cx| {
            use futures_util::StreamExt;
            let Ok(mut stream) = transport.watch_git_commits(&client, &watch_path).await else {
                log::warn!("Failed to connect to git log watch");
                return;
            };
            while let Some(Ok(page)) = stream.next().await {
                let key = headline.clone();
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            let existing: Vec<GitCommit> = this
                                .changes_review_commits
                                .get(&key)
                                .map(|rows| rows.as_ref().to_vec())
                                .unwrap_or_default();
                            let seen: std::collections::HashSet<&str> =
                                existing.iter().map(|c| c.sha.as_str()).collect();
                            // A frame replaces the head and keeps whatever
                            // deeper pages are loaded. A rebase or reset shows
                            // up as no overlap with the head at all, in which
                            // case the pushed page is the whole truth.
                            let overlaps =
                                page.commits.iter().any(|c| seen.contains(c.sha.as_str()));
                            let merged: Vec<GitCommit> = if existing.is_empty() || !overlaps {
                                page.commits.clone()
                            } else {
                                let mut head: Vec<GitCommit> = page
                                    .commits
                                    .iter()
                                    .filter(|c| !seen.contains(c.sha.as_str()))
                                    .cloned()
                                    .collect();
                                head.extend(existing.iter().cloned());
                                head
                            };
                            let first_page = existing.is_empty();
                            this.changes_review_commits
                                .insert(key.clone(), std::rc::Rc::from(merged));
                            if first_page {
                                this.changes_review_more
                                    .insert(key, (page.next_cursor.clone(), page.has_more));
                            }
                            cx.notify();
                        });
                    }
                });
            }
        });
        self.changes_review_commit_watch = Some((key, task));
    }

    /// Drop the commit history of checkouts no open review tab reads.
    ///
    /// History is keyed by repository path because every tab on that checkout
    /// shares it, but that means closing a tab evicts nothing by itself. It is
    /// swept by liveness instead: the rows and cursor go when the last tab on
    /// the checkout closes, and the history stream is dropped so its SSE loop
    /// stops. Otherwise every checkout visited in a session keeps its page of
    /// commits (and a live stream) until the app quits.
    pub(crate) fn trim_changes_review_commits(&mut self) {
        let mut live: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut collect = |root: &console_core::WorkspaceNode| {
            for leaf in root.leaves() {
                for tab in &leaf.tabs {
                    if let WorkspaceTabConfig::ChangesReview { session_id, .. } = tab
                        && let Some(path) = self.session_cwd(session_id, None, &leaf.id)
                    {
                        let server_id = self.changes_review_server_id(session_id);
                        live.insert(self.changes_review_checkout_key(server_id.as_deref(), &path));
                    }
                }
            }
        };
        collect(&self.workspace_root);
        for root in self.project_workspace_roots.values() {
            collect(root);
        }

        self.changes_review_commits
            .retain(|path, _| live.contains(path));
        self.changes_review_more
            .retain(|path, _| live.contains(path));
        if let Some((watched, _)) = &self.changes_review_commit_watch
            && !live.contains(watched)
        {
            // Assignment, not a read: replacing the option drops the task, and
            // dropping the task is what stops the stream.
            self.changes_review_commit_watch = None;
        }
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
