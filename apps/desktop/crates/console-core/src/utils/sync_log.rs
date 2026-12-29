//! A plain record of how the live connections behaved: each drop, reconnect,
//! reload and wake, one line apiece, so a stale window can be explained after
//! the fact. Kept in the log folder as `sync.log`, rolled over at 2 MB.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_BYTES: u64 = 2 * 1024 * 1024;

fn path() -> Option<PathBuf> {
    super::log_directory().map(|dir| dir.join("sync.log"))
}

pub fn note(line: impl AsRef<str>) {
    static LOCK: Mutex<()> = Mutex::new(());
    let Some(path) = path() else { return };
    let line = format!(
        "{} {}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"),
        line.as_ref()
    );
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}
