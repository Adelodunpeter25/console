//! Detached background shells: per-session state fed by the run stream's
//! `backgroundWork*` events and the session's work list, plus the stop action
//! behind the chat's shells pill.
//!
//! Live output streaming for a selected shell went away with the Shells
//! inspector tab; the pill popover lists running shells and stops them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use console_core::{BackgroundWork, SubagentInfo};
use gpui::Context;

use super::ConsoleDesktopApp;

// App state is single-threaded; the token and its active flag are per session
// so a poll response from a cancelled chain cannot rewrite the shells pill.
thread_local! {
    static SHELL_POLL_TOKENS: RefCell<HashMap<String, (u64, bool)>> = RefCell::new(HashMap::new());
}

fn next_shell_poll_token(session_id: &str, active: bool) -> u64 {
    SHELL_POLL_TOKENS.with(|tokens| {
        let mut tokens = tokens.borrow_mut();
        let entry = tokens.entry(session_id.to_string()).or_insert((0, false));
        entry.0 = entry.0.wrapping_add(1);
        entry.1 = active;
        entry.0
    })
}

fn begin_shell_poll(session_id: &str) -> Option<u64> {
    let active = SHELL_POLL_TOKENS.with(|tokens| {
        tokens
            .borrow()
            .get(session_id)
            .is_some_and(|(_, active)| *active)
    });
    (!active).then(|| next_shell_poll_token(session_id, true))
}

fn cancel_shell_poll(session_id: &str) {
    next_shell_poll_token(session_id, false);
}

fn is_current_shell_poll(session_id: &str, token: u64) -> bool {
    SHELL_POLL_TOKENS.with(|tokens| tokens.borrow().get(session_id) == Some(&(token, true)))
}

fn finish_shell_poll(session_id: &str, token: u64) {
    if is_current_shell_poll(session_id, token) {
        cancel_shell_poll(session_id);
    }
}

/// Finished work never starts again, so a "running" record that arrives after
/// the finished one is only late.
fn newest_record(known: &[BackgroundWork], work: BackgroundWork) -> BackgroundWork {
    if work.status != "running" {
        return work;
    }
    known
        .iter()
        .find(|k| k.id == work.id && k.status != "running")
        .cloned()
        .unwrap_or(work)
}

/// The row for a subagent this window did not see start.
fn subagent_from_work(subagent_id: &str, work: &BackgroundWork) -> SubagentInfo {
    let text = |key: &str| work.metadata.get(key).cloned().unwrap_or_default();
    SubagentInfo {
        subagent_id: subagent_id.to_string(),
        parent_tool_call_id: work.parent_call_id.clone().unwrap_or_default(),
        name: text("name"),
        role: text("role"),
        // An older server keeps only the short line.
        prompt: work
            .metadata
            .get("full_prompt")
            .cloned()
            .unwrap_or_else(|| text("prompt")),
        current_turn: 1,
        status: "running".to_string(),
        ..Default::default()
    }
}

impl ConsoleDesktopApp {
    /// Fold one work record into the session's list (by id).
    pub(crate) fn upsert_background_work(
        &mut self,
        session_id: &str,
        work: BackgroundWork,
        cx: &mut Context<Self>,
    ) {
        let entry = self
            .session_background_work
            .entry(session_id.to_string())
            .or_insert_with(|| Rc::from([]));
        let work = newest_record(entry, work);
        super::types::rc_slice_edit(entry, |list| {
            match list.iter_mut().find(|w| w.id == work.id) {
                Some(existing) => *existing = work.clone(),
                None => list.push(work.clone()),
            }
        });
        self.sync_subagents(session_id, std::slice::from_ref(&work));
        let has_running = self
            .session_background_work
            .get(session_id)
            .is_some_and(|list| list.iter().any(|w| w.is_running_shell()));
        if has_running {
            self.poll_background_shells(session_id.to_string(), cx);
        } else {
            cancel_shell_poll(session_id);
        }
        cx.notify();
    }

    /// Bring the subagent rows in line with the server's work records. The rows
    /// are otherwise fed by the run stream, which closes with the parent's turn
    /// and never carries what an earlier run started.
    fn sync_subagents(&mut self, session_id: &str, work: &[BackgroundWork]) {
        let records: Vec<(&str, &BackgroundWork)> = work
            .iter()
            .filter(|w| w.kind == "subagent")
            .filter_map(|w| w.metadata.get("subagent_id").map(|id| (id.as_str(), w)))
            .collect();
        let known: &[SubagentInfo] = self
            .session_subagents
            .get(session_id)
            .map(|list| &list[..])
            .unwrap_or_default();
        let outdated = records.iter().any(|(id, w)| {
            let row = known.iter().find(|s| s.subagent_id == *id);
            if w.status == "running" {
                row.is_none()
            } else {
                row.is_some_and(|s| s.status == "running")
            }
        });
        if !outdated {
            return;
        }
        let rows = self
            .session_subagents
            .entry(session_id.to_string())
            .or_insert_with(|| Rc::from([]));
        super::types::rc_slice_edit(rows, |list| {
            for (id, w) in &records {
                let row = list.iter().position(|s| s.subagent_id == *id);
                match (w.status.as_str(), row) {
                    ("running", None) => list.push(subagent_from_work(id, w)),
                    ("running", Some(_)) | (_, None) => {}
                    ("completed" | "cancelled", Some(at)) => {
                        list.remove(at);
                    }
                    (_, Some(at)) => {
                        let s = &mut list[at];
                        s.status = "error".to_string();
                        if w.summary.is_some() {
                            s.summary = w.summary.clone();
                        }
                        if w.error.is_some() {
                            s.error = w.error.clone();
                        }
                    }
                }
            }
        });
    }

    /// Drop the running rows the server no longer knows. On an older server a
    /// subagent the parent waits for has no record, but it cannot outlive the
    /// turn.
    fn drop_lost_subagents(&mut self, session_id: &str, work: &[BackgroundWork]) {
        if self.is_session_running(session_id) {
            return;
        }
        let Some(rows) = self.session_subagents.get_mut(session_id) else {
            return;
        };
        let lost = |s: &SubagentInfo| {
            s.status == "running"
                && !work
                    .iter()
                    .any(|w| w.metadata.get("subagent_id") == Some(&s.subagent_id))
        };
        if rows.iter().any(lost) {
            super::types::rc_slice_edit(rows, |list| list.retain(|s| !lost(s)));
        }
    }

    /// The session's detached shells that are still running.
    pub(crate) fn running_shells_for_session(&self, session_id: &str) -> Vec<BackgroundWork> {
        self.session_background_work
            .get(session_id)
            .map(|list| {
                list.iter()
                    .filter(|w| w.is_running_shell())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Replace the session's work list with `list`, resuming shell polling
    /// when a detached shell is still running.
    pub(crate) fn apply_background_work(
        &mut self,
        session_id: String,
        list: Vec<BackgroundWork>,
        cx: &mut Context<Self>,
    ) {
        let known = self
            .session_background_work
            .get(&session_id)
            .cloned()
            .unwrap_or_else(|| Rc::from([]));
        let list: Vec<BackgroundWork> = list
            .into_iter()
            .map(|work| newest_record(&known, work))
            .collect();
        let has_running = list.iter().any(|w| w.is_running_shell());
        self.sync_subagents(&session_id, &list);
        self.drop_lost_subagents(&session_id, &list);
        self.session_background_work
            .insert(session_id.clone(), Rc::from(list));
        if has_running {
            self.poll_background_shells(session_id, cx);
        } else {
            cancel_shell_poll(&session_id);
        }
        cx.notify();
    }

    /// Load the session's work list so a reopened chat shows shells and
    /// subagents that were started before this window attached.
    pub(crate) fn load_background_work(&mut self, session_id: String, cx: &mut Context<Self>) {
        let client = self.client_for_session(&session_id);
        cx.spawn(async move |entity, cx| {
            let Ok(list) = client.runs.list_background_work(&session_id).await else {
                return;
            };
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.apply_background_work(session_id, list, cx);
                    });
                }
            });
        })
        .detach();
    }

    /// The server announces every status change on its event stream; this slow
    /// check only covers an announcement lost to a dropped connection.
    pub(crate) fn poll_background_shells(&mut self, session_id: String, cx: &mut Context<Self>) {
        let Some(token) = begin_shell_poll(&session_id) else {
            return;
        };
        let client = self.client_for_session(&session_id);
        cx.spawn(async move |entity, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(60))
                    .await;
                let Ok(list) = client.runs.list_background_work(&session_id).await else {
                    let keep_polling = cx.update(|_cx| {
                        entity.upgrade().is_some() && is_current_shell_poll(&session_id, token)
                    });
                    if !keep_polling {
                        break;
                    }
                    continue;
                };
                let has_running = list.iter().any(|w| w.is_running_shell());
                let keep_polling = cx.update(|cx| {
                    let Some(app) = entity.upgrade() else {
                        return false;
                    };
                    let mut keep = false;
                    app.update(cx, |this, cx| {
                        if !is_current_shell_poll(&session_id, token) {
                            return;
                        }
                        this.session_background_work
                            .insert(session_id.clone(), Rc::from(list));
                        cx.notify();
                        keep = has_running;
                        if !has_running {
                            finish_shell_poll(&session_id, token);
                        }
                    });
                    keep
                });
                if !keep_polling {
                    break;
                }
            }
        })
        .detach();
    }

    /// Stop one subagent and fold the server's cancelled record back in.
    pub(crate) fn stop_subagent(
        &mut self,
        session_id: String,
        subagent_id: &str,
        cx: &mut Context<Self>,
    ) {
        let work_id = self
            .session_background_work
            .get(&session_id)
            .and_then(|list| {
                list.iter().find(|w| {
                    w.metadata
                        .get("subagent_id")
                        .is_some_and(|id| id == subagent_id)
                })
            })
            .map(|w| w.id.clone());
        let Some(work_id) = work_id else {
            self.load_background_work(session_id, cx);
            return;
        };
        let client = self.client_for_session(&session_id);
        cx.spawn(async move |entity, cx| {
            let result = client
                .runs
                .cancel_background_work(&session_id, &work_id)
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| match result {
                        Ok(work) => this.upsert_background_work(&session_id, work, cx),
                        Err(_) => this.load_background_work(session_id, cx),
                    });
                }
            });
        })
        .detach();
    }

    /// Stop one detached shell and fold the server's cancelled record back in.
    pub(crate) fn stop_shell(
        &mut self,
        session_id: String,
        work_id: String,
        cx: &mut Context<Self>,
    ) {
        // Invalidate an in-flight poll before cancelling: its older work list
        // would otherwise put a stopped shell back on the pill.
        cancel_shell_poll(&session_id);
        let client = self.client_for_session(&session_id);
        cx.spawn(async move |entity, cx| {
            let result = client
                .runs
                .cancel_background_work(&session_id, &work_id)
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| match result {
                        Ok(work) => this.upsert_background_work(&session_id, work, cx),
                        Err(_) => this.poll_background_shells(session_id, cx),
                    });
                }
            });
        })
        .detach();
    }
}
