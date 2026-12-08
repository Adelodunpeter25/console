//! The built-in browser's in-process history source (from `browser_state.rs`).
//!
//! The app loads the persisted store at startup and after import; the browser
//! view reads suggestions from here at render, so no history state needs to be
//! plumbed through panes and tabs.

use std::sync::{Arc, LazyLock, RwLock};

use console_core::browser_history::{BrowserHistory, BrowserHistoryEntry};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistorySuggestion {
    pub url: String,
    pub title: String,
}

pub static HISTORY: LazyLock<RwLock<Arc<BrowserHistory>>> =
    LazyLock::new(|| RwLock::new(Arc::new(BrowserHistory::default())));

/// Replace the in-memory copy (startup load, after an import).
pub fn init_history(history: BrowserHistory) {
    if let Ok(mut slot) = HISTORY.write() {
        *slot = Arc::new(history);
    }
}

/// Re-read the persisted store from disk.
pub fn reload_from_disk() {
    init_history(BrowserHistory::default());
}

pub fn history_len() -> usize {
    HISTORY.read().map(|h| h.len()).unwrap_or(0)
}

/// Record a title-only update for an existing entry (no count change).
pub fn record_title(url: &str, title: &str) {
    let Ok(loaded) = HISTORY.read() else {
        return;
    };
    let mut history = (**loaded).clone();
    history.set_title(url, title);
    drop(loaded);
    console_core::browser_history::save(&history);
    init_history(history);
}

/// Top omnibox suggestions for a query.
pub fn suggest(query: &str, limit: usize) -> Vec<HistorySuggestion> {
    HISTORY
        .read()
        .map(|h| {
            h.suggest(query, limit)
                .into_iter()
                .map(|entry| HistorySuggestion {
                    url: entry.url,
                    title: entry.title,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Record one visit: merged in memory and persisted. Cheap enough to call
/// per navigation.
pub fn record_visit(url: &str, title: &str) {
    let Ok(loaded) = HISTORY.read() else {
        return;
    };
    let mut history = (**loaded).clone();
    history.record_visit(url, title);
    drop(loaded);
    console_core::browser_history::save(&history);
    init_history(history);
}

/// Merge imported Chrome history entries into the store, then reload.
pub fn merge_history(entries: &[BrowserHistoryEntry]) {
    let mut merged = BrowserHistory::default();
    merged.merge_chrome(entries);
    console_core::browser_history::save(&merged);
    init_history(merged);
}
