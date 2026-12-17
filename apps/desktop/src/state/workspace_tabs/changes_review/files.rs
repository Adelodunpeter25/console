//! The file list behind a Changes view: which selection is showing, the live
//! working-tree status that keeps it current, and the patches for expanded rows.
//!
//! The working tree and a commit go down the same path — one selected list of
//! files. Neither is special-cased: the working tree simply happens to be the
//! one with a stream feeding it, because a commit cannot change.

use console_core::WorkspaceTabConfig;
use console_core::types::git_change_rows;
use gpui::Context;
use std::rc::Rc;

use crate::state::app::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// What a chat's Changes view is showing: `None` for the working tree.
    pub(crate) fn changes_review_selected_commit(&self, session_id: &str) -> Option<String> {
        self.changes_review_selection
            .get(session_id)
            .cloned()
            .flatten()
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
            let (files, load_error) = match &commit {
                None => match client.git.get_status(Some(&repo_path)).await {
                    Ok(summary) if !summary.is_git_repository => (
                        Vec::new(),
                        Some("This folder is not a git repository.".to_string()),
                    ),
                    Ok(summary) => (summary.files, None),
                    Err(err) => (Vec::new(), Some(format!("Unable to load changes: {err}"))),
                },
                Some(sha) => match client.git.commit_files(&repo_path, sha).await {
                    Ok(response) => (response.files, None),
                    Err(err) => (
                        Vec::new(),
                        Some(format!("Unable to load this commit: {err}")),
                    ),
                },
            };
            let rows = git_change_rows(&files, Some(&repo_path));
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        // The working tree's entries are kept as the live list
                        // too: it is the same fetch, and the pill and the review
                        // tab must not disagree about the same checkout.
                        // The error slot belongs to the working tree; a failed
                        // commit fetch is logged but must not label the checkout
                        // as unreadable.
                        if commit.is_none() {
                            if let Some(error) = &load_error {
                                this.changes_review_errors
                                    .insert(checkout_key.clone(), error.clone());
                                this.changes_review_status.remove(&checkout_key);
                            } else {
                                this.changes_review_errors.remove(&checkout_key);
                                this.changes_review_status
                                    .insert(checkout_key, std::rc::Rc::from(files));
                            }
                        }
                        this.changes_review_rows_loading.remove(&key);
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
        let watch_server = server_id.map(str::to_owned);
        let watch_repo = repo_path.clone();
        let task = cx.spawn(async move |entity, cx| {
            use futures_util::StreamExt;
            // Reconnects on its own. A stream that ends drops the picker's only
            // source of working-tree changes, and nothing else would ever ask
            // again: the last snapshot would sit there looking current forever.
            // Backing off keeps a server that is down from being hammered.
            let mut backoff = std::time::Duration::from_secs(1);
            loop {
                let mut stream = transport
                    .watch_git_status(&client, &watch_path)
                    .await
                    .map_err(|err| log::warn!("Failed to connect to changes status watch: {err}"))
                    .ok();
                if stream.is_none() {
                    let watched_key = watched_key.clone();
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.changes_review_errors
                                    .entry(watched_key)
                                    .or_insert_with(|| {
                                        "Unable to load changes. Retrying…".to_string()
                                    });
                                cx.notify();
                            });
                        }
                    });
                }
                if let Some(stream) = stream.as_mut() {
                    backoff = std::time::Duration::from_secs(1);
                    while let Some(Ok(status)) = stream.next().await {
                        let watched_key = watched_key.clone();
                        cx.update(|cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, cx| {
                                    if status.is_git_repository {
                                        this.changes_review_errors.remove(&watched_key);
                                        this.changes_review_status.insert(
                                            watched_key.clone(),
                                            std::rc::Rc::from(status.files),
                                        );
                                    } else {
                                        this.changes_review_status.remove(&watched_key);
                                        this.changes_review_errors.insert(
                                            watched_key.clone(),
                                            "This folder is not a git repository.".to_string(),
                                        );
                                    }
                                    // Every cached patch for this checkout describes
                                    // the version of the tree that just changed.
                                    // Dropping them re-fetches whatever is still
                                    // expanded; the alternative was a stale patch
                                    // until the tab was closed and reopened.
                                    this.invalidate_changes_review_diffs(
                                        watch_server.as_deref(),
                                        &watch_repo,
                                    );
                                    cx.notify();
                                });
                            }
                        });
                    }
                }
                // The app is gone, or the watcher was replaced by another
                // checkout: either way this loop must stop.
                let still_wanted = cx.update(|cx| {
                    entity
                        .upgrade()
                        .is_some_and(|app| app.read(cx).watching_changes_status(&watched_key))
                });
                if !still_wanted {
                    return;
                }
                cx.background_executor().timer(backoff).await;
                backoff = (backoff * 2).min(std::time::Duration::from_secs(30));
            }
        });
        self.changes_review_status_watch = Some((checkout_key, task));
    }

    /// Whether `checkout_key` is still the checkout whose status is being
    /// watched. Read by the stream loop to tell "reconnect" from "stop".
    pub(crate) fn watching_changes_status(&self, checkout_key: &str) -> bool {
        self.changes_review_status_watch
            .as_ref()
            .is_some_and(|(watched, _)| watched == checkout_key)
    }

    /// Drop the cached file lists and the stream for checkouts no chat is
    /// showing.
    ///
    /// The status cache outlives the review tab on purpose — the composer pill
    /// reads it with no tab open — so it is swept by liveness like the history
    /// is, or every checkout visited would keep its files and its SSE loop for
    /// the life of the app.
    pub(crate) fn trim_changes_review_files(&mut self) {
        let mut live: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut collect = |root: &console_core::WorkspaceNode| {
            for leaf in root.leaves() {
                for tab in &leaf.tabs {
                    let WorkspaceTabConfig::Chat { session_id, .. } = tab else {
                        continue;
                    };
                    if let Some(path) = self.session_cwd(session_id, None, &leaf.id) {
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

        self.changes_review_status
            .retain(|checkout, _| live.contains(checkout));
        // A commit's list is keyed `<checkout>\n<sha>`: suffix-swept by the
        // checkout it belongs to.
        self.changes_review_commit_files.retain(|key, _| {
            key.split_once('\n')
                .is_none_or(|(checkout, _)| live.contains(checkout))
        });
        if let Some((watched, _)) = &self.changes_review_status_watch
            && !live.contains(watched)
        {
            // Assignment, not a read: replacing the option drops the task, and
            // dropping the task stops the stream.
            self.changes_review_status_watch = None;
        }
    }

    /// Drop every cached patch belonging to one checkout.
    ///
    /// A patch is fetched once per row and then reused, which is what made an
    /// open row keep showing the version of the file it was opened against.
    /// Called when the file list is refreshed: whatever is still expanded asks
    /// again, and a failed fetch gets another chance instead of staying dead
    /// until the tab closes.
    pub(crate) fn invalidate_changes_review_diffs(
        &mut self,
        server_id: Option<&str>,
        repo_path: &str,
    ) {
        // Patch keys are `<tab id>|<commit>|<path>` and carry no checkout, so
        // the tabs on this checkout are what select the entries.
        let tab_ids = self.changes_review_tab_ids_for_checkout(server_id, repo_path);
        if tab_ids.is_empty() {
            return;
        }
        let stale = |key: &String| {
            tab_ids
                .iter()
                .any(|tab_id| key.starts_with(&format!("{tab_id}|")))
        };
        self.changes_review_diffs.retain(|key, _| !stale(key));
        self.changes_review_diff_errors.retain(|key| !stale(key));
        self.changes_review_diff_loading.retain(|key| !stale(key));
    }

    /// The ids of every open review tab reading one checkout.
    fn changes_review_tab_ids_for_checkout(
        &self,
        server_id: Option<&str>,
        repo_path: &str,
    ) -> Vec<String> {
        let wanted = self.changes_review_checkout_key(server_id, repo_path);
        let mut ids = Vec::new();
        let mut collect = |root: &console_core::WorkspaceNode| {
            for leaf in root.leaves() {
                for tab in &leaf.tabs {
                    if let WorkspaceTabConfig::ChangesReview { session_id, .. } = tab
                        && let Some(path) = self.session_cwd(session_id, None, &leaf.id)
                    {
                        let server_id = self.changes_review_server_id(session_id);
                        if self.changes_review_checkout_key(server_id.as_deref(), &path) == wanted {
                            ids.push(tab.id());
                        }
                    }
                }
            }
        };
        collect(&self.workspace_root);
        for root in self.project_workspace_roots.values() {
            collect(root);
        }
        ids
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
        if self.changes_review_diffs.contains_key(&key)
            || self.changes_review_diff_loading.contains(&key)
        {
            return;
        }
        // Claimed before the fetch, so a re-render during the round-trip does
        // not spawn a second call for the same file. The claim lives in the
        // loading set, not the cache: a placeholder diff in the cache would
        // read as "loaded" and the row would draw an empty viewer with no
        // skeleton while the patch is still on its way.
        self.changes_review_diff_loading.insert(key.clone());
        self.changes_review_diff_errors.remove(&key);
        let client = self.changes_review_client(server_id);
        cx.spawn(async move |entity, cx| {
            let result = client
                .git
                .get_diff(Some(&repo_path), Some(&path), commit.as_deref())
                .await
                .map(|resp| resp.parsed_diff.unwrap_or_default());
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.changes_review_diff_loading.remove(&key);
                        match result {
                            Ok(diff) => {
                                this.changes_review_diffs.insert(key, diff);
                            }
                            Err(err) => {
                                log::warn!("Failed to fetch patch for {path}: {err}");
                                // Recorded apart from the cache: the row renders
                                // "could not load" instead of spinning forever.
                                this.changes_review_diff_errors.insert(key);
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }
}
