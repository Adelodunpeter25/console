//! Automation, webhook and project-script state.

use std::collections::{HashMap, HashSet};

use console_core::{
    Automation, AutomationEvent, ConsoleClient, GithubRepo, ProjectInfo, ProjectScript,
    ProjectScriptsResult, QueuedPrompt, ScriptRun, ScriptRunEvent, ScriptRunEventKind,
    SessionListItem, WebhookEvent, WebhookSubscription, compute_shortcut_state,
    script_run_is_terminal,
};

const MAX_RUN_OUTPUT_BYTES: usize = 200_000;

#[derive(Default, Clone)]
pub struct AutomationState {
    pub automations_by_server: HashMap<String, Vec<Automation>>,
    pub webhooks_by_server: HashMap<String, Vec<WebhookSubscription>>,
}

impl AutomationState {
    pub fn apply_automation_event(&mut self, server_id: &str, event: AutomationEvent) {
        let list = self
            .automations_by_server
            .entry(server_id.to_owned())
            .or_default();
        let done = event.event_type == "deleted"
            || (event.event_type == "fired"
                && event
                    .automation
                    .as_ref()
                    .is_some_and(|a| a.status == "done"));
        if done {
            if let Some(id) = event
                .id
                .as_deref()
                .or(event.automation.as_ref().map(|a| a.id.as_str()))
            {
                list.retain(|a| a.id != id);
            }
            return;
        }
        if let Some(updated) = event.automation {
            match list.iter_mut().find(|a| a.id == updated.id) {
                Some(existing) => *existing = updated,
                None => list.push(updated),
            }
        }
    }

    pub fn apply_webhook_event(&mut self, server_id: &str, event: WebhookEvent) {
        let list = self
            .webhooks_by_server
            .entry(server_id.to_owned())
            .or_default();
        let done = event.event_type == "deleted"
            || (event.event_type == "fired"
                && event
                    .subscription
                    .as_ref()
                    .is_some_and(|s| s.status == "done"));
        if done {
            if let Some(id) = event
                .id
                .as_deref()
                .or(event.subscription.as_ref().map(|s| s.id.as_str()))
            {
                list.retain(|w| w.id != id);
            }
            return;
        }
        if let Some(updated) = event.subscription {
            match list.iter_mut().find(|w| w.id == updated.id) {
                Some(existing) => *existing = updated,
                None => list.push(updated),
            }
        }
    }

    pub fn remove_automation(&mut self, server_id: &str, id: &str) {
        if let Some(list) = self.automations_by_server.get_mut(server_id) {
            list.retain(|a| a.id != id);
        }
    }

    pub fn remove_webhook(&mut self, server_id: &str, id: &str) {
        if let Some(list) = self.webhooks_by_server.get_mut(server_id) {
            list.retain(|w| w.id != id);
        }
    }

    pub fn automations_for_session(&self, session_id: &str) -> Vec<Automation> {
        self.automations_by_server
            .values()
            .flatten()
            .filter(|a| a.session_id == session_id && a.status != "done")
            .cloned()
            .collect()
    }

    pub fn webhooks_for_session(&self, session_id: &str) -> Vec<WebhookSubscription> {
        self.webhooks_by_server
            .values()
            .flatten()
            .filter(|w| w.session_id == session_id && w.status != "done" && w.status != "expired")
            .cloned()
            .collect()
    }

    pub fn scheduled_session_sets(&self) -> (HashSet<String>, HashSet<String>) {
        let autos = self
            .automations_by_server
            .values()
            .flatten()
            .filter(|a| a.status == "active" || a.status == "paused")
            .map(|a| a.session_id.clone())
            .collect();
        let hooks = self
            .webhooks_by_server
            .values()
            .flatten()
            .filter(|w| w.status == "active")
            .map(|w| w.session_id.clone())
            .collect();
        (autos, hooks)
    }

    pub fn server_of_automation(&self, id: &str) -> Option<&str> {
        self.automations_by_server
            .iter()
            .find(|(_, list)| list.iter().any(|a| a.id == id))
            .map(|(server, _)| server.as_str())
    }

    pub fn server_of_webhook(&self, id: &str) -> Option<&str> {
        self.webhooks_by_server
            .iter()
            .find(|(_, list)| list.iter().any(|w| w.id == id))
            .map(|(server, _)| server.as_str())
    }

    pub async fn load(&mut self, client: &ConsoleClient, server_id: &str) -> Vec<String> {
        let mut errors = Vec::new();
        match client.automations.list(None).await {
            Ok(list) => {
                self.automations_by_server
                    .insert(server_id.to_owned(), list);
            }
            Err(error) => errors.push(format!("{server_id}: {error}")),
        }
        match client.webhooks.list(None).await {
            Ok(list) => {
                self.webhooks_by_server.insert(server_id.to_owned(), list);
            }
            Err(error) => errors.push(format!("{server_id}: {error}")),
        }
        errors
    }
}

pub async fn pause_automation(client: &ConsoleClient, id: &str) -> Result<Automation, String> {
    client
        .automations
        .pause(id)
        .await
        .map_err(|e| e.to_string())
}

pub async fn resume_automation(client: &ConsoleClient, id: &str) -> Result<Automation, String> {
    client
        .automations
        .resume(id)
        .await
        .map_err(|e| e.to_string())
}

pub async fn delete_automation(client: &ConsoleClient, id: &str) -> Result<(), String> {
    client
        .automations
        .delete(id)
        .await
        .map_err(|e| e.to_string())
}

pub async fn delete_webhook(client: &ConsoleClient, id: &str) -> Result<(), String> {
    client.webhooks.delete(id).await.map_err(|e| e.to_string())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectScriptRunView {
    pub run: Option<ScriptRun>,
    pub output: String,
    pub starting: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ProjectScriptsPanelState {
    pub scripts: Vec<ProjectScript>,
    pub source: String,
    pub loaded: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub runs: HashMap<String, ProjectScriptRunView>,
    pub expanded: HashSet<String>,
    pub shortcut_conflicts: HashSet<String>,
    pub generation: u64,
}

impl ProjectScriptsPanelState {
    pub fn begin_load(&mut self) -> u64 {
        self.loading = true;
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    pub fn server_target(key: &str) -> (String, Option<String>) {
        let (project_id, worktree) = console_core::split_workspace_key(key);
        (project_id.to_owned(), worktree.map(str::to_owned))
    }

    pub fn apply_list(
        &mut self,
        generation: u64,
        result: Result<ProjectScriptsResult, String>,
    ) -> bool {
        if self.generation != generation {
            return false;
        }
        match result {
            Ok(result) => {
                self.scripts = result.scripts;
                self.source = result.source;
                self.error = None;
            }
            Err(error) => self.error = Some(format!("Couldn't load run scripts: {error}")),
        }
        let shortcuts = compute_shortcut_state(&self.scripts);
        self.shortcut_conflicts = shortcuts.conflicts.keys().cloned().collect();
        self.loading = false;
        self.loaded = true;
        true
    }

    pub fn is_running(&self, script_id: &str) -> bool {
        self.runs
            .get(script_id)
            .and_then(|view| view.run.as_ref())
            .is_some_and(|run| run.status == "running")
    }

    pub fn is_starting_or_running(&self, script_id: &str) -> bool {
        self.runs
            .get(script_id)
            .is_some_and(|view| view.starting || self.is_running(script_id))
    }

    pub fn begin_start(&mut self, script_id: &str) {
        self.runs.entry(script_id.to_owned()).or_default().starting = true;
        self.error = None;
    }

    pub fn apply_started(&mut self, script_id: &str, run: ScriptRun) {
        self.runs.insert(
            script_id.to_owned(),
            ProjectScriptRunView {
                output: snapshot_output(&run),
                run: Some(run),
                starting: false,
            },
        );
    }

    pub fn fail_start(&mut self, script_id: &str, error: String) {
        if let Some(view) = self.runs.get_mut(script_id) {
            view.starting = false;
        }
        self.error = Some(format!("Couldn't start script: {error}"));
    }

    pub fn fail_stop(&mut self, error: String) {
        self.error = Some(format!("Couldn't stop script: {error}"));
    }

    pub fn running_ids(&self) -> Vec<(String, String)> {
        self.runs
            .iter()
            .filter(|(_, view)| view.run.as_ref().is_some_and(|run| run.status == "running"))
            .filter_map(|(script_id, view)| {
                view.run
                    .as_ref()
                    .map(|run| (script_id.clone(), run.run_id.clone()))
            })
            .collect()
    }

    pub fn apply_snapshot(&mut self, script_id: &str, run: &ScriptRun) {
        let stale = run.status == "running"
            && self.runs.get(script_id).is_some_and(|view| {
                view.run.as_ref().is_some_and(|current| {
                    current.run_id == run.run_id && current.status == "running"
                })
            });
        if !stale {
            self.runs.insert(
                script_id.to_owned(),
                ProjectScriptRunView {
                    run: Some(run.clone()),
                    output: snapshot_output(run),
                    starting: false,
                },
            );
        }
    }

    pub fn apply_event(&mut self, script_id: &str, run_id: &str, event: &ScriptRunEvent) {
        let Some(view) = self.runs.get_mut(script_id) else {
            return;
        };
        let Some(run) = view.run.as_mut() else { return };
        if run.run_id != run_id {
            return;
        }
        match &event.event {
            Some(ScriptRunEventKind::Status(status)) => run.status = status.status.clone(),
            Some(ScriptRunEventKind::Output(output)) => {
                push_run_output(&mut view.output, &output.text)
            }
            Some(ScriptRunEventKind::Exit(exit)) => {
                run.status = exit.status.clone();
                run.exit_code = exit.exit_code;
            }
            None => {}
        }
    }

    pub fn is_terminal_event(event: &ScriptRunEvent) -> bool {
        match &event.event {
            Some(ScriptRunEventKind::Status(status)) => script_run_is_terminal(&status.status),
            Some(ScriptRunEventKind::Exit(exit)) => script_run_is_terminal(&exit.status),
            _ => false,
        }
    }

    pub fn drop_stale_run(&mut self, script_id: &str, run_id: &str) {
        if let Some(view) = self.runs.get_mut(script_id)
            && view
                .run
                .as_ref()
                .is_some_and(|run| run.run_id == run_id && run.status == "running")
        {
            view.run = None;
            view.output.clear();
            view.starting = false;
        }
    }

    pub fn clear_output(&mut self, script_id: &str) {
        if let Some(view) = self.runs.get_mut(script_id) {
            view.output.clear();
        }
    }

    pub fn shortcuts(&self) -> HashMap<String, String> {
        compute_shortcut_state(&self.scripts).bindings
    }

    pub fn toggle_expanded(&mut self, script_id: &str) {
        if !self.expanded.remove(script_id) {
            self.expanded.insert(script_id.to_owned());
        }
    }

    pub fn retain_script_ids(&mut self, valid: &HashSet<String>) {
        self.runs.retain(|id, _| valid.contains(id));
        self.expanded.retain(|id| valid.contains(id));
    }
}

pub fn truncate_run_output_head(output: &mut String) {
    if output.len() > MAX_RUN_OUTPUT_BYTES {
        let mut cut = output.len() - MAX_RUN_OUTPUT_BYTES;
        while !output.is_char_boundary(cut) {
            cut += 1;
        }
        output.drain(..cut);
    }
}

pub fn push_run_output(output: &mut String, text: &str) {
    output.push_str(text);
    truncate_run_output_head(output);
}

pub fn snapshot_output(run: &ScriptRun) -> String {
    let mut output = String::with_capacity(run.stdout.len() + run.stderr.len() + 1);
    output.push_str(&run.stdout);
    output.push_str(&run.stderr);
    truncate_run_output_head(&mut output);
    output
}

#[derive(Clone, Debug, Default)]
pub struct GithubReposState {
    pub repos: Option<Vec<GithubRepo>>,
    pub loading: bool,
    pub loaded: bool,
    pub error: Option<String>,
}

impl GithubReposState {
    pub fn ensure_loaded(&self) -> bool {
        self.loaded || self.loading
    }

    pub fn begin_load(&mut self) {
        self.loading = true;
        self.error = None;
    }

    pub fn finish_load(&mut self, result: Result<Vec<GithubRepo>, String>, not_connected: bool) {
        self.loading = false;
        self.loaded = true;
        if not_connected {
            self.repos = None;
            self.error = None;
        } else {
            match result {
                Ok(repos) => {
                    self.repos = Some(repos);
                    self.error = None;
                }
                Err(error) => self.error = Some(error),
            }
        }
    }

    pub fn clear_connection(&mut self) {
        self.repos = None;
        self.loaded = false;
        self.error = None;
    }
}

pub async fn load_github_repos(client: &ConsoleClient) -> Result<Vec<GithubRepo>, String> {
    client
        .projects
        .list_github_repos()
        .await
        .map_err(|e| e.to_string())
}

#[derive(Clone, Debug, Default)]
pub struct RepoTaskState {
    pub github: GithubReposState,
    pub cloning: Option<String>,
    pub error: Option<String>,
}

impl RepoTaskState {
    pub fn begin_clone(&mut self, repo: &GithubRepo) -> bool {
        if self.cloning.is_some() {
            return false;
        }
        self.cloning = Some(repo.name.clone());
        self.error = None;
        true
    }

    pub fn finish_clone<T, E: std::fmt::Display>(
        &mut self,
        result: Result<T, E>,
        not_connected: bool,
    ) -> Result<T, String> {
        self.cloning = None;
        match result {
            Ok(value) => Ok(value),
            Err(error) => {
                let message = error.to_string();
                self.error = Some(message.clone());
                if not_connected {
                    self.github.clear_connection();
                }
                Err(message)
            }
        }
    }
}

/// Mirror a repo task's project and session into local lists, without duplicates.
pub fn adopt_repo_task(
    projects: &mut Vec<ProjectInfo>,
    sessions: &mut Vec<SessionListItem>,
    task: console_core::RepoTask,
) {
    if !projects.iter().any(|p| p.id == task.project.id) {
        projects.push(task.project);
    }
    if !sessions.iter().any(|s| s.id == task.session.id) {
        sessions.push(task.session);
    }
}

pub fn merge_queued_prompts(
    local: &[QueuedPrompt],
    remote: Vec<QueuedPrompt>,
) -> Vec<QueuedPrompt> {
    let unconfirmed: Vec<_> = local
        .iter()
        .filter(|prompt| {
            prompt.id.starts_with("queued-")
                && !remote.iter().any(|row| row.prompt == prompt.prompt)
        })
        .cloned()
        .collect();
    let mut merged = remote;
    merged.extend(unconfirmed);
    merged
}
