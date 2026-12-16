//! Persisted crash-reporting opt-out. Stored next to the other app state as a
//! single boolean; a missing or unreadable file means reporting stays on.

use std::path::PathBuf;

fn path() -> PathBuf {
    console_core::utils::storage_directory().join("crash_reporting.json")
}

pub fn load() -> bool {
    match std::fs::read_to_string(path()) {
        Ok(text) => !text.trim().eq_ignore_ascii_case("false"),
        Err(_) => true,
    }
}

pub fn save(enabled: bool) {
    let path = path();
    if let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_ok()
    {
        let _ = std::fs::write(path, if enabled { "true" } else { "false" });
    }
}
