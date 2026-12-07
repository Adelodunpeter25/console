//! Composer state: autocomplete, run execution, and floating launcher.

use std::collections::{HashMap, HashSet};

use console_core::{
    AgentMessage, ApprovalMode, AskQuestionRequest, BrowserElementAnnotation, FileSearchResult,
    GitBranchInfo, GithubRepo, ImageAttachment, Model, ProjectInfo, ProviderCatalogEntry,
    QueuedPrompt, RunPromptDto, SelectedModel, SessionListItem, SlashCommandInfo, ThinkingLevel,
};

pub const FLOATING_AUTOCOMPLETE_KEY: &str = "__floating_composer__";
pub const FLOATING_KEY: &str = "__floating__";
const MAX_AUTOCOMPLETE_ITEMS: usize = 80;
pub const STREAM_RENDER_INTERVAL_MS: u64 = 33;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TriggerKind {
    Command,
    File,
    Chat,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Trigger {
    pub kind: TriggerKind,
    pub range: std::ops::Range<usize>,
    pub query: String,
}

#[derive(Clone, Debug)]
pub enum Suggestion {
    Command(SlashCommandInfo),
    File(FileSearchResult),
    Chat(Box<SessionListItem>),
}

impl Suggestion {
    pub fn insert_text(&self) -> String {
        match self {
            Self::Command(command) => format!("/{} ", command.name),
            Self::File(file) => {
                let path = if file.relative_path.is_empty() {
                    file.absolute_path.rsplit('/').next().unwrap_or("")
                } else {
                    &file.relative_path
                };
                let mut path = path.to_owned();
                if file.is_dir && !path.ends_with('/') {
                    path.push('/');
                }
                format!("{path} ")
            }
            Self::Chat(session) => {
                let slug = slugify_chat_title(&session.title);
                let slug = if slug.is_empty() { &session.id } else { &slug };
                format!("${slug} ")
            }
        }
    }
}

pub fn slugify_chat_title(title: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for character in title.to_lowercase().chars() {
        if character.is_alphanumeric() {
            out.push(character);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_owned()
}

pub fn detect_trigger(value: &str, cursor: usize) -> Option<Trigger> {
    let cursor = cursor.min(value.len());
    if !value.is_char_boundary(cursor) {
        return None;
    }
    let before = &value[..cursor];
    if let Some(slash) = before.char_indices().rev().find_map(|(at, character)| {
        (character == '/'
            && (at == 0
                || before[..at]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace)))
        .then_some(at)
    }) {
        let query = &value[slash + 1..cursor];
        if query.chars().all(valid_command_character) {
            return Some(Trigger {
                kind: TriggerKind::Command,
                range: slash..cursor,
                query: query.to_owned(),
            });
        }
    }
    if let Some(dollar) = before
        .char_indices()
        .rev()
        .find_map(|(at, character)| (character == '$').then_some(at))
    {
        let previous = before[..dollar].chars().next_back();
        let query = &value[dollar + 1..cursor];
        let boundary = previous.is_none()
            || previous.is_some_and(|c| c.is_whitespace() || "([{<\"'".contains(c));
        if boundary
            && query.chars().all(valid_ref_character)
            && !(query.chars().all(|c| c.is_ascii_digit()) && !query.is_empty())
        {
            return Some(Trigger {
                kind: TriggerKind::Chat,
                range: dollar..cursor,
                query: query.to_owned(),
            });
        }
    }
    let at = before
        .char_indices()
        .rev()
        .find_map(|(index, character)| (character == '@').then_some(index))?;
    let previous = before[..at].chars().next_back();
    let query = &value[at + 1..cursor];
    if (previous.is_none() || previous.is_some_and(char::is_whitespace))
        && query.chars().all(valid_file_character)
    {
        return Some(Trigger {
            kind: TriggerKind::File,
            range: at..cursor,
            query: query.to_owned(),
        });
    }
    None
}

fn valid_command_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | ':')
}

fn valid_ref_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
}

fn valid_file_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.' | '/')
}

pub fn filter_suggestions(
    commands: &[SlashCommandInfo],
    files: &[FileSearchResult],
    chats: &[SessionListItem],
    trigger: &Trigger,
) -> Vec<Suggestion> {
    let query = trigger.query.to_ascii_lowercase();
    match trigger.kind {
        TriggerKind::Command => {
            let mut out = Vec::with_capacity(MAX_AUTOCOMPLETE_ITEMS.min(commands.len()));
            for command in commands {
                if query.is_empty()
                    || command.name.to_ascii_lowercase().starts_with(&query)
                    || command.description.to_ascii_lowercase().contains(&query)
                {
                    out.push(Suggestion::Command(command.clone()));
                    if out.len() >= MAX_AUTOCOMPLETE_ITEMS {
                        break;
                    }
                }
            }
            out
        }
        TriggerKind::Chat => {
            let mut scored: Vec<(u8, &SessionListItem)> = Vec::new();
            for session in chats {
                let slug = slugify_chat_title(&session.title);
                let title = session.title.to_lowercase();
                let id = session.id.to_lowercase();
                let score = if query.is_empty() {
                    Some(0)
                } else if slug.starts_with(&query) {
                    Some(3)
                } else if id.starts_with(&query) {
                    Some(2)
                } else if title.starts_with(&query) {
                    Some(1)
                } else if slug.contains(&query) || title.contains(&query) {
                    Some(0)
                } else {
                    None
                };
                if let Some(score) = score {
                    scored.push((score, session));
                    if scored.len() >= MAX_AUTOCOMPLETE_ITEMS {
                        break;
                    }
                }
            }
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
            scored
                .into_iter()
                .map(|(_, session)| Suggestion::Chat(Box::new(session.clone())))
                .collect()
        }
        TriggerKind::File => files
            .iter()
            .filter(|file| {
                query.is_empty() || file.relative_path.to_ascii_lowercase().contains(&query)
            })
            .take(MAX_AUTOCOMPLETE_ITEMS)
            .cloned()
            .map(Suggestion::File)
            .collect(),
    }
}

/// Same-project siblings of the current chat, excluding the chat itself.
pub fn chat_ref_candidates(
    all: &[SessionListItem],
    current_id: Option<&str>,
    scope_project_id: Option<&str>,
) -> Vec<SessionListItem> {
    let Some(current) = current_id.and_then(|id| all.iter().find(|s| s.id == id)) else {
        return match scope_project_id {
            Some(project_id) => all
                .iter()
                .filter(|s| s.project_id.as_deref() == Some(project_id))
                .cloned()
                .collect(),
            None => Vec::new(),
        };
    };
    if let Some(project_id) = current.project_id.as_deref() {
        return all
            .iter()
            .filter(|s| s.project_id.as_deref() == Some(project_id) && s.id != current.id)
            .cloned()
            .collect();
    }
    if current.cwd.is_empty() {
        return Vec::new();
    }
    all.iter()
        .filter(|s| s.cwd == current.cwd && s.id != current.id)
        .cloned()
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct AutocompleteState {
    pub commands: Vec<SlashCommandInfo>,
    command_key: Option<String>,
    command_loading: bool,
    pub files: Vec<FileSearchResult>,
    file_key: Option<String>,
    file_loading: bool,
    pub chats: Vec<SessionListItem>,
    chat_key: Option<String>,
    trigger: Option<Trigger>,
    highlighted: usize,
    dismissed: bool,
}

impl AutocompleteState {
    pub fn trigger(&self) -> Option<&Trigger> {
        self.trigger.as_ref()
    }

    pub fn dismissed(&self) -> bool {
        self.dismissed
    }

    pub fn highlighted(&self) -> usize {
        self.highlighted
    }

    pub fn set_trigger(&mut self, trigger: Option<Trigger>) {
        if self.trigger != trigger {
            self.trigger = trigger;
            self.highlighted = 0;
            self.dismissed = false;
        }
    }

    pub fn chat_key(session_id: Option<&str>, scope_project_id: Option<&str>) -> String {
        format!(
            "{}\0{}",
            session_id.unwrap_or_default(),
            scope_project_id.unwrap_or_default()
        )
    }

    pub fn sync_chats(&mut self, key: String, chats: Vec<SessionListItem>) {
        if self.chat_key.as_deref() != Some(key.as_str()) {
            self.chat_key = Some(key);
            self.chats = chats;
        }
    }

    pub fn command_key(session_id: Option<&str>) -> String {
        session_id.unwrap_or_default().to_owned()
    }

    pub fn begin_commands(&mut self, key: String) {
        self.command_key = Some(key);
        self.commands.clear();
        self.command_loading = true;
    }

    pub fn needs_commands(&self, key: &str) -> bool {
        self.trigger
            .as_ref()
            .is_some_and(|t| t.kind == TriggerKind::Command)
            && self.command_key.as_deref() != Some(key)
    }

    pub fn apply_commands(&mut self, key: &str, rows: Vec<SlashCommandInfo>) {
        if self.command_key.as_deref() == Some(key) {
            self.commands = rows;
            self.command_loading = false;
        }
    }

    pub fn file_key(session_id: Option<&str>, query: &str, project_root: &str) -> String {
        format!(
            "{}\0{query}\0{project_root}",
            session_id.unwrap_or_default()
        )
    }

    pub fn begin_files(&mut self, key: String) {
        self.file_key = Some(key);
        self.files.clear();
        self.file_loading = true;
    }

    pub fn needs_files(&self, key: &str) -> bool {
        self.trigger
            .as_ref()
            .is_some_and(|t| t.kind == TriggerKind::File)
            && self.file_key.as_deref() != Some(key)
    }

    pub fn apply_files(&mut self, key: &str, rows: Vec<FileSearchResult>) {
        if self.file_key.as_deref() == Some(key) {
            self.files = rows;
            self.file_loading = false;
        }
    }

    pub fn items(&self) -> Vec<Suggestion> {
        let Some(trigger) = &self.trigger else {
            return Vec::new();
        };
        filter_suggestions(&self.commands, &self.files, &self.chats, trigger)
    }

    pub fn loading(&self) -> bool {
        match self.trigger.as_ref().map(|trigger| trigger.kind) {
            Some(TriggerKind::Command) => self.command_loading,
            Some(TriggerKind::File) => self.file_loading,
            _ => false,
        }
    }

    pub fn visible_items(&self) -> Vec<Suggestion> {
        if self.dismissed {
            return Vec::new();
        }
        let items = self.items();
        if items.is_empty() && !self.loading() {
            return Vec::new();
        }
        items
    }

    pub fn move_highlight(&mut self, next: bool) {
        if self.dismissed {
            return;
        }
        let items = self.items();
        if items.is_empty() {
            return;
        }
        self.highlighted = if next {
            (self.highlighted + 1) % items.len()
        } else {
            self.highlighted.checked_sub(1).unwrap_or(items.len() - 1)
        };
    }

    pub fn highlighted_item(&self) -> Option<Suggestion> {
        if self.dismissed {
            return None;
        }
        let items = self.items();
        let index = self.highlighted.min(items.len().saturating_sub(1));
        items.into_iter().nth(index)
    }

    pub fn dismiss(&mut self) {
        self.dismissed = true;
    }

    pub fn accept(&mut self) {
        self.trigger = None;
        self.dismissed = false;
        self.highlighted = 0;
    }
}

#[derive(Clone, Debug, Default)]
pub struct ExecutionState {
    pub running_sessions: HashMap<String, i64>,
    session_run_tokens: HashMap<String, u64>,
    pub stream_render_pending: HashSet<String>,
    pub pending_questions: HashMap<String, AskQuestionRequest>,
    pub question_selected: HashMap<String, HashSet<String>>,
    pub attachments: HashMap<String, Vec<ImageAttachment>>,
    pub history_draft_attachments: HashMap<String, Vec<ImageAttachment>>,
    pub agent_notices: HashMap<String, String>,
    pub queued_prompts: HashMap<String, Vec<QueuedPrompt>>,
    pub suggestions: HashMap<String, Vec<String>>,
}

impl ExecutionState {
    pub fn is_session_running(&self, session_id: &str) -> bool {
        self.running_sessions.contains_key(session_id)
    }

    pub fn set_session_running(
        &mut self,
        session_id: &str,
        started_at: Option<i64>,
        sessions: &mut [SessionListItem],
    ) {
        if let Some(at) = started_at {
            self.running_sessions.insert(session_id.to_owned(), at);
            if let Some(session) = sessions.iter_mut().find(|s| s.id == session_id) {
                session.status = "working".to_owned();
            }
        } else {
            self.running_sessions.remove(session_id);
            if let Some(session) = sessions.iter_mut().find(|s| s.id == session_id)
                && session.status == "working"
            {
                session.status = "idle".to_owned();
            }
        }
    }

    pub fn next_run_token(&mut self, session_id: &str) -> u64 {
        let token = self
            .session_run_tokens
            .entry(session_id.to_owned())
            .or_insert(0);
        *token = token.wrapping_add(1);
        *token
    }

    pub fn current_run_token(&self, session_id: &str) -> u64 {
        self.session_run_tokens
            .get(session_id)
            .copied()
            .unwrap_or(0)
    }

    pub fn stream_render_pending(&self, pane_id: &str) -> bool {
        self.stream_render_pending.contains(pane_id)
    }

    pub fn set_stream_render_pending(&mut self, pane_id: &str, pending: bool) {
        if pending {
            self.stream_render_pending.insert(pane_id.to_owned());
        } else {
            self.stream_render_pending.remove(pane_id);
        }
    }

    pub fn set_pending_question(&mut self, session_id: &str, question: Option<AskQuestionRequest>) {
        match question {
            Some(question) => {
                self.pending_questions
                    .insert(session_id.to_owned(), question);
            }
            None => {
                self.pending_questions.remove(session_id);
                self.question_selected.remove(session_id);
            }
        }
    }

    pub fn set_question_selected(&mut self, session_id: &str, selected: HashSet<String>) {
        if selected.is_empty() {
            self.question_selected.remove(session_id);
        } else {
            self.question_selected
                .insert(session_id.to_owned(), selected);
        }
    }

    pub fn question_selected(&self, session_id: &str) -> HashSet<String> {
        self.question_selected
            .get(session_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn attachments(&self, pane_id: &str) -> Vec<ImageAttachment> {
        self.attachments.get(pane_id).cloned().unwrap_or_default()
    }

    pub fn set_attachments(&mut self, pane_id: &str, items: Vec<ImageAttachment>) {
        if items.is_empty() {
            self.attachments.remove(pane_id);
        } else {
            self.attachments.insert(pane_id.to_owned(), items);
        }
    }

    pub fn append_attachments(&mut self, pane_id: &str, mut items: Vec<ImageAttachment>) {
        if !items.is_empty() {
            self.attachments
                .entry(pane_id.to_owned())
                .or_default()
                .append(&mut items);
        }
    }

    pub fn restore_recalled_attachments(
        &mut self,
        pane_id: &str,
        message_attachments: Option<Vec<ImageAttachment>>,
        is_draft: bool,
    ) {
        if is_draft {
            let parked = self
                .history_draft_attachments
                .remove(pane_id)
                .unwrap_or_default();
            self.set_attachments(pane_id, parked);
            return;
        }
        if !self.history_draft_attachments.contains_key(pane_id) {
            self.history_draft_attachments
                .insert(pane_id.to_owned(), self.attachments(pane_id));
        }
        if let Some(attachments) = message_attachments {
            self.set_attachments(pane_id, attachments);
        }
    }

    pub fn set_agent_notice(&mut self, session_id: &str, notice: Option<String>) {
        match notice {
            Some(notice) => {
                self.agent_notices.insert(session_id.to_owned(), notice);
            }
            None => {
                self.agent_notices.remove(session_id);
            }
        }
    }

    pub fn waiting_sessions(&self) -> HashSet<String> {
        self.pending_questions.keys().cloned().collect()
    }

    pub fn queued_prompts(&self, session_id: &str) -> Vec<QueuedPrompt> {
        self.queued_prompts
            .get(session_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn set_queue_from_server(&mut self, session_id: &str, remote: Vec<QueuedPrompt>) {
        let local = self.queued_prompts(session_id);
        let merged = merge_queued_prompts(&local, remote);
        if merged.is_empty() {
            self.queued_prompts.remove(session_id);
        } else {
            self.queued_prompts.insert(session_id.to_owned(), merged);
        }
    }

    pub fn add_queued_prompt(&mut self, session_id: &str, queued: QueuedPrompt) {
        let list = self
            .queued_prompts
            .entry(session_id.to_owned())
            .or_default();
        if let Some(existing) = list.iter_mut().find(|p| p.id == queued.id) {
            *existing = queued;
        } else if let Some(existing) = list
            .iter_mut()
            .find(|p| p.prompt == queued.prompt && p.id.starts_with("queued-"))
        {
            *existing = queued;
        } else {
            list.push(queued);
        }
    }

    pub fn remove_queued_prompt(
        &mut self,
        session_id: &str,
        prompt_id: &str,
    ) -> Option<QueuedPrompt> {
        let removed = self.queued_prompts.get_mut(session_id).and_then(|list| {
            list.iter()
                .position(|p| p.id == prompt_id)
                .map(|at| list.remove(at))
        });
        if self
            .queued_prompts
            .get(session_id)
            .is_some_and(|list| list.is_empty())
        {
            self.queued_prompts.remove(session_id);
        }
        removed
    }

    pub fn set_suggestions(&mut self, session_id: &str, items: Vec<String>) {
        if session_id.is_empty() || items.is_empty() || self.is_session_running(session_id) {
            return;
        }
        self.suggestions.insert(session_id.to_owned(), items);
    }

    pub fn clear_suggestions(&mut self, session_id: &str) {
        self.suggestions.remove(session_id);
    }
}

pub fn merge_queued_prompts(
    local: &[QueuedPrompt],
    remote: Vec<QueuedPrompt>,
) -> Vec<QueuedPrompt> {
    let unconfirmed: Vec<_> = local
        .iter()
        .filter(|p| p.id.starts_with("queued-") && !remote.iter().any(|row| row.prompt == p.prompt))
        .cloned()
        .collect();
    let mut merged = remote;
    merged.extend(unconfirmed);
    merged
}

#[derive(Clone, Debug, Default)]
pub struct PromptStart {
    pub prompt: String,
    pub attachments: Vec<ImageAttachment>,
    pub annotations: Vec<BrowserElementAnnotation>,
    pub context_files: Vec<String>,
    pub model_id: Option<String>,
    pub provider: Option<String>,
    pub approval_mode: Option<String>,
    pub thinking_level: Option<ThinkingLevel>,
    pub keep_draft: bool,
}

impl PromptStart {
    pub fn new(prompt: impl Into<String>) -> Self {
        Self {
            prompt: prompt.into(),
            ..Self::default()
        }
    }

    pub fn suggestion(prompt: impl Into<String>) -> Self {
        Self {
            prompt: prompt.into(),
            keep_draft: true,
            ..Self::default()
        }
    }

    pub fn queued(queued: &QueuedPrompt) -> Self {
        Self {
            prompt: queued.prompt.clone(),
            attachments: console_core::queued_attachments_from_proto(&queued.attachments)
                .unwrap_or_default(),
            annotations: console_core::queued_annotations_from_proto(&queued.annotations)
                .unwrap_or_default(),
            context_files: console_core::queued_strings_from_proto(&queued.context_files)
                .unwrap_or_default(),
            model_id: queued.model_id.clone(),
            provider: queued.provider.clone(),
            approval_mode: queued.approval_mode.clone(),
            thinking_level: console_core::queued_thinking_from_proto(
                queued.thinking_level.as_deref(),
            ),
            keep_draft: true,
        }
    }

    pub fn blank(&self) -> bool {
        self.prompt.trim().is_empty()
    }
}

pub fn run_prompt_dto(start: &PromptStart, default_approval_mode: &str) -> RunPromptDto {
    RunPromptDto {
        prompt: start.prompt.clone(),
        context_files: (!start.context_files.is_empty()).then(|| start.context_files.clone()),
        model_id: start.model_id.clone(),
        provider: start.provider.clone(),
        approval_mode: Some(
            start
                .approval_mode
                .clone()
                .unwrap_or_else(|| default_approval_mode.to_owned()),
        ),
        thinking_level: start.thinking_level,
        attachments: (!start.attachments.is_empty()).then(|| start.attachments.clone()),
        annotations: (!start.annotations.is_empty()).then(|| start.annotations.clone()),
    }
}

pub fn optimistic_user_message(dto: &RunPromptDto, now_secs: i64) -> AgentMessage {
    AgentMessage::User {
        id: None,
        content: dto.prompt.clone(),
        attachments: dto.attachments.clone(),
        context_files: dto.context_files.clone(),
        annotations: dto.annotations.clone(),
        created_at: Some(now_secs),
        approval_mode: dto.approval_mode.clone(),
        source: None,
    }
}

pub fn queued_prompt(
    session_id: &str,
    dto: &RunPromptDto,
    now_micros: i64,
    created_at: impl Into<String>,
) -> QueuedPrompt {
    QueuedPrompt {
        id: format!("queued-{now_micros}"),
        session_id: session_id.to_owned(),
        prompt: dto.prompt.clone(),
        context_files: dto.context_files.clone().unwrap_or_default(),
        model_id: dto.model_id.clone(),
        provider: dto.provider.clone(),
        approval_mode: dto.approval_mode.clone(),
        thinking_level: console_core::queued_thinking_to_proto(dto.thinking_level),
        attachments: console_core::queued_attachments_to_proto(dto.attachments.clone()),
        annotations: console_core::queued_annotations_to_proto(dto.annotations.clone()),
        created_at: created_at.into(),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmitDecision {
    Send,
    Steer,
    Queue,
}

pub fn steer_decision(running: bool, staged: bool) -> SubmitDecision {
    if staged && running {
        SubmitDecision::Steer
    } else if staged {
        SubmitDecision::Send
    } else if running {
        SubmitDecision::Steer
    } else {
        SubmitDecision::Send
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BranchChoice {
    #[default]
    Project,
    NewWorktree,
    FromBranch(String),
}

impl BranchChoice {
    pub fn creates_worktree(&self) -> bool {
        matches!(self, Self::NewWorktree)
    }

    pub fn checkout_target(&self) -> Option<&str> {
        match self {
            Self::FromBranch(name) => Some(name),
            _ => None,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Project => "Project branch".to_owned(),
            Self::NewWorktree => "New worktree".to_owned(),
            Self::FromBranch(name) => name.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingPaste {
    pub path: String,
    pub label: String,
    pub text: String,
}

const PENDING_PASTE_PREFIX: &str = "pending-paste:";

pub fn resolve_pending_pastes(
    prompt: &str,
    context_files: &[String],
    resolved: &[(PendingPaste, Option<String>)],
) -> (String, Vec<String>) {
    let mut prompt = prompt.to_owned();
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

#[derive(Clone, Debug, Default)]
pub struct FloatingDraftChoices {
    pub project_id: String,
    pub branch_mode: String,
    pub branch_name: String,
    pub worktree_base: String,
    pub provider: String,
    pub model_id: String,
    pub thinking_level: String,
    pub approval_mode: String,
    pub server_id: String,
}

impl FloatingDraftChoices {
    pub fn from_composer(card: &FloatingComposer) -> Self {
        let (branch_mode, branch_name) = match &card.branch {
            BranchChoice::Project => ("project".to_owned(), String::new()),
            BranchChoice::NewWorktree => ("new_worktree".to_owned(), String::new()),
            BranchChoice::FromBranch(name) => ("from_branch".to_owned(), name.clone()),
        };
        Self {
            project_id: card.selected_project_id.clone().unwrap_or_default(),
            branch_mode,
            branch_name,
            worktree_base: card.worktree_base.clone().unwrap_or_default(),
            provider: card
                .selected_model
                .as_ref()
                .map(|m| m.provider.clone())
                .unwrap_or_default(),
            model_id: card
                .selected_model
                .as_ref()
                .map(|m| m.model_id.clone())
                .unwrap_or_default(),
            thinking_level: card
                .thinking_level
                .map(|level| level.as_str().to_owned())
                .unwrap_or_default(),
            approval_mode: card.approval_mode.value().to_owned(),
            server_id: card.server_id.clone().unwrap_or_default(),
        }
    }

    pub fn branch(&self) -> BranchChoice {
        match self.branch_mode.as_str() {
            "new_worktree" => BranchChoice::NewWorktree,
            "from_branch" if !self.branch_name.is_empty() => {
                BranchChoice::FromBranch(self.branch_name.clone())
            }
            _ => BranchChoice::Project,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FloatingSubmit {
    pub server_id: Option<String>,
    pub prompt: String,
    pub mentions: Vec<String>,
    pub attachments: Vec<ImageAttachment>,
    pub pending_pastes: Vec<PendingPaste>,
    pub project_id: Option<String>,
    pub cwd: Option<String>,
    pub branch: BranchChoice,
    pub worktree_base: Option<String>,
    pub model: Option<SelectedModel>,
    pub thinking_level: Option<ThinkingLevel>,
    pub approval_mode: ApprovalMode,
}

#[derive(Clone, Debug, Default)]
pub struct FloatingSnapshot {
    pub server_id: Option<String>,
    pub projects: Vec<ProjectInfo>,
    pub selected_project_id: Option<String>,
    pub github_repos: Option<Vec<GithubRepo>>,
    pub github_repos_loading: bool,
    pub github_repos_error: Option<String>,
    pub branches: Vec<GitBranchInfo>,
    pub providers: Vec<ProviderCatalogEntry>,
    pub models_by_provider: HashMap<String, Vec<Model>>,
    pub favorites: HashSet<String>,
    pub selected_model: Option<SelectedModel>,
    pub thinking_level: Option<ThinkingLevel>,
    pub supported_thinking_levels: Vec<ThinkingLevel>,
    pub approval_mode: ApprovalMode,
}

#[derive(Clone, Debug, Default)]
pub struct FloatingComposer {
    pub open: bool,
    pub submitting: bool,
    pub error: Option<String>,
    pub server_id: Option<String>,
    pub projects: Vec<ProjectInfo>,
    pub selected_project_id: Option<String>,
    pub github_repos: Option<Vec<GithubRepo>>,
    pub github_repos_loading: bool,
    pub github_repos_error: Option<String>,
    pub branches: Vec<GitBranchInfo>,
    pub branch: BranchChoice,
    pub worktree_base: Option<String>,
    pub providers: Vec<ProviderCatalogEntry>,
    pub models_by_provider: HashMap<String, Vec<Model>>,
    pub favorites: HashSet<String>,
    pub selected_model: Option<SelectedModel>,
    pub thinking_level: Option<ThinkingLevel>,
    pub supported_thinking_levels: Vec<ThinkingLevel>,
    pub approval_mode: ApprovalMode,
    pub attachments: Vec<ImageAttachment>,
    pub pending_pastes: Vec<PendingPaste>,
    pub mic_enabled: bool,
    pub mic_recording: bool,
    pub mic_elapsed_secs: u32,
    pub mic_transcribing: bool,
    pub mic_error: Option<String>,
    restoring: bool,
}

impl FloatingComposer {
    pub fn show(&mut self, snapshot: FloatingSnapshot) {
        self.open = true;
        self.server_id = snapshot.server_id;
        self.projects = snapshot.projects;
        self.selected_project_id = snapshot.selected_project_id;
        self.github_repos = snapshot.github_repos;
        self.github_repos_loading = snapshot.github_repos_loading;
        self.github_repos_error = snapshot.github_repos_error;
        self.branches = snapshot.branches;
        self.providers = snapshot.providers;
        self.models_by_provider = snapshot.models_by_provider;
        self.favorites = snapshot.favorites;
        self.selected_model = snapshot.selected_model;
        self.thinking_level = snapshot.thinking_level;
        self.supported_thinking_levels = snapshot.supported_thinking_levels;
        self.approval_mode = snapshot.approval_mode;
    }

    pub fn hide(&mut self) {
        self.open = false;
        self.submitting = false;
    }

    pub fn selected_project(&self) -> Option<&ProjectInfo> {
        self.selected_project_id
            .as_deref()
            .and_then(|id| self.projects.iter().find(|p| p.id == id))
    }

    pub fn select_project(&mut self, project_id: Option<String>) {
        self.selected_project_id = project_id;
    }

    pub fn select_server(&mut self, server_id: Option<String>) {
        self.server_id = server_id;
        self.projects.clear();
        self.selected_project_id = None;
    }

    pub fn set_model(&mut self, model: Option<SelectedModel>, supported: Vec<ThinkingLevel>) {
        self.selected_model = model;
        self.supported_thinking_levels = supported;
        if self
            .thinking_level
            .is_some_and(|level| !self.supported_thinking_levels.contains(&level))
        {
            self.thinking_level = None;
        }
    }

    pub fn set_thinking_context(
        &mut self,
        level: Option<ThinkingLevel>,
        supported: Vec<ThinkingLevel>,
    ) {
        self.thinking_level = level.filter(|level| supported.contains(level));
        self.supported_thinking_levels = supported;
    }

    pub fn is_restoring(&self) -> bool {
        self.restoring
    }

    /// Re-apply stashed picker choices, dropping anything no longer on the server.
    pub fn restore_choices(
        &mut self,
        choices: FloatingDraftChoices,
        known_server: bool,
        known_project: bool,
    ) {
        self.restoring = true;
        if known_server && !choices.server_id.is_empty() {
            self.server_id = Some(choices.server_id.clone());
        }
        if known_project && !choices.project_id.is_empty() {
            self.selected_project_id = Some(choices.project_id.clone());
            self.branch = choices.branch();
            self.worktree_base =
                (!choices.worktree_base.is_empty()).then_some(choices.worktree_base.clone());
        } else if choices.project_id.is_empty() {
            self.selected_project_id = None;
        }
        if !choices.provider.is_empty() && !choices.model_id.is_empty() {
            let provider = &choices.provider;
            let model_id = &choices.model_id;
            let known = self.providers.iter().any(|p| &p.name == provider)
                && self
                    .models_by_provider
                    .get(provider)
                    .is_none_or(|models| models.iter().any(|m| &m.id == model_id));
            if known {
                self.selected_model = Some(SelectedModel {
                    provider: provider.clone(),
                    model_id: model_id.clone(),
                });
                let level = (!choices.thinking_level.is_empty())
                    .then(|| ThinkingLevel::from_str(&choices.thinking_level))
                    .flatten();
                let supported = self.supported_thinking_levels.clone();
                self.set_thinking_context(level, supported);
            }
        }
        if !choices.approval_mode.is_empty() {
            self.approval_mode = ApprovalMode::from_value(&choices.approval_mode);
        }
        self.restoring = false;
    }

    pub fn revalidate_model(&mut self, provider: Option<&str>) -> bool {
        if !self.open {
            return false;
        }
        let Some(model) = self.selected_model.clone() else {
            return false;
        };
        if provider.is_some_and(|name| name != model.provider) {
            return false;
        }
        let known = self.providers.iter().any(|p| p.name == model.provider)
            && self
                .models_by_provider
                .get(&model.provider)
                .is_none_or(|models| models.iter().any(|m| m.id == model.model_id));
        if known {
            return false;
        }
        self.selected_model = None;
        self.set_thinking_context(None, self.supported_thinking_levels.clone());
        true
    }

    pub fn worktree_spec(&self) -> Option<console_core::CreateWorktreeSpec> {
        if !self.branch.creates_worktree() {
            return None;
        }
        Some(console_core::CreateWorktreeSpec {
            branch: None,
            base_branch: self.worktree_base.clone(),
        })
    }

    pub fn approval_mode(&self) -> &'static str {
        self.approval_mode.value()
    }
}
