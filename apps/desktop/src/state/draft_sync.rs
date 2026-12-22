//! Server-synced chat drafts: composer text and mentions follow the chat
//! across devices. File comments are saved on their own, per project.
//!
//! Pull on open, push after a typing pause. The server keeps one draft per
//! chat and the newest `updated_at` wins, so every push carries the whole
//! draft (a removed comment or cleared text has to propagate) and a clear is
//! pushed as an empty draft rather than skipped. The floating composer's draft
//! also has a copy in the persistence store, the offline fallback for its
//! server pull; chat drafts are memory-only.

use std::time::Duration;

use console_proto::{ChatDraft, DraftMention};
use console_ui::ComposerMention;
use gpui::Context;

use super::app::ConsoleDesktopApp;
use super::floating_composer::FLOATING_KEY;
use super::types::{InMemoryDraft, InMemoryDraftMention};

/// Trailing delay before a draft goes to the server; typing bursts coalesce.
const DRAFT_PUSH_DEBOUNCE: Duration = Duration::from_millis(500);
/// Upper bound on the quit flush. Quit handlers run on the UI thread, so a
/// server that is slow or gone must not stall the exit.
const SHUTDOWN_DRAFT_FLUSH_TIMEOUT: Duration = Duration::from_millis(1500);

impl ConsoleDesktopApp {
    fn draft_push_generation(&self, session_id: &str) -> u64 {
        self.draft_push_generations
            .get(session_id)
            .copied()
            .unwrap_or(0)
    }

    pub(crate) fn schedule_draft_push(&mut self, session_id: String, cx: &mut Context<Self>) {
        let generation = {
            let next = self
                .draft_push_generation(session_id.as_str())
                .wrapping_add(1);
            self.draft_push_generations.insert(session_id.clone(), next);
            next
        };
        self.drafts_push_pending.insert(session_id.clone());
        cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(DRAFT_PUSH_DEBOUNCE).await;
            // Trailing debounce: a newer edit restarted the window (generation
            // moved on), so this task stands down and the newest one pushes.
            let superseded = cx.update(|cx| {
                entity.upgrade().is_some_and(|app| {
                    app.read(cx).draft_push_generation(session_id.as_str()) != generation
                })
            });
            if superseded {
                return;
            }
            let prepared = cx.update(|cx| {
                let app = entity.upgrade()?;
                app.update(cx, |this, _| {
                    this.drafts_push_pending.remove(&session_id);
                    let draft = this.build_server_draft(&session_id)?;
                    let client = this.client_for_draft_key(&session_id)?;
                    Some((client, draft))
                })
            });
            let Some((client, draft)) = prepared else {
                return;
            };
            // Offline or server error: log it and retry on the next edit/open
            // rather than dropping the picks silently.
            let response = match client.drafts.put(&draft).await {
                Ok(response) => response,
                Err(error) => {
                    log::warn!("Draft push failed for {session_id}: {error:#}");
                    return;
                }
            };
            if response.applied {
                return;
            }
            // Another device wrote later: take its draft instead of fighting it.
            if let Some(remote) = response.draft {
                cx.update(|cx| {
                    let Some(handle) = cx.active_window() else {
                        return;
                    };
                    let _ = handle.update(cx, |_, _window, cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| this.adopt_remote_draft(remote, cx));
                        }
                    });
                });
            }
        })
        .detach();
    }

    /// Best-effort push of every draft still held in memory, run synchronously
    /// from the quit handler. Detached debounce tasks cannot be awaited after
    /// quit starts, so this blocks the UI thread for at most
    /// [`SHUTDOWN_DRAFT_FLUSH_TIMEOUT`] while the app's Tokio runtime drives
    /// the requests. Both held drafts and queued clears are sent: a sent
    /// prompt's empty draft must reach the server too.
    pub(crate) fn flush_drafts_for_shutdown(&self) {
        let keys: std::collections::BTreeSet<&str> = self
            .drafts
            .keys()
            .map(String::as_str)
            .chain(self.drafts_push_pending.iter().map(String::as_str))
            .collect();
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            log::warn!("No Tokio runtime to flush drafts on exit");
            return;
        };
        let pushes: Vec<_> = keys
            .into_iter()
            .filter_map(|key| {
                let client = self.client_for_draft_key(key)?;
                let draft = self.build_server_draft(key)?;
                Some((client, draft))
            })
            .collect();
        if pushes.is_empty() {
            return;
        }

        let (tx, rx) = std::sync::mpsc::channel();
        let count = pushes.len();
        for (client, draft) in pushes {
            let tx = tx.clone();
            runtime.spawn(async move {
                if let Err(error) = client.drafts.put(&draft).await {
                    log::debug!("Failed to flush draft on exit: {error:#}");
                }
                let _ = tx.send(());
            });
        }
        drop(tx);

        let deadline = std::time::Instant::now() + SHUTDOWN_DRAFT_FLUSH_TIMEOUT;
        for _ in 0..count {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() || rx.recv_timeout(remaining).is_err() {
                log::warn!("Timed out flushing drafts on exit");
                break;
            }
        }
    }

    /// Drop the floating composer's draft everywhere it may have been stored.
    ///
    /// The card's draft belongs to whichever server it was opened on, and a
    /// launch can move the starting server while the chat is created on
    /// another one. One tombstone can then land beside the text instead of on
    /// it, so every configured server gets one and the next open cannot pull
    /// the sent prompt back.
    pub(crate) fn clear_floating_draft(&mut self, cx: &mut Context<Self>) {
        // The sent prompt's picks stay: only the text is dropped, so the next
        // card still opens on the same project/model. Keeping the choices in
        // the tombstone also stops this device re-adopting its own sent text
        // from a stale server copy as fresh choices.
        let choices = self
            .drafts
            .get(FLOATING_KEY)
            .and_then(|draft| draft.floating.clone());
        self.drafts.remove(FLOATING_KEY);
        self.sidebar_draft_ids.remove(FLOATING_KEY);
        // Stand down any debounced push armed by the last keystrokes: it
        // rebuilds its draft (and timestamp) when it fires, so without this
        // it would land after the tombstone and resurrect the sent prompt.
        let generation = self
            .draft_push_generations
            .get(FLOATING_KEY)
            .copied()
            .unwrap_or(0)
            .wrapping_add(1);
        self.draft_push_generations
            .insert(FLOATING_KEY.to_string(), generation);
        self.drafts_push_pending.remove(FLOATING_KEY);
        let mut clients: Vec<_> = self
            .environments
            .iter()
            .map(|env| self.client_for_server(&env.id))
            .collect();
        if clients.is_empty()
            && let Some(client) = self.client_for_draft_key(FLOATING_KEY)
        {
            clients.push(client);
        }
        if clients.is_empty() {
            return;
        }
        let draft = ChatDraft {
            session_id: FLOATING_KEY.to_string(),
            text: String::new(),
            mentions: Vec::new(),
            comments: Vec::new(),
            updated_at: chrono::Utc::now().timestamp_millis(),
            floating: choices,
        };
        cx.spawn(async move |_, _| {
            for client in clients {
                // One failed put used to leave the sent prompt on that server
                // forever, where the next open pulled it straight back.
                for attempt in 0..3 {
                    match client.drafts.put(&draft).await {
                        Ok(_) => break,
                        Err(error) => {
                            log::warn!(
                                "Clearing the sent floating draft failed (attempt {}): {error:#}",
                                attempt + 1
                            );
                            if attempt < 2 {
                                tokio::time::sleep(Duration::from_millis(300)).await;
                            }
                        }
                    }
                }
            }
        })
        .detach();
    }

    /// The pane whose chat is `session_id`, preferring the focused one.
    pub(crate) fn pane_showing_session(&self, session_id: &str) -> Option<String> {
        if let Some(active) = self.active_pane_id.as_deref()
            && self.active_session_for_pane(active).as_deref() == Some(session_id)
        {
            return Some(active.to_string());
        }
        self.workspace_root
            .leaves()
            .into_iter()
            .find(|leaf| self.active_session_for_pane(&leaf.id).as_deref() == Some(session_id))
            .map(|leaf| leaf.id.clone())
    }

    /// The draft as the server stores it. `None` when the chat has no local draft state to push.
    fn build_server_draft(&self, session_id: &str) -> Option<ChatDraft> {
        let local = self.drafts.get(session_id);
        Some(ChatDraft {
            session_id: session_id.to_string(),
            text: local.map(|draft| draft.prompt.clone()).unwrap_or_default(),
            mentions: local
                .map(|draft| {
                    draft
                        .mentions
                        .iter()
                        .map(|mention| DraftMention {
                            start: mention.start as u32,
                            end: mention.end as u32,
                            path: mention.path.clone(),
                            label: mention.label.clone().unwrap_or_default(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            comments: Vec::new(),
            updated_at: chrono::Utc::now().timestamp_millis(),
            floating: local.and_then(|draft| draft.floating.clone()),
        })
    }

    /// Adopt the draft bundled in a session bootstrap response, if any.
    pub(crate) fn adopt_bootstrap_draft(
        &mut self,
        remote: Option<ChatDraft>,
        cx: &mut Context<Self>,
    ) {
        if let Some(remote) = remote {
            self.adopt_remote_draft(remote, cx);
        }
    }

    /// Apply a server draft if it is newer than what this device holds.
    /// Never touches a draft the user has edited since it was requested:
    /// those edits stamp a newer local time.
    fn adopt_remote_draft(&mut self, remote: ChatDraft, cx: &mut Context<Self>) {
        let session_id = remote.session_id.clone();
        // A push is queued, so this device has edits the server has not seen
        // yet; adopting now would overwrite them.
        if self.drafts_push_pending.contains(&session_id) {
            return;
        }
        let local_ms = self
            .drafts
            .get(&session_id)
            .map(|draft| draft.updated_at)
            .unwrap_or(0);
        if remote.updated_at <= local_ms {
            return;
        }

        let mentions: Vec<ComposerMention> = remote
            .mentions
            .iter()
            .map(|mention| ComposerMention {
                range: mention.start as usize..mention.end as usize,
                path: mention.path.clone(),
                label: mention.label.clone(),
            })
            .collect();

        let attachments = self
            .drafts
            .get(&session_id)
            .map(|draft| draft.attachments.clone())
            .unwrap_or_default();
        let annotations = self
            .drafts
            .get(&session_id)
            .map(|draft| draft.annotations.clone())
            .unwrap_or_default();
        if remote.text.trim().is_empty()
            && attachments.is_empty()
            && annotations.is_empty()
            && remote.floating.is_none()
        {
            self.drafts.remove(&session_id);
            self.sidebar_draft_ids.remove(&session_id);
        } else {
            self.drafts.insert(
                session_id.clone(),
                InMemoryDraft {
                    prompt: remote.text.clone(),
                    updated_at: remote.updated_at,
                    mentions: remote
                        .mentions
                        .iter()
                        .map(|mention| InMemoryDraftMention {
                            start: mention.start as usize,
                            end: mention.end as usize,
                            path: mention.path.clone(),
                            label: Some(mention.label.clone()),
                        })
                        .collect(),
                    context_files: console_shared::composer::mentions::context_file_paths(
                        &mentions,
                    ),
                    attachments,
                    annotations,
                    floating: remote.floating.clone(),
                },
            );
            if session_id != FLOATING_KEY
                && !remote.text.trim().is_empty()
                && self.pane_showing_session(&session_id).is_none()
            {
                self.sidebar_draft_ids.insert(session_id.clone());
            }
        }

        if session_id == FLOATING_KEY {
            if self.floating_composer.open {
                self.restore_floating_stash(cx);
            }
            cx.notify();
            return;
        }

        let Some(pane_id) = self.pane_showing_session(&session_id) else {
            cx.notify();
            return;
        };
        let composer = self.composer_for_pane(&pane_id);
        let context_files = console_shared::composer::mentions::context_file_paths(&mentions);
        // The draft usually just echoes this device's own last push; rewriting
        // the field then would only move the caret.
        if composer.read(cx).content() != remote.text.as_str() {
            composer.update(cx, |input, cx| {
                if remote.text.is_empty() {
                    input.clear(cx);
                } else {
                    input.set_content_with_mentions(remote.text.clone(), mentions, cx);
                }
                input.set_context_files(context_files);
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Fetch the synced floating composer draft from the server.
    pub(crate) fn pull_floating_draft(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client_for_draft_key(FLOATING_KEY) else {
            return;
        };
        cx.spawn(
            async move |entity, cx| match client.drafts.get(FLOATING_KEY).await {
                Ok(Some(remote)) => {
                    cx.update(|cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| this.adopt_remote_draft(remote, cx));
                        }
                    });
                }
                Ok(None) => {}
                Err(_) => {}
            },
        )
        .detach();
    }

    /// Refetch one chat's draft after another device changed it. A chat with
    /// no stored draft is left alone; a cleared one arrives as an empty draft.
    pub(crate) fn pull_remote_draft(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let Some(client) = self.client_for_draft_key(session_id) else {
            return;
        };
        let session_id = session_id.to_string();
        cx.spawn(async move |entity, cx| {
            if let Ok(Some(remote)) = client.drafts.get(&session_id).await {
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.adopt_remote_draft(remote, cx);
                            this.refresh_draft_session_ids(cx);
                        });
                    }
                });
            }
        })
        .detach();
    }

    /// Fetch the chats that have non-empty drafts, from every server, so the
    /// sidebar pencil shows for a chat on any of them. A server that does not
    /// answer is skipped and keeps its last marks out of this round only.
    ///
    /// Only ids for chats this device knows are kept: a draft left behind by
    /// a deleted chat on another device must not put a pencil on a row that
    /// has no draft.
    pub(crate) fn refresh_draft_session_ids(&mut self, cx: &mut Context<Self>) {
        let clients: Vec<console_core::ConsoleClient> = self
            .environments
            .iter()
            .map(|env| self.client_for_server(&env.id))
            .collect();
        cx.spawn(async move |entity, cx| {
            let mut all = std::collections::HashSet::new();
            let lists =
                futures::future::join_all(clients.iter().map(|client| client.drafts.list())).await;
            for ids in lists.into_iter().flatten() {
                all.extend(ids);
            }
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        all.retain(|id| {
                            this.find_session(id).is_some()
                                && this.pane_showing_session(id).is_none()
                                && !this.drafts_push_pending.contains(id)
                        });
                        if this.sidebar_draft_ids != all {
                            this.sidebar_draft_ids = all;
                            cx.notify();
                        }
                    });
                }
            });
        })
        .detach();
    }
}
