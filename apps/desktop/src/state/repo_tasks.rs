//! Repo-task state: the GitHub section of the project pickers.
//!
//! One file for everything a repo tap does — list the connected account's
//! repositories, clone one (or reuse an existing project), and hand the
//! result to the surface that asked. The token itself is managed elsewhere
//! (state/github.rs); this file only consumes its "connected" state.
//!
//! Two surfaces share it and differ in one step:
//! - The docked footer's project menu opens the fresh session immediately
//!   (`open_repo_task` → `adopt_repo_task`) — there is no prompt typed yet.
//! - The floating composer card (`floating_clone_repo`) only selects the
//!   cloned project for its submit, so the prompt the user is typing stays
//!   in the card and becomes the session's first run.
//!
//! While a clone runs, `repo_task_cloning` holds its status line: the footer
//! chip and the floating card show it, and further repo taps wait instead of
//! firing a duplicate clone.

use gpui::Context;

use super::ConsoleDesktopApp;
use console_core::{GithubRepo, JobProgress};

/// The line shown while a clone runs. Git reports a percentage per phase, so
/// the phase goes with it: it reaches 100 more than once.
fn clone_status(name: &str, progress: Option<&JobProgress>) -> String {
    match progress {
        Some(JobProgress {
            percent: Some(percent),
            message,
        }) if !message.is_empty() => format!("Cloning {name}… {message} {percent}%"),
        _ => format!("Cloning {name}…"),
    }
}

// Must match the server's picker page size.
const GITHUB_PAGE_SIZE: usize = 30;

impl ConsoleDesktopApp {
    /// Fetch the connected account's repositories for the pickers' GitHub
    /// section — but only if no fetch has completed for the active server
    /// yet. The project menus call this on open, which is what puts the list
    /// in the menu after a token was connected on another device (a plain
    /// boot never ran `refresh_settings`, so nothing else would fetch).
    pub fn ensure_github_repos(&mut self, cx: &mut Context<Self>) {
        if self.github_repos_loaded || self.github_repos_loading {
            return;
        }
        self.refresh_github_repos(cx);
    }

    /// Fetch the connected account's repositories for the pickers' GitHub
    /// section, a page at a time so the menus fill in as they arrive. A
    /// failure is kept in `github_repos_error` so the menus can distinguish
    /// "no repos" from "could not load".
    pub fn refresh_github_repos(&mut self, cx: &mut Context<Self>) {
        if self.github_repos_loading {
            return;
        }
        self.github_repos_loading = true;
        self.github_repos_error = None;
        self.github_repos_generation += 1;
        let generation = self.github_repos_generation;
        cx.notify();

        let client = self.client_for_selected_server();
        cx.spawn(async move |entity, cx| {
            let mut repos: Vec<GithubRepo> = Vec::new();
            for page in 1.. {
                let result = client.projects.list_github_repos(page).await;
                let mut more = false;
                if let Ok(batch) = &result {
                    let before = repos.len();
                    for repo in batch {
                        if !repos.iter().any(|r| r.full_name == repo.full_name) {
                            repos.push(repo.clone());
                        }
                    }
                    // A server that predates paging repeats the same list.
                    more = batch.len() == GITHUB_PAGE_SIZE && repos.len() > before;
                }
                let current = cx.update(|cx| {
                    let Some(app) = entity.upgrade() else {
                        return false;
                    };
                    app.update(cx, |this, cx| {
                        if this.github_repos_generation != generation {
                            return false;
                        }
                        this.apply_github_repos(result.map(|_| repos.clone()), cx);
                        true
                    })
                });
                if !more || !current {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_github_repos(
        &mut self,
        result: anyhow::Result<Vec<GithubRepo>>,
        cx: &mut Context<Self>,
    ) {
        self.github_repos_loading = false;
        self.github_repos_loaded = true;
        // An open floating composer paints its own copy of this list — keep
        // it in step.
        let mirror = self.floating_composer.open;
        match result {
            Ok(repos) => {
                self.github_repos = Some(std::rc::Rc::from(repos));
                self.github_repos_error = None;
            }
            // Not-connected is a state, not a failure: the menus show their
            // own "connect" row for it, not an error line.
            Err(error) if console_core::is_github_not_connected(&error) => {
                self.github_repos = None;
                self.github_repos_error = None;
                self.clear_github_status(cx);
            }
            Err(error) => {
                log::warn!("github repo list error: {error}");
                self.github_repos_error = Some(error.to_string());
            }
        }
        if mirror {
            self.floating_composer.github_repos = self.github_repos.clone();
            self.floating_composer.github_repos_loading = false;
            self.floating_composer.github_repos_error = self.github_repos_error.clone();
        }
        cx.notify();
    }

    /// The footer's one-tap action: clone (or reuse) the repo and open the
    /// fresh session. The server owns the destination; see
    /// `POST /api/sessions/from-repo`.
    pub fn open_repo_task(&mut self, repo: GithubRepo, cx: &mut Context<Self>) {
        if self.repo_task_cloning.is_some() {
            return;
        }
        let name = repo.name.clone();
        self.repo_task_cloning = Some(clone_status(&name, None));
        self.github_repos_error = None;
        cx.notify();

        let client = self.client_for_selected_server();
        let url = repo.clone_target();
        cx.spawn(async move |entity, cx| {
            let result = client
                .projects
                .create_session_from_repo(&url, None, |progress| {
                    if let Some(app) = entity.upgrade() {
                        let _ = cx.update(|cx| {
                            app.update(cx, |this, cx| {
                                this.repo_task_cloning = Some(clone_status(&name, Some(&progress)));
                                cx.notify();
                            });
                        });
                    }
                })
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.repo_task_cloning = None;
                        match result {
                            Ok(task) => this.adopt_repo_task(task, cx),
                            Err(error) if console_core::is_github_not_connected(&error) => {
                                this.clear_github_status(cx);
                                this.github_repos = None;
                                this.open_github_settings(cx);
                            }
                            Err(error) => {
                                this.github_repos_error = Some(error.to_string());
                                cx.notify();
                            }
                        }
                    });
                }
            });
        })
        .detach();
    }

    /// The floating composer's action: clone the repo and select the
    /// resulting project for the card's submit. No session is opened here —
    /// the card creates the session on submit, so the prompt the user is
    /// typing survives the tap.
    pub fn floating_clone_repo(&mut self, repo: GithubRepo, cx: &mut Context<Self>) {
        if self.repo_task_cloning.is_some() {
            return;
        }
        let name = repo.name.clone();
        self.repo_task_cloning = Some(clone_status(&name, None));
        self.floating_composer.error = None;
        cx.notify();

        let client = self.client_for_selected_server();
        let url = repo.clone_target();
        cx.spawn(async move |entity, cx| {
            let result = client
                .projects
                .clone_project(&url, "", None, |progress| {
                    if let Some(app) = entity.upgrade() {
                        let _ = cx.update(|cx| {
                            app.update(cx, |this, cx| {
                                this.repo_task_cloning = Some(clone_status(&name, Some(&progress)));
                                cx.notify();
                            });
                        });
                    }
                })
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.repo_task_cloning = None;
                        match result {
                            Ok(project) => {
                                if !this.projects_iter().any(|p| p.id == project.id) {
                                    match this.add_project_server_id() {
                                        Some(id) => {
                                            this.add_project_to_server(&id, project.clone())
                                        }
                                        None => {
                                            if let Some(id) = this.starting_server_id() {
                                                this.add_project_to_server(&id, project.clone());
                                            }
                                        }
                                    }
                                }
                                // The card paints its own copy of the list.
                                if !this
                                    .floating_composer
                                    .projects
                                    .iter()
                                    .any(|p| p.id == project.id)
                                {
                                    super::types::rc_slice_edit(
                                        &mut this.floating_composer.projects,
                                        |v| v.push(project.clone()),
                                    );
                                }
                                this.floating_project_changed(project.id, cx);
                            }
                            Err(error) if console_core::is_github_not_connected(&error) => {
                                this.clear_github_status(cx);
                                this.github_repos = None;
                                this.open_github_settings(cx);
                            }
                            Err(error) => {
                                this.floating_composer.error = Some(error.to_string());
                                cx.notify();
                            }
                        }
                    });
                }
            });
        })
        .detach();
    }

    /// Mirror a repo task's results into local state and open the fresh
    /// session. The server registered the project and created the session;
    /// this only mirrors them, then `select_and_open_session` handles the
    /// workspace switch (it reads the session's project).
    pub fn adopt_repo_task(&mut self, task: console_core::types::RepoTask, cx: &mut Context<Self>) {
        let server = self.starting_server_id();
        if !self.projects_iter().any(|p| p.id == task.project.id) {
            match server.as_deref() {
                Some(id) => self.add_project_to_server(id, task.project.clone()),
                None => {
                    if let Some(id) = self.starting_server_id() {
                        self.add_project_to_server(&id, task.project.clone());
                    }
                }
            }
        }
        if !self.sessions_iter().any(|s| s.id == task.session.id) {
            self.add_session_to_server(server.as_deref(), task.session.clone());
        }
        crate::window::broadcast_settings_refresh(cx);
        self.select_and_open_session(task.session.id, cx);
    }

    /// Open Settings on the Providers tab, where the GitHub token lives.
    /// Runs on the main window even when called from a pane menu, mirroring
    /// the New-project dialog's handoff.
    pub(crate) fn open_github_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(main_handle) = self.main_window_handle {
            let app_entity = cx.entity();
            cx.defer(move |cx| {
                let _ = main_handle.update(cx, |_root, main_window, cx| {
                    main_window.activate_window();
                    app_entity.update(cx, |this, cx| {
                        this.open_settings_tab(
                            console_ui::settings::SettingsTab::Providers,
                            main_window,
                            cx,
                        );
                    });
                });
            });
        }
    }
}
