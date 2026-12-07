//! Editor saves written through the server file API.
//!
//! One write per path is in flight; a second save made while the first is
//! running is remembered by path and re-read from the editor later, because
//! its text snapshot would already be stale.

use std::collections::{BTreeSet, HashMap, HashSet};

use console_core::{ConsoleClient, FsSaveOutcome};
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveTarget {
    pub pane_id: String,
    pub tab_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSaveRequest {
    pub path: String,
    pub text: String,
    pub revision: u64,
    pub close: Option<SaveTarget>,
}

#[derive(Clone, Debug, Default)]
pub struct FileSaveState {
    pub in_flight: HashSet<String>,
    pub pending: BTreeSet<String>,
    pub etags: HashMap<String, String>,
    pub revisions: HashMap<String, u64>,
    pub dirty: HashSet<String>,
    pub closes: HashMap<String, SaveTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveCompletion {
    pub path: String,
    pub revision: u64,
    pub saved: bool,
    pub etag: Option<String>,
    pub resave: bool,
    pub close: Option<SaveTarget>,
    pub error: Option<String>,
}

impl FileSaveState {
    pub fn new() -> Self {
        Self::default()
    }
}

pub fn mark_dirty(state: &mut FileSaveState, path: &str, revision: u64) {
    state.dirty.insert(path.to_owned());
    state.revisions.insert(path.to_owned(), revision);
}

/// Only a save of the revision still on screen clears the dirty mark:
/// edits made during the write must stay unsaved.
pub fn mark_saved(state: &mut FileSaveState, path: &str, revision: u64) -> bool {
    let current = state.revisions.get(path).copied().unwrap_or(revision);
    if current == revision {
        state.dirty.remove(path);
        return true;
    }
    false
}

pub fn is_dirty(state: &FileSaveState, path: &str) -> bool {
    state.dirty.contains(path)
}

/// Claim the save slot. A rejected request's text is dropped on purpose;
/// the path stays queued for a fresh read when the running save completes.
pub fn enqueue(state: &mut FileSaveState, request: FileSaveRequest) -> Option<FileSaveRequest> {
    if !state.in_flight.insert(request.path.clone()) {
        state.pending.insert(request.path.clone());
        if let Some(target) = request.close {
            state.closes.insert(request.path, target);
        }
        return None;
    }
    if let Some(target) = request.close.as_ref() {
        state.closes.insert(request.path.clone(), target.clone());
    }
    Some(request)
}

pub fn finish(
    state: &mut FileSaveState,
    request: &FileSaveRequest,
    outcome: Result<FsSaveOutcome, String>,
) -> SaveCompletion {
    state.in_flight.remove(&request.path);
    let (saved, etag, error) = match outcome {
        Ok(saved) => {
            let etag = saved.etag.clone();
            state.etags.insert(request.path.clone(), saved.etag);
            (true, Some(etag), None)
        }
        Err(error) => (false, None, Some(error)),
    };
    if saved {
        mark_saved(state, &request.path, request.revision);
    }
    let resave = state.pending.remove(&request.path) && is_dirty(state, &request.path);
    let close = state.closes.remove(&request.path);
    SaveCompletion {
        path: request.path.clone(),
        revision: request.revision,
        saved,
        etag,
        resave,
        close: close.filter(|_| saved && !is_dirty(state, &request.path)),
        error,
    }
}

pub async fn write(
    client: &ConsoleClient,
    path: &str,
    text: &str,
    base_etag: Option<&str>,
) -> Result<FsSaveOutcome, String> {
    client
        .fs
        .save_file(path, text, base_etag)
        .await
        .map_err(|error| error.to_string())
}

/// Drain save requests. The callback can mark the editor saved, enqueue a
/// fresh save for `resave`, or apply the pending close from the completion.
pub async fn run_queue<F>(
    client: &ConsoleClient,
    requests: &mut UnboundedReceiver<FileSaveRequest>,
    state: &mut FileSaveState,
    mut on_complete: F,
) where
    F: FnMut(&mut FileSaveState, SaveCompletion),
{
    while let Some(request) = requests.recv().await {
        let Some(request) = enqueue(state, request) else {
            continue;
        };
        let base_etag = state.etags.get(&request.path).cloned();
        let outcome = write(client, &request.path, &request.text, base_etag.as_deref()).await;
        let completion = finish(state, &request, outcome);
        on_complete(state, completion);
    }
}
