use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::layout::PersistedLayoutState;
use super::window::PersistedWindowState;
use super::workspace::WorkspacesDocument;
use super::workspace_state;

/// On-disk shape of `state.json`.
///
/// v1 kept the workspace tree and the sidebar layout in `workspace.json` and
/// `workspace-state.json`. v2 makes them sections of this one file, so a
/// launch reads one document instead of three.
const STORAGE_VERSION: u32 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistedEnvironment {
    pub id: String,
    pub name: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PersistedEnvironmentsState {
    pub environments: Vec<PersistedEnvironment>,
    /// The server of the chat opened last: where a new chat and the Settings
    /// pages start next launch.
    #[serde(default)]
    pub last_chat_server_id: Option<String>,
    /// The server the pull requests page was last shown for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_requests_server_id: Option<String>,
    /// The filters the pull requests page was last left on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_requests_filters: Option<console_ui::PullRequestFilters>,
    /// The project the last new chat was launched in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_chat_project_id: Option<String>,
    /// The server the sidebar was last filtered to. Validated against the saved servers on read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_env_filter: Option<String>,
    /// The projects the sidebar was last filtered to; empty means all. Restored
    /// as saved, except that removing a server drops its projects from it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sidebar_project_filter: Vec<String>,
    /// The server picked for the settings pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_server_id: Option<String>,
    /// Which server owns each chat the app has opened, keyed by chat id.
    ///
    /// A restored workspace names its chats before any server has answered, so
    /// without this a chat the app has not listed yet has no known server and
    /// cannot be fetched at launch. Rebuilt from the live lists too, so a stale
    /// entry is harmless: the lists win.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub chat_servers: std::collections::HashMap<String, String>,
}

/// Which servers have already been shown the first-run setup panel.
///
/// One bit per server, keyed by environment id — the same stable ids
/// `PersistedEnvironmentsState` uses (`default-local` is a literal, not a
/// generated one). A set rather than a map because presence *is* the whole
/// fact; there is no per-step progress to record.
///
/// Deliberately does NOT track whether a server is "configured". That is
/// derived live from the server every time the panel opens (projects, provider
/// key, GitHub key), so this can never disagree with reality: a user who
/// deletes their last project sees that step go back to unmet without the tour
/// re-opening, because the tour only records that it was dismissed once.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PersistedOnboardingState {
    /// True once the setup panel has been skipped.
    ///
    /// One bit for the whole app: the panel is a first-run screen, not a
    /// per-server checklist, and a server added later is not a reason to
    /// show it again.
    #[serde(default)]
    pub seen: bool,
    /// Older builds stored a per-server set of dismissed ids. Any entry
    /// means the panel was seen, so it is read as "seen" too.
    #[serde(default)]
    pub dismissed: std::collections::HashSet<String>,
}

/// Where one chat's transcript was left.
///
/// The message id names the anchor row, so the position survives a reload
/// whose rows sit at different indices. A chat whose anchor row has no id
/// (an optimistic user message, before the server assigned one) keeps only
/// the tail flag, and lands at the tail when it is restored.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistedTranscriptScroll {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default)]
    pub offset_in_row: f32,
    #[serde(default)]
    pub at_tail: bool,
}

/// Every chat's scroll position, keyed by session id.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PersistedTranscriptScrollState {
    #[serde(default)]
    pub positions: std::collections::HashMap<String, PersistedTranscriptScroll>,
}

/// The one document the app keeps on disk.
///
/// The workspace tree and the sidebar layout used to live in `workspace.json`
/// and `workspace-state.json`; they are sections here now, so a launch reads
/// this file once instead of three times.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StorageDocument {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub window: Option<PersistedWindowState>,
    #[serde(default)]
    pub layout: Option<PersistedLayoutState>,
    #[serde(default)]
    pub environments: Option<PersistedEnvironmentsState>,
    #[serde(default)]
    pub onboarding: Option<PersistedOnboardingState>,
    #[serde(default)]
    pub workspaces: Option<WorkspacesDocument>,
    /// Per-chat transcript scroll positions. Optional, so a document written
    /// before this section existed still parses; the version does not move
    /// for it, because a bumped version would make the reader drop every
    /// other section along with it.
    #[serde(default)]
    pub transcript_scroll: Option<PersistedTranscriptScrollState>,
}

pub fn storage_directory() -> PathBuf {
    console_core::utils::storage_directory()
}

fn storage_path() -> PathBuf {
    storage_directory().join("state.json")
}

/// Read the state document.
///
/// The pre-v2 files are folded in while they still exist, so a launch sees
/// the same workspace tree and sidebar layout it saw before the merge.
pub fn read_document() -> StorageDocument {
    let mut document = read_state_file();
    fold_legacy_files(&mut document);
    document
}

fn read_state_file() -> StorageDocument {
    let Ok(contents) = fs::read_to_string(storage_path()) else {
        return StorageDocument {
            version: STORAGE_VERSION,
            ..Default::default()
        };
    };

    match serde_json::from_str::<StorageDocument>(&contents) {
        // v1 is accepted as-is: every section it wrote still exists.
        Ok(mut document) if document.version == STORAGE_VERSION || document.version == 1 => {
            document.version = STORAGE_VERSION;
            document
        }
        _ => StorageDocument {
            version: STORAGE_VERSION,
            ..Default::default()
        },
    }
}

/// Fold the pre-v2 files into the state document.
///
/// `workspace.json` held the workspace tree and `workspace-state.json` the
/// sidebar layout. The legacy files win for the fields they held, because
/// that is what the app read before the merge; the layout-only fields stay as
/// the state document has them.
fn fold_legacy_files(document: &mut StorageDocument) {
    if document.workspaces.is_none()
        && let Some(workspaces) = super::workspace::read_legacy()
    {
        document.workspaces = Some(workspaces);
    }

    let Some(legacy) = workspace_state::read_legacy() else {
        return;
    };
    let mut layout = document.layout.clone().unwrap_or_default();
    layout.sidebar_visible = legacy.sidebar_visible;
    layout.sidebar_width = legacy.sidebar_width;
    layout.active_workspace_id = legacy.active_workspace_id;
    document.layout = Some(layout);
}

/// Drop the pre-v2 files once the state document holds their content.
fn remove_legacy_files() {
    for path in [
        super::workspace::legacy_path(),
        workspace_state::legacy_path(),
    ] {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                log::warn!("Failed to remove legacy state file {path:?}: {error}");
            }
        }
    }
}

fn write_document(document: &StorageDocument) -> std::io::Result<()> {
    let path = storage_path();
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(directory)?;

    let temporary_path = path.with_extension(format!("json.{}.tmp", std::process::id()));
    // Compact JSON: this file is never hand-read and is rewritten often
    // (layout saves on every resize); pretty-printing costs ~2-3x size+time.
    let contents = serde_json::to_vec(document).map_err(std::io::Error::other)?;
    fs::write(&temporary_path, contents)?;
    fs::rename(temporary_path, path)?;
    // The pre-v2 files are redundant now that the state document holds their
    // content. Removing them after the write (never before) means a crash
    // mid-migration cannot lose either copy.
    remove_legacy_files();
    Ok(())
}

fn update_document(update: impl FnOnce(&mut StorageDocument)) {
    let mut document = read_document();
    update(&mut document);
    document.version = STORAGE_VERSION;
    if let Err(error) = write_document(&document) {
        log::warn!("Failed to persist console state: {error}");
    }
}

pub fn save_window(state: PersistedWindowState) {
    update_document(|document| document.window = Some(state));
}

pub fn save_layout(state: PersistedLayoutState) {
    update_document(|document| document.layout = Some(state));
}

pub fn save_workspaces(state: WorkspacesDocument) {
    update_document(|document| document.workspaces = Some(state));
}

/// Write the per-chat transcript scroll positions.
pub fn save_transcript_scroll(state: PersistedTranscriptScrollState) {
    update_document(|document| document.transcript_scroll = Some(state));
}

pub fn load_environments() -> Option<PersistedEnvironmentsState> {
    read_document().environments
}

/// Mark one server's setup panel as dismissed, leaving every other server's
/// state alone.
pub fn dismiss_onboarding() {
    update_document(|document| {
        let mut state = document.onboarding.clone().unwrap_or_default();
        state.seen = true;
        document.onboarding = Some(state);
    });
}

pub fn save_environments(state: PersistedEnvironmentsState) {
    update_document(|document| document.environments = Some(state));
}
