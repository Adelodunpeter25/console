use super::*;

mod view;

use view::floating_composer_view;

/// Where the new session's checkout comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BranchChoice {
    /// Run directly in the project directory — no worktree.
    #[default]
    Project,
    /// A fresh worktree + branch, auto-named by the server.
    NewWorktree,
    /// An existing branch, worked on in the project folder itself: it is
    /// checked out first (a no-op when it already is). It never creates a
    /// worktree.
    FromBranch(String),
}

impl BranchChoice {
    /// Only "New worktree" provisions a worktree; every other choice runs in
    /// the project folder.
    pub fn creates_worktree(&self) -> bool {
        matches!(self, Self::NewWorktree)
    }

    /// The existing branch to check out in the project folder before the
    /// session starts, if one was picked.
    pub fn checkout_target(&self) -> Option<&str> {
        match self {
            Self::FromBranch(name) => Some(name),
            _ => None,
        }
    }

    /// Label for the footer's branch chip.
    pub fn label(&self) -> String {
        match self {
            Self::Project => "Project branch".to_owned(),
            Self::NewWorktree => "New worktree".to_owned(),
            Self::FromBranch(name) => name.clone(),
        }
    }
}

const PENDING_PASTE_PREFIX: &str = "pending-paste:";

/// A large paste held in the card until launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingPaste {
    pub path: String,
    pub label: String,
    pub text: String,
}

/// Swap each pending paste's placeholder for its upload result: an uploaded
/// paste keeps its label in the prompt and contributes the server path; a
/// failed one has its label replaced by the raw text. Labels are matched in
/// context-file order, which is their order in the prompt. Ported
/// statement-for-statement.
pub fn resolve_pending_pastes(
    prompt: &str,
    context_files: &[String],
    resolved: &[(PendingPaste, Option<String>)],
) -> (String, Vec<String>) {
    let mut prompt = prompt.to_string();
    let mut files = Vec::with_capacity(context_files.len());
    let mut cursor = 0;
    for path in context_files {
        if !path.starts_with(PENDING_PASTE_PREFIX) {
            files.push(path.clone());
            continue;
        }
        let Some((paste, uploaded)) = resolved.iter().find(|(paste, _)| &paste.path == path) else {
            continue;
        };
        let found = prompt[cursor..].find(&paste.label).map(|at| cursor + at);
        match (uploaded, found) {
            (Some(real), Some(at)) => {
                files.push(real.clone());
                cursor = at + paste.label.len();
            }
            (Some(real), None) => files.push(real.clone()),
            (None, Some(at)) => {
                prompt.replace_range(at..at + paste.label.len(), &paste.text);
                cursor = at + paste.text.len();
            }
            (None, None) => {
                prompt.push('\n');
                prompt.push_str(&paste.text);
                cursor = prompt.len();
            }
        }
    }
    (prompt, files)
}

/// Everything the caller needs to create the session the user described.
#[derive(Clone, Default)]
pub struct FloatingSubmit {
    /// The server this chat is created on, picked in the card.
    pub server_id: Option<String>,
    pub prompt: String,
    /// The prompt's inline @-file mentions. The GPUI composer carried
    /// structured `ComposerMention`s out of its custom editor; the zgx field
    /// has no mention registry, so this stays empty until mentions are
    /// rebuilt on the zgx editor.
    pub mentions: Vec<InlineFileMention>,
    /// Staged images, carried onto the new session so the launch doesn't
    /// silently drop a pasted screenshot.
    pub attachments: Vec<ImageAttachment>,
    pub pending_pastes: Vec<PendingPaste>,
    pub project_id: Option<String>,
    pub cwd: Option<String>,
    pub branch: BranchChoice,
    /// The existing branch to cut a "New worktree" launch's branch from.
    pub worktree_base: Option<String>,
    pub model: Option<console_core::SelectedModel>,
    pub thinking_level: Option<console_core::ThinkingLevel>,
    /// How much the agent may do unattended.
    pub approval_mode: console_core::ApprovalMode,
}

/// The caller-state snapshot pushed into the card on open.
pub struct FloatingSnapshot {
    pub server_id: Option<String>,
    pub projects: Rc<[ProjectInfo]>,
    pub selected_project_id: Option<String>,
    pub branches: Rc<[console_core::GitBranchInfo]>,
    pub providers: Rc<[console_core::ProviderCatalogEntry]>,
    pub models_by_provider: Rc<HashMap<String, Vec<console_core::Model>>>,
    pub favorites: Rc<HashSet<String>>,
    pub selected_model: Option<console_core::SelectedModel>,
    pub thinking_level: Option<console_core::ThinkingLevel>,
    pub supported_thinking_levels: Vec<console_core::ThinkingLevel>,
    pub approval_mode: console_core::ApprovalMode,
}

/// The launcher's state, held in signals so the card re-renders as it changes.
/// The GPUI version was deliberately a plain app-state struct; the zgx port
/// keeps the same fields but reactive, so the view can be mounted once.
pub struct FloatingComposerState {
    pub input: ComposerInput,
    open: Signal<bool>,
    submitting: Signal<bool>,
    error: Signal<Option<String>>,
    server_menu_open: Signal<bool>,
    project_menu_open: Signal<bool>,
    branch_menu_open: Signal<bool>,
    worktree_base_menu_open: Signal<bool>,
    model_menu_open: Signal<bool>,
    thinking_menu_open: Signal<bool>,
    pub picker_tab: Signal<PickerTab>,
    /// The server a new chat is created on. Picked here, fixed once sent.
    pub server_id: Signal<Option<String>>,
    pub projects: Signal<Vec<ProjectInfo>>,
    pub selected_project_id: Signal<Option<String>>,
    pub branches: Signal<Vec<console_core::GitBranchInfo>>,
    pub branch: Signal<BranchChoice>,
    pub worktree_base: Signal<Option<String>>,
    pub providers: Signal<Vec<console_core::ProviderCatalogEntry>>,
    pub models_by_provider: Signal<HashMap<String, Vec<console_core::Model>>>,
    pub favorites: Signal<HashSet<String>>,
    pub selected_model: Signal<Option<console_core::SelectedModel>>,
    pub thinking_level: Signal<Option<console_core::ThinkingLevel>>,
    pub supported_thinking_levels: Signal<Vec<console_core::ThinkingLevel>>,
    pub approval_mode: Signal<console_core::ApprovalMode>,
    pub attachments: Signal<Vec<ImageAttachment>>,
    pub pending_pastes: Signal<Vec<PendingPaste>>,
    pub mic_enabled: Signal<bool>,
    pub mic_recording: Signal<bool>,
    pub mic_transcribing: Signal<bool>,
    pub mic_error: Signal<Option<String>>,
    next_paste_id: std::cell::Cell<usize>,
    /// The caller-side hooks the view's callbacks call through.
    pub on_submit: Signal<Option<Rc<dyn Fn(FloatingSubmit)>>>,
    pub on_choose_project: Signal<Option<StringAction>>,
    pub on_no_project: Signal<Option<Action>>,
    pub on_new_project: Signal<Option<Action>>,
    pub on_dismiss: Signal<Option<Action>>,
}

impl FloatingComposerState {
    pub fn new(cx: &mut Context) -> Self {
        Self {
            input: ComposerInput::new(cx),
            open: cx.state(false),
            submitting: cx.state(false),
            error: cx.state(None),
            server_menu_open: cx.state(false),
            project_menu_open: cx.state(false),
            branch_menu_open: cx.state(false),
            worktree_base_menu_open: cx.state(false),
            model_menu_open: cx.state(false),
            thinking_menu_open: cx.state(false),
            picker_tab: cx.state(PickerTab::Favorites),
            server_id: cx.state(None),
            projects: cx.state(Vec::new()),
            selected_project_id: cx.state(None),
            branches: cx.state(Vec::new()),
            branch: cx.state(BranchChoice::default()),
            worktree_base: cx.state(None),
            providers: cx.state(Vec::new()),
            models_by_provider: cx.state(HashMap::new()),
            favorites: cx.state(HashSet::new()),
            selected_model: cx.state(None),
            thinking_level: cx.state(None),
            supported_thinking_levels: cx.state(Vec::new()),
            approval_mode: cx.state(console_core::ApprovalMode::default()),
            attachments: cx.state(Vec::new()),
            pending_pastes: cx.state(Vec::new()),
            mic_enabled: cx.state(false),
            mic_recording: cx.state(false),
            mic_transcribing: cx.state(false),
            mic_error: cx.state(None),
            next_paste_id: std::cell::Cell::new(0),
            on_submit: cx.state(None),
            on_choose_project: cx.state(None),
            on_no_project: cx.state(None),
            on_new_project: cx.state(None),
            on_dismiss: cx.state(None),
        }
    }

    /// Collapse a large paste into a chip and hold its text for upload at
    /// launch. The zgx field has no mention registry, so the chip is tracked
    /// by the pending paste alone.
    pub fn stage_pending_paste(&self, text: String) {
        let lines = text.split('\n').count() - usize::from(text.ends_with('\n'));
        let label = format!("pasted {} lines", thousands(lines));
        let next = self.next_paste_id.get() + 1;
        self.next_paste_id.set(next);
        let mut pastes = self.pending_pastes.get();
        pastes.push(PendingPaste {
            path: format!("{PENDING_PASTE_PREFIX}{next}"),
            label,
            text,
        });
        self.pending_pastes.set(pastes);
    }

    /// Push a caller-state snapshot in and show the card.
    pub fn show(&self, snapshot: FloatingSnapshot) {
        let FloatingSnapshot {
            server_id,
            projects,
            selected_project_id,
            branches,
            providers,
            models_by_provider,
            favorites,
            selected_model,
            thinking_level,
            supported_thinking_levels,
            approval_mode,
        } = snapshot;
        self.server_id.set(server_id);
        self.projects.set(projects.to_vec());
        self.selected_project_id.set(selected_project_id);
        self.branches.set(branches.to_vec());
        self.providers.set(providers.to_vec());
        self.models_by_provider.set((*models_by_provider).clone());
        self.favorites.set((*favorites).clone());
        self.selected_model.set(selected_model);
        self.set_thinking_context(thinking_level, supported_thinking_levels);
        self.approval_mode.set(approval_mode);
        // An existing-branch base is a per-launch decision, not a sticky
        // preference.
        self.branch.set(BranchChoice::default());
        self.worktree_base.set(None);
        self.submitting.set(false);
        self.error.set(None);
        self.attachments.set(Vec::new());
        self.pending_pastes.set(Vec::new());
        self.open.set(true);
        self.input.clear();
    }

    /// Close the card.
    pub fn hide(&self) {
        self.open.set(false);
        self.submitting.set(false);
        self.error.set(None);
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Re-seed the thinking controls when the chosen model changes. A level
    /// the new model doesn't support falls back to its first one.
    pub fn set_thinking_context(
        &self,
        level: Option<console_core::ThinkingLevel>,
        supported: Vec<console_core::ThinkingLevel>,
    ) {
        self.thinking_level.set(match level {
            Some(current) if supported.contains(&current) => Some(current),
            _ => supported.first().copied(),
        });
        self.supported_thinking_levels.set(supported);
    }

    /// Enter, or the Create button. Requires a project and a non-empty prompt.
    pub fn submit(&self) -> Option<FloatingSubmit> {
        if !self.open.get() || self.submitting.get() {
            return None;
        }
        let text = self.input.content();
        if text.trim().is_empty() {
            return None;
        }
        let project_id = self.selected_project_id.get();
        let projects = self.projects.get();
        let cwd = project_id.as_ref().and_then(|id| {
            projects
                .iter()
                .find(|p| &p.id == id)
                .map(|p| p.path.clone())
        });
        let submit = FloatingSubmit {
            server_id: self.server_id.get(),
            prompt: text,
            mentions: Vec::new(),
            attachments: self.attachments.get(),
            pending_pastes: self.pending_pastes.get(),
            project_id,
            cwd,
            branch: self.branch.get(),
            worktree_base: self.worktree_base.get(),
            model: self.selected_model.get(),
            thinking_level: self.thinking_level.get(),
            approval_mode: self.approval_mode.get(),
        };
        self.submitting.set(true);
        self.error.set(None);
        Some(submit)
    }

    /// Show an error inside the card; it stays open so the prompt isn't lost.
    pub fn set_error(&self, error: Option<String>) {
        self.error.set(error);
        self.submitting.set(false);
    }

    /// A different server: its project list replaces the old one and the
    /// project resets to the new server's first.
    pub fn choose_server(&self, id: String, projects: Vec<ProjectInfo>) {
        self.selected_project_id
            .set(projects.first().map(|p| p.id.clone()));
        self.server_id.set(Some(id));
        self.projects.set(projects);
        self.branches.set(Vec::new());
    }

    pub fn choose_project(&self, id: String) {
        self.selected_project_id.set(Some(id));
        if matches!(self.branch.get(), BranchChoice::FromBranch(_)) {
            self.branch.set(BranchChoice::default());
        }
        self.worktree_base.set(None);
    }

    pub fn choose_no_project(&self) {
        self.selected_project_id.set(None);
        self.branches.set(Vec::new());
        self.branch.set(BranchChoice::default());
        self.worktree_base.set(None);
    }

    /// Hand the card a freshly fetched branch list, for after a project
    /// switch. The chosen base may not exist in the new project.
    pub fn set_branches(&self, branches: Vec<console_core::GitBranchInfo>) {
        if let BranchChoice::FromBranch(name) = &self.branch.get()
            && !branches.iter().any(|b| &b.name == name)
        {
            self.branch.set(BranchChoice::default());
        }
        if let Some(base) = &self.worktree_base.get()
            && !branches.iter().any(|b| &b.name == base)
        {
            self.worktree_base.set(None);
        }
        self.branches.set(branches);
    }

    pub fn view(&self) -> View {
        floating_composer_view(self)
    }
}
