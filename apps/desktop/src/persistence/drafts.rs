//! Composer drafts the server has not confirmed yet, one file per chat, so a
//! crash or an offline quit does not lose what was typed. Not part of the
//! cache: nothing else holds this text.
//!
//! Several windows can write the same draft, so the newest edit always wins.

use super::cache::{file_name, run_in_background, write_private};
use console_proto::ChatDraft;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedDraft {
    /// The server the draft belongs to, when known.
    pub server_id: Option<String>,
    pub draft: ChatDraft,
}

fn directory() -> PathBuf {
    super::store::storage_directory().join("drafts")
}

fn path_for(key: &str) -> PathBuf {
    directory().join(format!("{}.json", file_name(key)))
}

fn read(path: &Path) -> Option<SavedDraft> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

pub fn save(saved: SavedDraft) {
    let path = path_for(&saved.draft.session_id);
    run_in_background(Box::new(move || {
        if read(&path).is_some_and(|held| held.draft.updated_at > saved.draft.updated_at) {
            return;
        }
        let written = serde_json::to_vec(&saved)
            .map_err(std::io::Error::other)
            .and_then(|bytes| write_private(&path, &bytes));
        if let Err(error) = written {
            log::warn!("Could not save draft {path:?}: {error}");
        }
    }));
}

/// Drop the saved copy unless it holds an edit made after `updated_at`.
pub fn remove(key: &str, updated_at: i64) {
    let path = path_for(key);
    run_in_background(Box::new(move || {
        if read(&path).is_none_or(|held| held.draft.updated_at <= updated_at) {
            let _ = fs::remove_file(path);
        }
    }));
}

/// Every draft left over from the last run.
pub fn load_all() -> Vec<SavedDraft> {
    let Ok(files) = fs::read_dir(directory()) else {
        return Vec::new();
    };
    files
        .flatten()
        .map(|file| file.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .filter_map(|path| read(&path))
        .collect()
}
