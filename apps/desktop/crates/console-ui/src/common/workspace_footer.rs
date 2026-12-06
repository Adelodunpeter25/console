//! The bottom strip under the composer: project and branch selectors, plus usage meter.
//!
//! Mirrors Waku's `render_workspace_footer`: a slim row of chips below the
//! composer card. The project chip lists the backend's known projects plus
//! "New project…" (native folder picker) and "No project"; the branch chip
//! lists the selected project's Git branches and marks the checked-out one.
//! The usage meter shows the active provider's quota status.
//! The parent owns all backend calls — this component only paints state and
//! forwards callbacks.

use std::rc::Rc;

use console_core::{ContextSnapshot, GitBranchInfo, GithubRepo, ProjectInfo, UsageReport};
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px,
};

use crate::primitives::{
    ContextMenuHandle, IconName, MenuAlign, MenuChip, dropdown_menu, dropdown_menu_with_min_width,
};
use crate::theme::Theme;

use super::github_menu::github_menu_section;
use super::picker_menus::{ProjectMenuExtras, branch_menu_section, project_menu_section};

#[derive(IntoElement)]
pub struct WorkspaceFooter {
    projects: Rc<[ProjectInfo]>,
    selected_project_id: Option<String>,
    branches: Rc<[GitBranchInfo]>,
    branch_loaded: bool,
    is_git_repository: bool,
    branch_pending: bool,
    project_locked: bool,
    /// Repositories from the connected GitHub account for the menu's GitHub
    /// section. None until the first fetch; `github_repos_error` then says
    /// why (None error + None repos means not connected).
    github_repos: Option<Rc<[GithubRepo]>>,
    github_repos_loading: bool,
    github_repos_error: Option<String>,
    /// The repo a GitHub tap is cloning right now, if any. Shown on the
    /// project chip ("Cloning <name>…") because the menu itself closes on
    /// tap — without this, a long clone looks like nothing happened.
    repo_cloning: Option<String>,
    project_menu: ContextMenuHandle,
    branch_menu: ContextMenuHandle,
    usage_menu: ContextMenuHandle,
    usage_report: Option<UsageReport>,
    usage_loading: bool,
    context_snapshot: Option<ContextSnapshot>,
    on_select_project: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_new_project: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_no_project: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_open_github_repo: Rc<dyn Fn(GithubRepo, &mut Window, &mut App) + 'static>,
    on_refresh_github_repos: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_connect_github: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    on_select_branch: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_new_worktree: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
}

impl WorkspaceFooter {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        projects: Rc<[ProjectInfo]>,
        selected_project_id: Option<String>,
        branches: Rc<[GitBranchInfo]>,
        branch_loaded: bool,
        is_git_repository: bool,
        branch_pending: bool,
        project_menu: ContextMenuHandle,
        branch_menu: ContextMenuHandle,
        usage_menu: ContextMenuHandle,
        usage_report: Option<UsageReport>,
        usage_loading: bool,
        context_snapshot: Option<ContextSnapshot>,
        on_select_project: impl Fn(String, &mut Window, &mut App) + 'static,
        on_new_project: impl Fn(&mut Window, &mut App) + 'static,
        on_no_project: impl Fn(&mut Window, &mut App) + 'static,
        on_open_github_repo: impl Fn(GithubRepo, &mut Window, &mut App) + 'static,
        on_refresh_github_repos: impl Fn(&mut Window, &mut App) + 'static,
        on_connect_github: impl Fn(&mut Window, &mut App) + 'static,
        on_select_branch: impl Fn(String, &mut Window, &mut App) + 'static,
        on_new_worktree: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            projects,
            selected_project_id,
            branches,
            branch_loaded,
            is_git_repository,
            branch_pending,
            project_locked: false,
            github_repos: None,
            github_repos_loading: false,
            github_repos_error: None,
            repo_cloning: None,
            project_menu,
            branch_menu,
            usage_menu,
            usage_report,
            usage_loading,
            context_snapshot,
            on_select_project: Rc::new(on_select_project),
            on_new_project: Rc::new(on_new_project),
            on_no_project: Rc::new(on_no_project),
            on_open_github_repo: Rc::new(on_open_github_repo),
            on_refresh_github_repos: Rc::new(on_refresh_github_repos),
            on_connect_github: Rc::new(on_connect_github),
            on_select_branch: Rc::new(on_select_branch),
            on_new_worktree: Rc::new(on_new_worktree),
        }
    }

    /// Lock the project picker — the session already has messages so the
    /// working directory can no longer change. Shows a lock icon and disables
    /// the chip.
    pub fn project_locked(mut self, locked: bool) -> Self {
        self.project_locked = locked;
        self
    }

    /// Supply the GitHub section's data: the connected account's repos, plus
    /// loading and error flags. Without this the menu simply has no GitHub
    /// section.
    pub fn github_section(
        mut self,
        repos: Option<Rc<[GithubRepo]>>,
        loading: bool,
        error: Option<String>,
    ) -> Self {
        self.github_repos = repos;
        self.github_repos_loading = loading;
        self.github_repos_error = error;
        self
    }

    /// The repo a GitHub tap is cloning right now, if any.
    pub fn repo_cloning(mut self, name: Option<String>) -> Self {
        self.repo_cloning = name;
        self
    }
}

impl RenderOnce for WorkspaceFooter {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let selected_project = self
            .selected_project_id
            .as_deref()
            .and_then(|id| self.projects.iter().find(|project| project.id == id));
        let project_label = if let Some(name) = &self.repo_cloning {
            // The menu closes on tap, so this chip is the only place the
            // running clone is visible.
            format!("Cloning {name}…")
        } else {
            selected_project
                .map(|project| project.name.clone())
                .unwrap_or_else(|| "No project".to_owned())
        };
        let current_branch = self
            .branches
            .iter()
            .find(|branch| branch.current)
            .map(|branch| branch.name.clone());

        let on_select_project = self.on_select_project.clone();
        let on_new_project = self.on_new_project.clone();
        let on_no_project = self.on_no_project.clone();
        let project_locked = self.project_locked;
        let project_selector = {
            let projects = self.projects.clone();
            let selected_id = self.selected_project_id.clone();
            let on_select_project = on_select_project.clone();
            let on_new_project = on_new_project.clone();
            let on_no_project = on_no_project.clone();
            let project_chip = MenuChip::new("workspace-project")
                .icon(
                    if project_locked {
                        IconName::Lock
                    } else {
                        IconName::Folder
                    }
                    .path(),
                    theme.text_tertiary,
                )
                .label(project_label)
                .caret(false)
                .disabled(project_locked)
                .selected(!project_locked && self.project_menu.is_open())
                .max_w(px(190.0));
            if project_locked {
                project_chip.into_any_element()
            } else {
                dropdown_menu_with_min_width(
                    project_chip,
                    "workspace-project-menu",
                    &self.project_menu,
                    MenuAlign::AboveLeft,
                    px(260.0),
                    move |_| {
                        let mut items = project_menu_section(
                            projects.clone(),
                            selected_id.clone(),
                            false,
                            &on_select_project,
                            Some(&ProjectMenuExtras {
                                on_new_project: on_new_project.clone(),
                                on_no_project: on_no_project.clone(),
                                none_selected: selected_id.is_none(),
                            }),
                        );
                        let github_repos = self.github_repos.clone();
                        let github_repos_loading = self.github_repos_loading;
                        let github_repos_error = self.github_repos_error.clone();
                        let on_open_github_repo = self.on_open_github_repo.clone();
                        let on_refresh_github_repos = self.on_refresh_github_repos.clone();
                        let on_connect_github = self.on_connect_github.clone();
                        items.extend(github_menu_section(
                            github_repos,
                            github_repos_loading,
                            github_repos_error.is_some(),
                            &on_open_github_repo,
                            &on_refresh_github_repos,
                            &on_connect_github,
                        ));
                        items
                    },
                )
            }
        };

        // The branch chip is a plain label until there is a project to read a
        // repository from — opening a picker with nothing to pick is noise.
        let branch_enabled = selected_project.is_some()
            && self.branch_loaded
            && self.is_git_repository
            && !self.branch_pending
            && !self.branches.is_empty();
        let branch_label = if self.branch_pending {
            "Switching…".to_owned()
        } else if selected_project.is_none() {
            "No branch".to_owned()
        } else if !self.branch_loaded {
            "Loading…".to_owned()
        } else if !self.is_git_repository {
            "No Git repository".to_owned()
        } else if self.branches.is_empty() || current_branch.is_none() {
            "No branch".to_owned()
        } else {
            current_branch.unwrap_or_default()
        };
        let branch_trigger = MenuChip::new("workspace-branch")
            .icon(IconName::GitBranch.path(), theme.text_tertiary)
            .label(branch_label)
            .caret(false)
            .disabled(!branch_enabled)
            .selected(branch_enabled && self.branch_menu.is_open())
            .max_w(px(200.0));
        let branch_selector = if branch_enabled {
            let branches = self.branches.clone();
            let on_select_branch = self.on_select_branch.clone();
            let on_new_worktree = self.on_new_worktree.clone();
            dropdown_menu(
                branch_trigger,
                "workspace-branch-menu",
                &self.branch_menu,
                MenuAlign::AboveLeft,
                move |_| {
                    let is_current: Rc<dyn Fn(&GitBranchInfo) -> bool> =
                        Rc::new(|branch: &GitBranchInfo| branch.current);
                    // New worktree spawns a session rooted in a fresh worktree
                    // (server auto-names the branch) and opens it — it never
                    // re-roots the current session.
                    branch_menu_section(
                        branches.clone(),
                        &is_current,
                        &on_select_branch,
                        false,
                        &[],
                        Some((&on_new_worktree, "New worktree…")),
                    )
                },
            )
        } else {
            branch_trigger.into_any_element()
        };

        let usage_meter = crate::common::UsageMeter::new(
            self.usage_report,
            self.context_snapshot,
            self.usage_menu,
            self.usage_loading,
        );

        div()
            .id("workspace-footer")
            .w_full()
            .px(px(20.0))
            .pt(px(4.0))
            .pb(px(8.0))
            .bg(theme.composer)
            .child(
                div()
                    .w_full()
                    .max_w(px(768.0))
                    .mx_auto()
                    .h(px(28.0))
                    .pl(px(10.0))
                    .pr(px(10.0))
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .child(project_selector)
                    .child(branch_selector)
                    .child(div().flex_1())
                    .child(usage_meter),
            )
    }
}
