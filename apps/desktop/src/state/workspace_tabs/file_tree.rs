//! Files tab: opening it and toggling its folders.

use console_core::WorkspaceTabConfig;
use console_ui::workspace::ops as workspace_ops;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::Context;

use crate::state::app::ConsoleDesktopApp;

/// The whole tree travels on every refresh, so a build or a busy agent must
/// not turn into one download after another.
const TREE_REFRESH_INTERVAL: Duration = Duration::from_secs(3);
const WATCH_RETRY_FIRST: Duration = Duration::from_secs(1);
const WATCH_RETRY_MAX: Duration = Duration::from_secs(30);

/// Everything the tree on screen is built from, reduced to one number.
fn tree_signature(entries: &[console_core::types::FsTreeEntry]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    for entry in entries {
        format!("{entry:?}").hash(&mut hasher);
    }
    hasher.finish()
}

impl ConsoleDesktopApp {
    /// Open (or focus, if already open) the Files tab in the right-hand split.
    pub fn open_file_tree_tab(&mut self, cx: &mut Context<Self>) {
        let pane_id = self.target_subtab_pane_id();

        let tab = WorkspaceTabConfig::FileTree {
            title: "Files".to_string(),
            project_id: self.pane_workspace_key(&pane_id),
            last_active_at_ms: Some(chrono::Utc::now().timestamp_millis()),
        };
        let tab_id = tab.id();

        workspace_ops::open_tab(&mut self.workspace_root, &pane_id, tab);
        self.active_pane_id = Some(pane_id);
        self.sync_workspace_webviews(cx);
        let tree = self.file_tree_nodes.clone();
        self.file_tree_data.entry(tab_id).or_insert(tree);
        self.persist_workspaces();

        self.refresh_file_tree(cx);
        cx.notify();
    }

    pub fn toggle_file_tree_folder(&mut self, tab_id: &str, path: String, cx: &mut Context<Self>) {
        let expanded = self
            .file_tree_expanded
            .entry(tab_id.to_string())
            .or_default();
        if !expanded.remove(&path) {
            expanded.insert(path);
        }
        cx.notify();
    }

    /// True while a Files tab is the active tab of any pane.
    pub(crate) fn file_tree_tab_active(&self) -> bool {
        self.workspace_root.leaves().iter().any(|leaf| {
            matches!(
                leaf.active_tab_id
                    .as_deref()
                    .and_then(|id| leaf.tabs.iter().find(|t| t.id() == id)),
                Some(WorkspaceTabConfig::FileTree { .. })
            )
        })
    }

    /// Refetch the tree and git status and reconcile the watch streams with
    /// what is on screen. Without an active Files tab only the git watcher
    /// stays up, since it also keeps the branch pickers current.
    pub fn refresh_file_tree(&mut self, cx: &mut Context<Self>) {
        if !self.file_tree_tab_active() {
            self.file_tree_fs_watch = None;
            if self.active_pane_target().1.is_none() {
                self.file_tree_git_watch = None;
            }
            self.ensure_file_tree_git_watcher(cx);
            return;
        }
        let (_, cwd) = self.active_pane_target();
        if cwd.is_none() {
            self.file_tree_fs_watch = None;
            self.file_tree_git_watch = None;
            self.file_tree_nodes = Rc::from([]);
            self.file_tree_signature = None;
            self.set_working_changes(Vec::new());
            cx.notify();
            return;
        }
        self.fetch_file_tree(cx);
        self.fetch_git_changes(cx);
        self.ensure_file_tree_fs_watcher(cx);
        self.ensure_file_tree_git_watcher(cx);
    }

    /// A step of a run may have changed files. The file watcher reports those
    /// itself while it is connected, and refetching as well would double it.
    pub(crate) fn refresh_file_tree_after_step(&mut self, cx: &mut Context<Self>) {
        let watched = self.file_tree_fs_watch.as_ref().map(|(cwd, _)| cwd);
        if self.file_tree_fs_live
            && self.file_tree_tab_active()
            && watched == self.active_pane_target().1.as_ref()
        {
            return;
        }
        self.refresh_file_tree(cx);
    }

    pub fn ensure_file_tree_fs_watcher(&mut self, cx: &mut Context<Self>) {
        let (_, cwd) = self.active_pane_target();
        let Some(cwd) = cwd else {
            return;
        };

        // One stream per target: reuse the live watcher unless the inspector
        // target changed. Dropping the previous task cancels its SSE loop, so
        // repeated refreshes never accumulate duplicate streams.
        if let Some((watched_cwd, _)) = &self.file_tree_fs_watch
            && watched_cwd == &cwd
        {
            return;
        }
        self.file_tree_fs_watch = None;
        self.file_tree_fs_live = false;

        let client = self.client_for_desk();
        let transport = self.transport;
        let watch_cwd = cwd.clone();
        let task = cx.spawn(async move |entity, cx| {
            use futures_util::StreamExt;
            let mut backoff = WATCH_RETRY_FIRST;
            let mut reconnecting = false;
            loop {
                match transport.watch_fs(&client, &watch_cwd).await {
                    Ok(mut stream) => {
                        cx.update(|cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, cx| {
                                    this.file_tree_fs_live = true;
                                    // Changes made while the stream was down
                                    // are not replayed.
                                    if reconnecting {
                                        this.schedule_file_tree_fetch(cx);
                                    }
                                });
                            }
                        });
                        while let Some(Ok(_event)) = stream.next().await {
                            backoff = WATCH_RETRY_FIRST;
                            cx.update(|cx| {
                                if let Some(app) = entity.upgrade() {
                                    app.update(cx, |this, cx| {
                                        // Git working changes arrive on their own
                                        // watch stream now; fs events only refresh the tree.
                                        if this.file_tree_tab_active() {
                                            this.schedule_file_tree_fetch(cx);
                                        }
                                    });
                                }
                            });
                        }
                        cx.update(|cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, _| this.file_tree_fs_live = false);
                            }
                        });
                    }
                    Err(err) => {
                        log::warn!("Failed to connect to fs watch: {err}");
                        // A server without the route never grows one.
                        if console_core::http_status(&err) == Some(404) {
                            return;
                        }
                    }
                }
                reconnecting = true;
                cx.background_executor().timer(backoff).await;
                backoff = (backoff * 2).min(WATCH_RETRY_MAX);
            }
        });
        self.file_tree_fs_watch = Some((cwd, task));
    }

    /// Live git working changes via GET /api/git/status/watch SSE.
    /// One-shot fetch_git_changes stays as the initial snapshot
    /// (and fallback for servers without the watch route); the stream
    /// pushes every recomputed summary after that.
    pub fn ensure_file_tree_git_watcher(&mut self, cx: &mut Context<Self>) {
        let (_, cwd) = self.active_pane_target();
        let Some(cwd) = cwd else {
            return;
        };

        // One stream per target: reuse the live watcher unless the inspector
        // target changed (dropping the previous task cancels its SSE loop).
        if let Some((watched_cwd, _)) = &self.file_tree_git_watch
            && watched_cwd == &cwd
        {
            return;
        }
        self.file_tree_git_watch = None;

        let client = self.client_for_desk();
        let transport = self.transport;
        let watch_cwd = cwd.clone();
        let task = cx.spawn(async move |entity, cx| {
            use futures_util::StreamExt;
            // The server sends the current status on every connect, so a
            // reconnect catches up by itself.
            let mut backoff = WATCH_RETRY_FIRST;
            loop {
                let mut stream = match transport.watch_git_status(&client, &watch_cwd).await {
                    Ok(stream) => stream,
                    Err(err) => {
                        log::warn!("Failed to connect to git status watch: {}", err);
                        if console_core::http_status(&err) == Some(404) {
                            return;
                        }
                        cx.background_executor().timer(backoff).await;
                        backoff = (backoff * 2).min(WATCH_RETRY_MAX);
                        continue;
                    }
                };
                while let Some(Ok(status)) = stream.next().await {
                    backoff = WATCH_RETRY_FIRST;
                    let watch_cwd = watch_cwd.clone();
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                if this.file_tree_tab_active() {
                                    this.set_working_changes(status.files);
                                }
                                // Keep branches in sync across all panes whose cwd matches this repository.
                                let matching_panes: Vec<String> = this
                                    .workspace_pane_states
                                    .iter()
                                    .filter(|(_, state)| {
                                        state.branch_cwd.as_deref() == Some(watch_cwd.as_str())
                                            && state.branch_loaded
                                            && state
                                                .branches
                                                .iter()
                                                .find(|b| b.current)
                                                .map(|b| b.name.as_str())
                                                != Some(status.branch.as_str())
                                    })
                                    .map(|(pane_id, _)| pane_id.clone())
                                    .collect();
                                for pane_id in matching_panes {
                                    this.reload_branches_for_pane(pane_id, watch_cwd.clone(), cx);
                                }
                                cx.notify();
                            });
                        }
                    });
                }
                cx.background_executor().timer(backoff).await;
                backoff = (backoff * 2).min(WATCH_RETRY_MAX);
            }
        });
        self.file_tree_git_watch = Some((cwd, task));
    }

    /// Trailing debounce for inspector tree refreshes: fs events arrive in
    /// bursts (builds, checkouts, git operations), and each fetch is a full
    /// depth-25 directory listing. Each burst becomes a single fetch, and a
    /// steady stream of them one every [`TREE_REFRESH_INTERVAL`].
    pub fn schedule_file_tree_fetch(&mut self, cx: &mut Context<Self>) {
        if self.fs_tree_fetch_pending || !self.file_tree_tab_active() {
            return;
        }
        self.fs_tree_fetch_pending = true;
        let delay = self
            .file_tree_fetched_at
            .map(|at| TREE_REFRESH_INTERVAL.saturating_sub(at.elapsed()))
            .unwrap_or_default()
            .max(Duration::from_millis(300));
        cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(delay).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.fs_tree_fetch_pending = false;
                        if this.file_tree_tab_active() {
                            this.fetch_file_tree(cx);
                        }
                    });
                }
            });
        })
        .detach();
    }

    pub fn fetch_file_tree(&mut self, cx: &mut Context<Self>) {
        let (_, cwd) = self.active_pane_target();
        let Some(cwd) = cwd else {
            self.file_tree_nodes = Rc::from([]);
            self.file_tree_signature = None;
            self.file_tree_fetch_inflight = None;
            self.file_tree_loading = false;
            self.file_tree_fetch_generation = self.file_tree_fetch_generation.wrapping_add(1);
            cx.notify();
            return;
        };

        // One listing at a time: a refresh asked for meanwhile runs after it.
        if self.file_tree_fetch_inflight.as_deref() == Some(cwd.as_str()) {
            self.file_tree_fetch_queued = true;
            return;
        }
        let shown = self
            .file_tree_signature
            .as_ref()
            .is_some_and(|(shown_cwd, _)| shown_cwd == &cwd);
        if shown
            && self
                .file_tree_fetched_at
                .is_some_and(|at| at.elapsed() < TREE_REFRESH_INTERVAL)
        {
            self.schedule_file_tree_fetch(cx);
            return;
        }
        self.file_tree_fetch_inflight = Some(cwd.clone());
        self.file_tree_fetch_queued = false;

        // Only the first load, with no rows to show, gets a spinner. Later
        // refreshes (reveal a file, fs events, tab switches) keep the existing
        // tree on screen and fetch in the background.
        self.file_tree_loading = self.file_tree_nodes.is_empty();
        self.file_tree_fetch_generation = self.file_tree_fetch_generation.wrapping_add(1);
        let generation = self.file_tree_fetch_generation;
        cx.notify();
        let client = self.client_for_desk();
        let shown_signature = self.file_tree_signature.clone();
        cx.spawn(async move |entity, cx| {
            // Keep the reqwest future on GPUI's context so it can use the
            // Tokio runtime entered by `main`. GPUI's background executor is
            // not a Tokio runtime, and polling reqwest there makes its
            // connector call `tokio::spawn` without a runtime handle.
            let result = match client.fs.get_entries(&cwd, Some(25), Some(true)).await {
                Ok(entries) => {
                    let kinds: std::collections::HashMap<String, String> = entries
                        .iter()
                        .filter_map(|entry| {
                            entry
                                .preview_kind
                                .as_deref()
                                .filter(|kind| !kind.is_empty())
                                .map(|kind| (entry.path.clone(), kind.to_owned()))
                        })
                        .collect();
                    let listed_cwd = cwd.clone();
                    tokio::task::spawn_blocking(move || {
                        let signature = (listed_cwd, tree_signature(&entries));
                        // The listing on screen came back unchanged.
                        let tree = (shown_signature.as_ref() != Some(&signature))
                            .then(|| console_ui::build_tree_from_entries(&entries));
                        (tree, kinds, signature)
                    })
                    .await
                    .map_err(anyhow::Error::from)
                }
                Err(error) => Err(error),
            };
            match result {
                Ok((tree, kinds, signature)) => {
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                // The desk moved to another folder meanwhile.
                                if this.file_tree_fetch_generation != generation {
                                    return;
                                }
                                this.file_tree_loading = false;
                                this.finish_file_tree_fetch(cx);
                                let Some(tree) = tree else {
                                    cx.notify();
                                    return;
                                };
                                this.file_tree_signature = Some(signature);
                                this.file_preview_kinds.extend(kinds);
                                let tree: Rc<[console_ui::FileTreeNode]> = Rc::from(tree);
                                for data in this.file_tree_data.values_mut() {
                                    *data = tree.clone();
                                }
                                this.file_tree_nodes = tree;
                                cx.notify();
                            });
                        }
                    });
                }
                Err(err) => {
                    log::warn!("Failed to fetch inspector fs tree: {}", err);
                    let _ = cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                if this.file_tree_fetch_generation == generation {
                                    this.file_tree_loading = false;
                                    this.finish_file_tree_fetch(cx);
                                }
                                cx.notify();
                            });
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// A listing landed or failed: run the refresh that was asked for meanwhile.
    fn finish_file_tree_fetch(&mut self, cx: &mut Context<Self>) {
        self.file_tree_fetch_inflight = None;
        self.file_tree_fetched_at = Some(Instant::now());
        if std::mem::take(&mut self.file_tree_fetch_queued) {
            self.schedule_file_tree_fetch(cx);
        }
    }

    /// The one place working changes are written: the Files tree's badges are
    /// derived here, once per update, instead of on every repaint.
    fn set_working_changes(&mut self, files: Vec<console_core::types::GitFileEntry>) {
        self.git_badges = Rc::new(console_ui::aggregate_git_badges(&files));
        self.working_changes = Rc::from(files);
    }

    pub fn fetch_git_changes(&mut self, cx: &mut Context<Self>) {
        let (_, cwd) = self.active_pane_target();
        let Some(cwd) = cwd else {
            self.set_working_changes(Vec::new());
            cx.notify();
            return;
        };

        let client = self.client_for_desk();
        cx.spawn(
            async move |entity, cx| match client.git.get_status(Some(&cwd)).await {
                Ok(status) => {
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.set_working_changes(status.files);
                                cx.notify();
                            });
                        }
                    });
                }
                Err(err) => {
                    log::warn!("Failed to fetch inspector git changes: {}", err);
                }
            },
        )
        .detach();
    }
    /// Download one file from the server into this machine's Downloads folder.
    /// Works even when the file lives on a remote machine.
    pub fn download_file_tree_file(&mut self, path: String, cx: &mut Context<Self>) {
        let client = self.client_for_desk();
        let name = std::path::Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "download".into());
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let result = client.fs.download_file(&path, &name).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| match result {
                        Ok(dest) => {
                            let where_ = dest.to_string_lossy().into_owned();
                            this.show_info_prompt(
                                format!("Downloaded {name}"),
                                format!("Saved to {where_}"),
                                cx,
                            );
                        }
                        Err(err) => this.set_error(format!("Couldn't download {name}: {err}"), cx),
                    });
                }
            });
        })
        .detach();
    }

    /// Delete a file or folder. `is_dir` picks the directory endpoint and makes
    /// the confirmation spell out that everything inside will be removed.
    pub fn delete_file_tree_entry(&mut self, path: String, is_dir: bool, cx: &mut Context<Self>) {
        let name = std::path::Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        let message = if is_dir {
            format!("Delete \"{name}\" and everything in it? This can't be undone.")
        } else {
            format!("Delete \"{name}\"? This can't be undone.")
        };

        let Some(handle) = cx.active_window() else {
            log::warn!("No active window to confirm deleting {path}; leaving it alone.");
            return;
        };
        let entity = cx.entity().downgrade();
        let delete_path = path.clone();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let reply = window.prompt(
                    gpui::PromptLevel::Warning,
                    &message,
                    None,
                    &["Delete", "Cancel"],
                    cx,
                );
                cx.spawn(async move |cx| {
                    let Ok(answer) = reply.await else {
                        return;
                    };
                    if answer != 0 {
                        return;
                    }
                    let Some(app) = entity.upgrade() else {
                        return;
                    };
                    app.update(cx, |this, cx| {
                        this.perform_file_tree_delete(delete_path, is_dir, cx);
                    });
                })
                .detach();
            });
        });
    }

    /// The confirmed half of [`Self::delete_file_tree_entry`].
    fn perform_file_tree_delete(&mut self, path: String, is_dir: bool, cx: &mut Context<Self>) {
        let client = self.client_for_desk();
        let entity = cx.entity().downgrade();
        let tab_id = format!("file:{path}");
        let dir_prefix = format!("file:{}/", path.trim_end_matches('/'));
        cx.spawn(async move |_, cx| {
            let result = if is_dir {
                client.fs.delete_dir(&path).await
            } else {
                client.fs.delete_file(&path).await
            };
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if let Err(err) = result {
                            this.set_error(format!("Couldn't delete: {err}"), cx);
                            return;
                        }
                        // Close any open tab on the deleted file: otherwise it
                        // shows a stale buffer for a path that no longer exists.
                        let doomed = |id: &str| {
                            if is_dir {
                                id.starts_with(&dir_prefix)
                            } else {
                                id == tab_id
                            }
                        };
                        let tabs = this
                            .workspace_root
                            .leaves()
                            .iter()
                            .flat_map(|leaf| {
                                leaf.tabs
                                    .iter()
                                    .map(|t| t.id())
                                    .filter(|id| doomed(id))
                                    .map(|id| (leaf.id.clone(), id.to_string()))
                                    .collect::<Vec<_>>()
                            })
                            .collect::<Vec<_>>();
                        for (pane_id, tab_id) in tabs {
                            this.close_tab_and_sync_pane(&pane_id, &tab_id, cx);
                        }
                        // The user is looking at the row that has to go.
                        this.file_tree_fetched_at = None;
                        this.refresh_file_tree(cx);
                    });
                }
            });
        })
        .detach();
    }

    /// A one-button, non-destructive native prompt used for transient feedback
    /// such as a completed download.
    fn show_info_prompt(&self, message: String, detail: String, cx: &mut Context<Self>) {
        let Some(handle) = cx.active_window() else {
            return;
        };
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = window.prompt(
                    gpui::PromptLevel::Info,
                    &message,
                    Some(&detail),
                    &["OK"],
                    cx,
                );
            });
        });
    }
    /// Open the Files tab, expand every ancestor of [path], and select it.
    pub fn reveal_in_file_tree(&mut self, path: String, cx: &mut Context<Self>) {
        self.open_file_tree_tab(cx);
        // The Files tab id is the constant "files" (WorkspaceTabConfig).
        let expanded = self
            .file_tree_expanded
            .entry("files".to_string())
            .or_default();
        let mut current = std::path::PathBuf::from(&path);
        while let Some(parent) = current.parent() {
            let owned = parent.to_path_buf();
            if owned.as_os_str().is_empty() {
                break;
            }
            expanded.insert(owned.to_string_lossy().to_string());
            current = owned;
        }
        self.file_tree_selected_path = Some(path.clone());
        self.file_tree_reveal_path = Some(path);
        self.refresh_file_tree(cx);
        cx.notify();
    }
}
