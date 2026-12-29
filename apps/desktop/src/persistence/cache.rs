//! Saved copies of what the servers last sent: each server's chat and project
//! lists, its model catalog, and the chats opened most recently. They fill the window at once on
//! a slow network while the fresh data is on its way, and never replace it.
//!
//! The newest chats are also kept in memory. Every write and delete goes
//! through one background thread, in order, so none of it touches the disk on
//! the UI thread and a delete can never be overtaken by an older write.

use console_core::{
    Model, ProjectInfo, ProviderCatalogEntry, SessionBootstrapResponse, SessionListItem,
    SessionService,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

static SHOW_SAVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn show_saved_path() -> PathBuf {
    super::store::storage_directory().join("show-saved-copies")
}

/// Whether saved lists and chats are shown while the fresh ones load. Off
/// unless chosen on the Experimental page.
pub fn shows_saved_copies() -> bool {
    static LOADED: std::sync::Once = std::sync::Once::new();
    LOADED.call_once(|| {
        SHOW_SAVED.store(
            show_saved_path().exists(),
            std::sync::atomic::Ordering::Relaxed,
        );
    });
    SHOW_SAVED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_shows_saved_copies(on: bool) {
    shows_saved_copies();
    SHOW_SAVED.store(on, std::sync::atomic::Ordering::Relaxed);
    let path = show_saved_path();
    let result = if on {
        write_private(&path, b"on")
    } else {
        fs::remove_file(&path).or_else(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(e)
            }
        })
    };
    if let Err(error) = result {
        log::warn!("Could not save the saved-copies choice: {error}");
    }
    if !on {
        // Nothing is kept on disk while off, so a stale copy from before
        // cannot be painted or delta-fetched after a relaunch. The chats
        // in memory stay: reopening one this session still downloads only
        // what changed. Dropping the folder must go through the background
        // thread, or a save queued just before this would rewrite it.
        let directory = root();
        run_in_background(Box::new(move || {
            let _ = fs::remove_dir_all(&directory);
        }));
    }
}

/// Part of the path: a layout this build cannot read is simply not found.
const LAYOUT: &str = "v1";
const MAX_CHATS: usize = 20;
const MAX_CHAT_BYTES: usize = 8 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 50 * 1024 * 1024;

type Job = Box<dyn FnOnce() + Send>;

/// A server's providers, live model lists and starred models.
#[derive(Serialize, Deserialize)]
pub struct SavedCatalog {
    pub providers: Vec<ProviderCatalogEntry>,
    pub models: HashMap<String, Vec<Model>>,
    pub favorites: HashSet<String>,
}

struct SavedChat {
    server_id: String,
    session_id: String,
    body: Arc<Vec<u8>>,
}

fn root() -> PathBuf {
    super::store::storage_directory().join("cache").join(LAYOUT)
}

/// Ids come from servers, so they are not trusted as file names.
pub(super) fn file_name(id: &str) -> String {
    id.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' => char::from(byte).to_string(),
            other => format!("_{other:02x}"),
        })
        .collect()
}

fn server_directory(server_id: &str) -> PathBuf {
    root().join(file_name(server_id))
}

fn chat_path(server_id: &str, session_id: &str) -> PathBuf {
    server_directory(server_id)
        .join("chats")
        .join(format!("{}.pb", file_name(session_id)))
}

pub(super) fn run_in_background(job: Job) {
    static WORKER: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (sender, jobs) = mpsc::channel::<Job>();
        std::thread::spawn(move || {
            for job in jobs {
                job();
            }
        });
        Mutex::new(sender)
    });
    if let Ok(sender) = worker.lock() {
        let _ = sender.send(job);
    }
}

/// Wait for the writes asked for so far, for at most `timeout`.
pub fn finish_writes(timeout: std::time::Duration) {
    let (done, finished) = mpsc::channel();
    run_in_background(Box::new(move || {
        let _ = done.send(());
    }));
    if finished.recv_timeout(timeout).is_err() {
        log::warn!("Timed out writing saved copies");
    }
}

/// The chats in memory, least recently opened first.
fn recent_chats() -> std::sync::MutexGuard<'static, Vec<SavedChat>> {
    static CHATS: Mutex<Vec<SavedChat>> = Mutex::new(Vec::new());
    CHATS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn create_private_directory(directory: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(directory)
}

/// Replace `path` in one step, readable by this user only: these are the
/// user's conversations.
pub(super) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(directory) = path.parent() {
        create_private_directory(directory)?;
    }
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    file.write_all(bytes)?;
    drop(file);
    fs::rename(temporary, path)
}

fn save_json<T: Serialize + Send + 'static>(server_id: &str, name: &str, value: T) {
    if !shows_saved_copies() {
        return;
    }
    let path = server_directory(server_id).join(name);
    run_in_background(Box::new(move || {
        let written = serde_json::to_vec(&value)
            .map_err(std::io::Error::other)
            .and_then(|bytes| write_private(&path, &bytes));
        if let Err(error) = written {
            log::debug!("Could not save {path:?}: {error}");
        }
    }));
}

pub fn save_sessions(server_id: &str, sessions: Vec<SessionListItem>) {
    save_json(server_id, "sessions.json", sessions);
}

pub fn save_projects(server_id: &str, projects: Vec<ProjectInfo>) {
    save_json(server_id, "projects.json", projects);
}

pub fn save_catalog(server_id: &str, catalog: SavedCatalog) {
    save_json(server_id, "catalog.json", catalog);
}

/// The model catalog a server last sent. Reads the disk: call it off the UI
/// thread.
pub fn load_catalog(server_id: &str) -> Option<SavedCatalog> {
    if !shows_saved_copies() {
        return None;
    }
    let bytes = fs::read(server_directory(server_id).join("catalog.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The lists a server last sent. Reads the disk: call it off the UI thread.
pub fn load_lists(server_id: &str) -> (Option<Vec<SessionListItem>>, Option<Vec<ProjectInfo>>) {
    if !shows_saved_copies() {
        return (None, None);
    }
    let directory = server_directory(server_id);
    let sessions = fs::read(directory.join("sessions.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<SessionListItem>>(&bytes).ok());
    let projects = fs::read(directory.join("projects.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<ProjectInfo>>(&bytes).ok());
    let sessions = sessions.map(|mut list| {
        // Whatever was running then says nothing about now.
        for session in &mut list {
            if session.status == "working" {
                session.status = "idle".to_string();
            }
            if session.row_status == "running" {
                session.row_status = "quiet".to_string();
            }
        }
        list
    });
    (sessions, projects)
}

/// Keep the bootstrap body of a chat that was just opened.
pub fn save_chat(server_id: &str, session_id: &str, body: Vec<u8>) {
    if body.len() > MAX_CHAT_BYTES {
        remove_chat(server_id, session_id);
        return;
    }
    let body = Arc::new(body);
    {
        let mut chats = recent_chats();
        chats.retain(|chat| chat.server_id != server_id || chat.session_id != session_id);
        chats.push(SavedChat {
            server_id: server_id.to_string(),
            session_id: session_id.to_string(),
            body: body.clone(),
        });
        let mut total: usize = chats.iter().map(|chat| chat.body.len()).sum();
        while chats.len() > MAX_CHATS || total as u64 > MAX_TOTAL_BYTES {
            total -= chats.remove(0).body.len();
        }
    }
    // Remembered in memory either way, so reopening this chat this session
    // still downloads only what changed. Written to disk only while saved
    // copies are on.
    if !shows_saved_copies() {
        return;
    }
    let path = chat_path(server_id, session_id);
    run_in_background(Box::new(move || {
        if let Err(error) = write_private(&path, &body) {
            log::debug!("Could not save {path:?}: {error}");
        }
        prune();
    }));
}

/// The body last saved for a chat. Reads the disk: call it off the UI thread.
pub fn chat_body(server_id: &str, session_id: &str) -> Option<Arc<Vec<u8>>> {
    let in_memory = recent_chats()
        .iter()
        .find(|chat| chat.server_id == server_id && chat.session_id == session_id)
        .map(|chat| chat.body.clone());
    match in_memory {
        Some(body) => Some(body),
        None => shows_saved_copies()
            .then(|| fs::read(chat_path(server_id, session_id)).ok())
            .flatten()
            .map(Arc::new),
    }
}

/// The saved copy of a chat. Reads the disk and decodes: call it off the UI
/// thread.
pub fn load_chat(server_id: &str, session_id: &str) -> Option<SessionBootstrapResponse> {
    if !shows_saved_copies() {
        return None;
    }
    let body = chat_body(server_id, session_id)?;
    let mut bootstrap = SessionService::decode_bootstrap(&body)
        .ok()
        .filter(|bootstrap| bootstrap.detail.header.id == session_id)?;
    // Whatever was running then says nothing about now.
    for turn in &mut bootstrap.detail.turns {
        if let Some(run) = turn.run.as_mut() {
            run.working = false;
        }
    }
    Some(bootstrap)
}

pub fn remove_chat(server_id: &str, session_id: &str) {
    recent_chats().retain(|chat| chat.server_id != server_id || chat.session_id != session_id);
    let path = chat_path(server_id, session_id);
    run_in_background(Box::new(move || {
        let _ = fs::remove_file(path);
    }));
}

pub fn remove_server(server_id: &str) {
    recent_chats().retain(|chat| chat.server_id != server_id);
    let directory = server_directory(server_id);
    run_in_background(Box::new(move || {
        let _ = fs::remove_dir_all(directory);
    }));
}

/// Drop the oldest chats past the limits.
fn prune() {
    let mut total = 0u64;
    let mut chats = Vec::new();
    let Ok(servers) = fs::read_dir(root()) else {
        return;
    };
    for server in servers.flatten() {
        for name in ["sessions.json", "projects.json", "catalog.json"] {
            total += fs::metadata(server.path().join(name)).map_or(0, |meta| meta.len());
        }
        let Ok(files) = fs::read_dir(server.path().join("chats")) else {
            continue;
        };
        for file in files.flatten() {
            let Ok(meta) = file.metadata() else { continue };
            let saved_at = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            chats.push((saved_at, meta.len(), file.path()));
        }
    }
    chats.sort_by(|a, b| b.0.cmp(&a.0));
    for (index, (_, size, path)) in chats.into_iter().enumerate() {
        total += size;
        if index >= MAX_CHATS || total > MAX_TOTAL_BYTES {
            let _ = fs::remove_file(path);
            total -= size;
        }
    }
}
