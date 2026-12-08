use super::*;

/// The bottom strip under the composer: project and branch selectors, plus
/// usage meter. Mirrors the GPUI `WorkspaceFooter`: a slim row of chips below
/// the composer card. The parent owns all backend calls — this component only
/// paints state and forwards callbacks through the caller-provided actions.
pub struct WorkspaceFooter {
    pub projects: Vec<ProjectInfo>,
    pub selected_project_id: Option<String>,
    pub branches: Vec<console_core::GitBranchInfo>,
    pub branch_loaded: bool,
    pub is_git_repository: bool,
    pub branch_pending: bool,
    pub project_locked: bool,
    pub github_repos: Option<Vec<GithubRepo>>,
    pub github_repos_loading: bool,
    pub github_repos_error: Option<String>,
    pub repo_cloning: Option<String>,
    pub project_menu_open: Signal<bool>,
    pub branch_menu_open: Signal<bool>,
    pub usage_report: Option<UsageReport>,
    pub usage_loading: bool,
    pub context_snapshot: Option<ContextSnapshot>,
    pub usage_open: Signal<bool>,
    pub on_select_project: StringAction,
    pub on_new_project: Action,
    pub on_no_project: Action,
    pub on_open_github_repo: Rc<dyn Fn(GithubRepo)>,
    pub on_refresh_github_repos: Action,
    pub on_connect_github: Action,
    pub on_select_branch: StringAction,
    pub on_new_worktree: Action,
}

impl WorkspaceFooter {
    pub fn view(&self) -> View {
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
        let project_trigger = row()
            .id("workspace-project-chip")
            .h(28.)
            .px(10.)
            .rounded(7.)
            .gap(6.)
            .items_center()
            .when(!self.project_locked && self.project_menu_open.get(), |v| {
                v.bg(token("console.overlay_strong"))
            })
            .hover(|v| v.bg(token("console.overlay")))
            .text_size(11.)
            .text_color(token("console.text_secondary"))
            .child(app_icon(
                if self.project_locked {
                    IconName::Lock
                } else {
                    IconName::Folder
                },
                12.,
            ))
            .child(text(project_label).truncate().max_w(190.));

        let project_control: View = if self.project_locked {
            project_trigger
        } else {
            let mut rows = project_menu_section(
                &self.projects,
                self.selected_project_id.clone(),
                false,
                &self.on_select_project.clone(),
                Some(&ProjectMenuExtras {
                    on_new_project: self.on_new_project.clone(),
                    on_no_project: self.on_no_project.clone(),
                    none_selected: self.selected_project_id.is_none(),
                }),
            );
            rows.extend(github_menu_section(
                self.github_repos.clone(),
                self.github_repos_loading,
                self.github_repos_error.is_some(),
                {
                    let on_open = self.on_open_github_repo.clone();
                    move |repo| on_open(repo)
                },
                self.on_refresh_github_repos.clone(),
                self.on_connect_github.clone(),
            ));
            popover(
                "workspace-project-menu",
                self.project_menu_open.clone(),
                project_trigger,
            )
            .child(menu_rows(rows))
        };

        // The branch chip is a plain label until there is a project to read a
        // repository from — opening a picker with nothing to pick is noise.
        let current_branch = self
            .branches
            .iter()
            .find(|branch| branch.current)
            .map(|branch| branch.name.clone());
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
        let branch_trigger = row()
            .id("workspace-branch-chip")
            .h(28.)
            .px(10.)
            .rounded(7.)
            .gap(6.)
            .items_center()
            .when(branch_enabled && self.branch_menu_open.get(), |v| {
                v.bg(token("console.overlay_strong"))
            })
            .hover(|v| v.bg(token("console.overlay")))
            .text_size(11.)
            .text_color(token("console.text_secondary"))
            .child(app_icon(IconName::GitBranch, 12.))
            .child(text(branch_label).truncate().max_w(200.));
        let branch_control: View = if branch_enabled {
            let branches = self.branches.clone();
            let on_select_branch = self.on_select_branch.clone();
            let on_new_worktree = self.on_new_worktree.clone();
            let menu_open = self.branch_menu_open.clone();
            let menu_open2 = self.branch_menu_open.clone();
            let on_pick: StringAction = Rc::new(move |name| {
                menu_open.set(false);
                on_select_branch(name);
            });
            let rows = branch_menu_section(
                &branches,
                |branch: &console_core::GitBranchInfo| branch.current,
                &on_pick,
                false,
                &[],
                Some((
                    Rc::new(move || {
                        menu_open2.set(false);
                        on_new_worktree();
                    }),
                    "New worktree…",
                )),
            );
            popover(
                "workspace-branch-menu",
                self.branch_menu_open.clone(),
                branch_trigger,
            )
            .child(menu_rows(rows))
        } else {
            branch_trigger
        };

        let usage_meter = UsageMeter {
            usage_report: self.usage_report.clone(),
            context_snapshot: self.context_snapshot.clone(),
            open: self.usage_open.clone(),
            is_loading: self.usage_loading,
        };

        row()
            .id("workspace-footer")
            .w_full()
            .px(20.)
            .pt(4.)
            .pb(8.)
            .bg(token("console.composer"))
            .child(
                row()
                    .w_full()
                    .max_w(768.)
                    .h(28.)
                    .pl(10.)
                    .pr(10.)
                    .items_center()
                    .gap(2.)
                    .text_size(11.)
                    .child(project_control)
                    .child(branch_control)
                    .child(div().grow())
                    .child(usage_meter.view()),
            )
    }
}
