//! The commit list behind the picker: paging, search, the live head of history,
//! and evicting a checkout's history once no tab reads it.
//!
//! Every tab on a checkout shares one list, so it is keyed by checkout rather
//! than by tab — one fetch, one stream, however many panes show it.

use console_core::WorkspaceTabConfig;
use console_core::types::{COMMIT_PAGE_SIZE, GitCommit};
use gpui::Context;

use crate::state::app::ConsoleDesktopApp;

/// How long typing must pause before the picker searches. Long enough that a
/// typed word costs one request, short enough not to feel laggy.
const SEARCH_DEBOUNCE_MS: u64 = 220;

impl ConsoleDesktopApp {
    /// Key for one list of history: the checkout plus the query it was fetched
    /// with. Empty query is the unfiltered list, which is the one the live
    /// stream maintains and the one a picker shows before anything is typed.
    pub(crate) fn changes_review_history_key(checkout_key: &str, query: &str) -> String {
        format!("{checkout_key}\x00{}", query.trim())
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
                        match page {
                            Ok(page) => {
                                this.changes_review_commits
                                    .insert(key.clone(), std::rc::Rc::from(page.commits.clone()));
                                this.changes_review_more
                                    .insert(key, (page.next_cursor.clone(), page.has_more));
                            }
                            // An empty page, not silence. `loading` is "the key is
                            // absent", so a failed fetch that stored nothing left
                            // the picker on its spinner for good, with no way to
                            // retry from the UI.
                            Err(err) => {
                                log::warn!("Failed to fetch commit history: {err}");
                                this.changes_review_commits
                                    .insert(key.clone(), std::rc::Rc::from([]));
                                this.changes_review_more.insert(key, (None, false));
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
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
        let headline = Self::changes_review_history_key(&key, "");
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

        // History keys are "checkout\0query"; liveness is per checkout.
        let checkout_of = |key: &str| key.split('\0').next().unwrap_or(key).to_owned();
        self.changes_review_commits
            .retain(|key, _| live.contains(&checkout_of(key)));
        self.changes_review_more
            .retain(|key, _| live.contains(&checkout_of(key)));
        if let Some((watched, _)) = &self.changes_review_commit_watch
            && !live.contains(watched)
        {
            // Assignment, not a read: replacing the option drops the task, and
            // dropping the task is what stops the stream.
            self.changes_review_commit_watch = None;
        }
    }
}
