//! Server-wide event stream: one connection per server, so a change made on
//! another device lands here without polling and without a refetch on switch.
//!
//! Every frame carries a per-server sequence (resume cursor) and a per-entity
//! version (apply only if newer). Session events are adopted by fetching the
//! one header that changed; project events refetch that server's lists; a
//! `reset` means the cursor fell out of the server's ring (or the server
//! restarted) and the lists are refetched once.

use std::collections::HashSet;
use std::time::Duration;

use console_core::signals;
use console_core::types::session::session_list_item_from_header;
use console_core::{
    AutomationEvent, BusEvent, BusFrame, NotificationEvent, Prompt, ServerStatus,
    SessionDetailResponse, SessionHeader, SessionHeaderExt, SessionListItem, SessionPageOptions,
    WebhookEvent,
};
use console_shared::realtime::{
    accept_version, is_own_origin, message_session_id, next_retry_delay_ms,
};
use futures_util::StreamExt;
use gpui::{AsyncApp, Context, Task};
use std::rc::Rc;

use super::ConsoleDesktopApp;

/// Most drops are over at once, so the first retry is nearly immediate; the
/// doubling comes from `console_shared::realtime`.
const BUS_RECONNECT_BASE: Duration = Duration::from_millis(250);
/// Nothing tells the desktop that the network is back, so it keeps asking.
const BUS_RECONNECT_MAX: Duration = Duration::from_secs(10);
/// A stream that ends sooner than this does not reset the delay, or a server
/// that accepts and then hangs up would be asked several times a second.
const BUS_STABLE_AFTER: Duration = Duration::from_secs(10);
/// A run touches its chat many times a second; one fetch covers the burst.
const HEADER_REFRESH_DELAY: Duration = Duration::from_millis(400);
const QUESTION_SYNC_GRACE: Duration = Duration::from_secs(2);

/// Everything replayed arrives right after the stream opens.
const REPLAY_WINDOW: Duration = Duration::from_secs(10);

/// Wait before the next connection attempt, but not past the computer waking.
/// True when it woke.
pub(crate) async fn retry_delay(
    delay: Duration,
    wakes: &mut tokio::sync::watch::Receiver<u64>,
    cx: &AsyncApp,
) -> bool {
    let timer = cx.background_executor().timer(delay);
    let woke = std::pin::pin!(wakes.changed());
    matches!(
        futures::future::select(woke, timer).await,
        futures::future::Either::Left(_)
    )
}

impl ConsoleDesktopApp {
    /// Keep one bus stream open per saved server. A stream starts as soon as
    /// the server is saved, including before any list fetch has produced a
    /// cursor: a server that was down at launch connects when it comes back
    /// and fetches its lists from there. A stream is replaced when the
    /// address changes and dropped when the server is removed.
    pub(crate) fn sync_bus_streams(&mut self, cx: &mut Context<Self>) {
        // The first reconcile waits for the minimal startup fetch, so the
        // first stream connect carries a token instead of flashing
        // Unauthorized. Mirrors the Android event-bus gate.
        if !super::account::startup_is_ready() {
            cx.spawn(async move |entity, cx| {
                super::account::await_startup_ready().await;
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.sync_bus_streams(cx);
                        });
                    }
                });
            })
            .detach();
            return;
        }
        let wanted: std::collections::HashMap<String, String> = self
            .environments
            .iter()
            .map(|e| (e.id.clone(), e.url.clone()))
            .collect();
        self.bus_streams
            .retain(|id, (url, _)| wanted.get(id) == Some(url));

        let active: HashSet<String> = wanted.keys().cloned().collect();
        self.bus_cursors.retain(|id, _| active.contains(id));
        self.bus_versions
            .retain(|(server, _, _), _| active.contains(server));

        for (env_id, url) in wanted {
            if self.bus_streams.contains_key(&env_id) {
                continue;
            }
            let task = self.spawn_bus_stream(env_id.clone(), url.clone(), cx);
            self.bus_streams.insert(env_id, (url, task));
        }
    }

    fn spawn_bus_stream(&self, env_id: String, url: String, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |entity, cx| {
            let mut backoff = BUS_RECONNECT_BASE;
            let mut wakes = console_core::utils::wake::subscribe();
            loop {
                // Re-read the device id each attempt: a server that was
                // unpaired when its stream started must not keep skipping (or
                // failing to skip) echoes from the pairing it got later.
                let device_id = crate::persistence::load_server_auth(&url)
                    .map(|auth| auth.device_id)
                    .filter(|id| !id.is_empty());
                let since = cx.update(|cx| {
                    entity
                        .upgrade()
                        .and_then(|app| app.read(cx).bus_cursors.get(&env_id).copied())
                });
                // Replay looks like live frames, but an own-origin replay must
                // still be applied, because the local state it would have
                // echoed may never have seen it (the stream died while
                // disconnected).
                let resumed = since.is_some();
                let client = super::environments::client_for_env(&env_id, &url).await;
                let connections = console_core::connections::shared();

                let mut connected = false;
                match client.events.stream(since).await {
                    Ok(mut stream) => {
                        connected = true;
                        console_core::utils::sync_log::note(format!("events {env_id}: connected, resuming from {since:?}"));
                        let opened_at = std::time::Instant::now();
                        let _ = cx.update(|cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, cx| {
                                    if this.is_window_active {
                                        connections.mark_online(&env_id);
                                    }
                                    // The old per-feature streams sent an
                                    // initial snapshot on connect; keep that
                                    // contract for ports, automations, webhooks,
                                    // and suggestions the bus does not replay.
                                    this.sync_probe_state(&env_id);
                                    this.refresh_server_extras(&env_id, cx);
                                    this.ensure_catalog(&env_id, cx);
                                    this.reload_open_suggestions(cx);
                                    this.retry_missed_refreshes(&env_id, cx);
                                    this.push_unsynced_drafts(&env_id, cx);
                                    // No cursor means no list has landed for
                                    // this server yet (it was down at launch).
                                    // Fetch it now; the stream is already open
                                    // from here on, so nothing after this is
                                    // missed.
                                    // One already on its way counts too.
                                    if !this.bus_cursors.contains_key(&env_id)
                                        && !this.session_reload_inflight.contains(&env_id)
                                    {
                                        this.load_environment_sessions(env_id.clone(), cx);
                                    }
                                    // The probe state may have just flipped to
                                    // Online; repaint so the sidebar clears.
                                    cx.notify();
                                });
                            }
                        });
                        // Asked while the connection is good: it decides later
                        // whether a prompt lost on a bad one may be resent.
                        let runs = client.runs.clone();
                        cx.spawn(async move |_| {
                            let _ = runs.supports_resend().await;
                        })
                        .detach();
                        // A connection that dies quietly ends the stream with
                        // an error: the reader counts the server's pings.
                        while let Some(frame) = stream.next().await {
                            match frame {
                                Ok(BusFrame::Event(event)) => {
                                    // Our own write already showed locally; skip
                                    // its echo but keep the cursor moving so a
                                    // reconnect does not replay it. Replayed
                                    // own-origin events were missed while
                                    // disconnected and must be applied.
                                    let replayed = resumed && opened_at.elapsed() < REPLAY_WINDOW;
                                    if !replayed
                                        && is_own_origin(
                                            event.origin.as_deref(),
                                            device_id.as_deref(),
                                        )
                                    {
                                        let _ = cx.update(|cx| {
                                            if let Some(app) = entity.upgrade() {
                                                app.update(cx, |this, _cx| {
                                                    this.advance_bus_cursor(&env_id, event.seq)
                                                });
                                            }
                                        });
                                        continue;
                                    }
                                    let _ = cx.update(|cx| {
                                        if let Some(app) = entity.upgrade() {
                                            app.update(cx, |this, cx| {
                                                this.handle_bus_event(&env_id, event, cx)
                                            });
                                        }
                                    });
                                }
                                Ok(BusFrame::Reset(reset)) => {
                                    console_core::utils::sync_log::note(format!("events {env_id}: server says events were missed; reloading lists"));
                                    let _ = cx.update(|cx| {
                                        if let Some(app) = entity.upgrade() {
                                            app.update(cx, |this, cx| {
                                                this.handle_bus_reset(&env_id, reset.seq, cx)
                                            });
                                        }
                                    });
                                }
                                Err(err) => {
                                    log::debug!("Event stream for {env_id} ended: {err}");
                                    console_core::utils::sync_log::note(format!("events {env_id}: dropped after {}s: {err:#}", opened_at.elapsed().as_secs()));
                                    break;
                                }
                            }
                        }
                        console_core::utils::sync_log::note(format!("events {env_id}: stream closed after {}s", opened_at.elapsed().as_secs()));
                        if opened_at.elapsed() >= BUS_STABLE_AFTER {
                            backoff = BUS_RECONNECT_BASE;
                        }
                    }
                    Err(err) => {
                        log::debug!("Event stream for {env_id} reconnecting: {err:#}");
                        console_core::utils::sync_log::note(format!("events {env_id}: could not connect, retrying in {}ms: {err:#}", backoff.as_millis()));
                        let active = cx.update(|cx| {
                            entity
                                .upgrade()
                                .is_some_and(|app| app.read(cx).is_window_active)
                        });
                        if active {
                            connections.note_stream_failure(&env_id, &err);
                        }
                    }
                }

                // A stream that had opened and then ended is a liveness
                // failure, not proof the server is down: the grace period
                // decides when it becomes Offline.
                let active = cx.update(|cx| {
                    entity
                        .upgrade()
                        .is_some_and(|app| app.read(cx).is_window_active)
                });
                if active && connected && connections.status(&env_id) != ServerStatus::Unauthorized
                {
                    connections.note_stream_lost(&env_id);
                }
                // Pull the connection's verdict into the probe state the
                // sidebar and Settings read, so the offline strip flips as
                // soon as the stream does instead of on the next list poll.
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.sync_probe_state(&env_id);
                            // A push may be missed from here on.
                            this.suggestions_from_bootstrap.clear();
                            cx.notify();
                        });
                    }
                });
                if retry_delay(backoff, &mut wakes, cx).await {
                    console_core::utils::sync_log::note(format!("events {env_id}: woke, reconnecting now"));
                    backoff = BUS_RECONNECT_BASE;
                    continue;
                }
                backoff = Duration::from_millis(next_retry_delay_ms(backoff.as_millis() as u64))
                    .min(BUS_RECONNECT_MAX);
            }
        })
    }

    pub(crate) fn advance_bus_cursor(&mut self, env_id: &str, seq: i64) {
        if let Some(next) =
            console_shared::cursors::advance(self.bus_cursors.get(env_id).copied(), Some(seq))
        {
            self.bus_cursors.insert(env_id.to_string(), next);
        }
    }

    fn accept_bus_version(&mut self, env_id: &str, entity: &str, id: &str, version: i64) -> bool {
        let key = (env_id.to_string(), entity.to_string(), id.to_string());
        if !accept_version(self.bus_versions.get(&key).copied(), version) {
            return false;
        }
        self.bus_versions.insert(key, version);
        true
    }

    fn handle_bus_event(&mut self, env_id: &str, event: BusEvent, cx: &mut Context<Self>) {
        self.advance_bus_cursor(env_id, event.seq);
        let id = event.id.clone();
        match event.entity.as_str() {
            "job" => signals::changed(signals::job(&id)),
            "mcp_server" => signals::changed(signals::mcp_server(&id)),
            "session" => {
                signals::changed(signals::session(&id));
                if !self.accept_bus_version(env_id, "session", &id, event.version) {
                    return;
                }
                if event.op == "deleted" {
                    self.chat_on_screen_deleted(env_id, &id, cx);
                    return;
                }
                let header = event
                    .data
                    .as_deref()
                    .and_then(|data| serde_json::from_str::<SessionHeader>(data).ok())
                    .filter(|header| header.id == id);
                match header {
                    Some(header) => {
                        self.bus_header_servers.insert(env_id.to_string());
                        self.apply_changed_header(env_id, header, cx);
                    }
                    None => self.refresh_session_header(env_id, &id, cx),
                }
                self.check_chat_move(env_id, &id, cx);
            }
            "session_pull_requests" => {
                // The link set changed for one session: refetch it so the
                // composer chips show the new PRs without reopening the chat.
                if !self.accept_bus_version(env_id, "session_pull_requests", &id, event.version) {
                    return;
                }
                self.load_session_pull_requests(id.to_string(), cx);
            }
            "session_file_changes" => {
                if self.accept_bus_version(env_id, "session_file_changes", &id, event.version) {
                    self.refresh_session_file_changes(&id, cx);
                }
            }
            "message" => {
                // The id is the message's; the chat to refresh rides in the
                // payload. Only an open chat is reloaded, and only while this
                // client is not streaming it, so a burst collapses into one
                // request and local streaming is never clobbered.
                if let Some(session_id) = event.data.as_deref().and_then(message_session_id)
                    && !self.settling_runs.contains(&session_id)
                {
                    self.refresh_open_session_transcript(&session_id, cx);
                }
            }
            "project" => {
                if self.accept_bus_version(env_id, "project", &id, event.version) {
                    self.load_environment_sessions(env_id.to_string(), cx);
                }
            }
            "notification" => {
                if let Some(data) = event.data.as_deref() {
                    match serde_json::from_str::<NotificationEvent>(data) {
                        Ok(notification) => {
                            self.handle_notification_event(env_id, notification, cx)
                        }
                        Err(err) => log::debug!("Bad notification payload: {err}"),
                    }
                }
            }
            "draft" => {
                if self.accept_bus_version(env_id, "draft", &id, event.version) {
                    self.pull_remote_draft(&id, cx);
                }
            }
            "port" => self.fetch_forwarded_ports_for_server(env_id, cx),
            "automation" => {
                if !self.accept_bus_version(env_id, "automation", &id, event.version) {
                    return;
                }
                if let Some(data) = event.data.as_deref() {
                    match serde_json::from_str::<AutomationEvent>(data) {
                        Ok(ev) => self.apply_automation_event(env_id, ev),
                        Err(err) => log::debug!("Bad automation payload: {err}"),
                    }
                }
            }
            "webhook" => {
                if !self.accept_bus_version(env_id, "webhook", &id, event.version) {
                    return;
                }
                if let Some(data) = event.data.as_deref() {
                    match serde_json::from_str::<WebhookEvent>(data) {
                        Ok(ev) => self.apply_webhook_event(env_id, ev),
                        Err(err) => log::debug!("Bad webhook payload: {err}"),
                    }
                }
            }
            "prompt" => {
                if !self.accept_bus_version(env_id, "prompt", &id, event.version) {
                    return;
                }
                let prompt = if event.op == "deleted" {
                    None
                } else {
                    match event.data.as_deref() {
                        Some(data) => match serde_json::from_str::<Prompt>(data) {
                            Ok(prompt) => Some(prompt),
                            Err(err) => {
                                log::debug!("Bad prompt payload: {err}");
                                return;
                            }
                        },
                        None => return,
                    }
                };
                self.apply_saved_prompt_event(env_id, &id, &event.op, prompt.clone(), cx);
                if self.settings_server_id().as_deref() == Some(env_id) {
                    if let Some(view) = self.settings_view.clone() {
                        let _ = view.update(cx, |view, cx| {
                            view.apply_prompt_event(&id, &event.op, prompt, cx)
                        });
                    }
                }
            }
            // Unknown entities are ignored: a newer server may publish kinds
            // this client does not understand yet.
            _ => {}
        }
        cx.notify();
    }

    fn handle_bus_reset(&mut self, env_id: &str, seq: i64, cx: &mut Context<Self>) {
        // The old cursor is meaningless after a restart or ring overflow.
        // Versions are dropped too so the refetched state wins.
        self.bus_cursors
            .insert(env_id.to_string(), console_shared::cursors::reset(seq));
        self.bus_versions
            .retain(|(server, _, _), _| server != env_id);
        self.load_environment_sessions(env_id.to_string(), cx);
        self.refresh_server_extras(env_id, cx);
        // The missed events are not coming, and the lists do not say that a
        // chat on screen has new messages.
        for session_id in self.shown_sessions(env_id) {
            self.refresh_open_session_transcript(&session_id, cx);
            self.refresh_session_file_changes(&session_id, cx);
        }
    }

    /// The chats on screen in any pane that live on this server.
    fn shown_sessions(&self, env_id: &str) -> HashSet<String> {
        self.workspace_root
            .leaves()
            .into_iter()
            .filter_map(|leaf| self.active_session_for_pane(&leaf.id))
            .filter(|id| self.env_id_for_session(id).as_deref() == Some(env_id))
            .collect()
    }

    fn retry_missed_refreshes(&mut self, env_id: &str, cx: &mut Context<Self>) {
        for session_id in self.shown_sessions(env_id) {
            if self.transcript_refresh_missed.remove(&session_id) {
                self.refresh_open_session_transcript(&session_id, cx);
            }
        }
    }

    /// Refetch the per-server state the bus does not carry as entities: the
    /// automation and webhook lists, and the forwarded ports (a bare `port`
    /// signal says only that the list changed).
    fn refresh_server_extras(&mut self, env_id: &str, cx: &mut Context<Self>) {
        let Some(url) = self.env_url(env_id) else {
            return;
        };
        let server_id = env_id.to_string();
        let request_url = url.clone();
        cx.spawn(async move |entity, cx| {
            let client = super::environments::client_for_env(&server_id, &request_url).await;
            let Some(extras) = batch_server_extras(&client).await else {
                // A server without /api/batch is asked one request at a time.
                let _ = cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.load_saved_prompts(server_id.clone(), cx);
                            this.refresh_chat_moves(&server_id, cx);
                        });
                    }
                });
                let (automations, webhooks, ports) = futures::join!(
                    client.automations.list(None),
                    client.webhooks.list(None),
                    client.ports.list(None)
                );
                apply_server_extras(&entity, &server_id, &url, automations, webhooks, ports, cx);
                return;
            };
            let ServerExtras {
                prompts,
                remote,
                moved,
                automations,
                webhooks,
                ports,
            } = extras;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if this.env_url(&server_id).as_deref() != Some(url.as_str()) {
                            return;
                        }
                        if let Ok(list) = prompts {
                            this.replace_saved_prompts(server_id.clone(), list, cx);
                        }
                        this.apply_chat_moves(&server_id, remote, moved, cx);
                    });
                }
            });
            apply_server_extras(&entity, &server_id, &url, automations, webhooks, ports, cx);
        })
        .detach();
    }

    /// Refetch one session's recorded file changes into whichever pane shows
    /// it, so turn chips and the pill totals land while the run is still going.
    /// A pane that is not showing the chat has nothing on screen to update.
    pub(crate) fn refresh_session_file_changes(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.pane_showing_session(session_id).is_none() {
            return;
        }
        if !self
            .file_changes_refresh_inflight
            .insert(session_id.to_string())
        {
            self.file_changes_refresh_queued
                .insert(session_id.to_string());
            return;
        }
        let client = self.client_for_session(session_id);
        let session_id = session_id.to_string();
        cx.spawn(async move |entity, cx| {
            let changes = client.sessions.get_changes_without_diff(&session_id).await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.file_changes_refresh_inflight.remove(&session_id);
                        if this.file_changes_refresh_queued.remove(&session_id) {
                            this.refresh_session_file_changes(&session_id, cx);
                        }
                        if let Ok(changes) = changes {
                            if let Some(pane_id) = this.pane_showing_session(&session_id) {
                                let mut paths = HashSet::new();
                                let mut additions: u32 = 0;
                                let mut deletions: u32 = 0;
                                for change in &changes {
                                    paths.insert(change.path.as_str());
                                    additions += change.additions;
                                    deletions += change.deletions;
                                }
                                let summary = console_core::FileChangeSummary {
                                    files: paths.len() as u32,
                                    additions,
                                    deletions,
                                };
                                let changes = Rc::from(changes);
                                this.transcript_for_pane(&pane_id).update(cx, |t, cx| {
                                    t.set_session_changes(changes, cx);
                                    t.set_file_change_summary(Some(summary), cx);
                                });
                                cx.notify();
                            }
                        }
                    });
                }
            });
        })
        .detach();
    }

    /// Reload an open chat from the server, then attach to its run stream if
    /// it is working. Used when another device changed a chat this window is
    /// already showing: the row alone is not enough.
    ///
    /// Only the active chat of a pane is refreshed, and never while this
    /// client is streaming it; the run stream owns an attached chat. The load
    /// deliberately does not report the chat read.
    pub(crate) fn refresh_open_session_transcript(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.is_session_running(session_id) || self.pane_showing_session(session_id).is_none() {
            return;
        }
        if !self
            .transcript_refresh_inflight
            .insert(session_id.to_string())
        {
            self.transcript_refresh_queued
                .insert(session_id.to_string());
            return;
        }
        let client = self.client_for_session(session_id);
        let session_id = session_id.to_string();
        cx.spawn(async move |entity, cx| {
            let detail = client
                .sessions
                .get(
                    &session_id,
                    Some(SessionPageOptions {
                        limit: Some(20),
                        before: None,
                    }),
                )
                .await;
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        match detail {
                            Ok(detail) => this.apply_refreshed_session(&session_id, detail, cx),
                            Err(err) => {
                                log::debug!("Failed to refresh open session {session_id}: {err:#}");
                                this.transcript_refresh_missed.insert(session_id.clone());
                            }
                        }
                        this.transcript_refresh_inflight.remove(&session_id);
                        if this.transcript_refresh_queued.remove(&session_id) {
                            this.refresh_open_session_transcript(&session_id, cx);
                        }
                    });
                }
            });
        })
        .detach();
    }

    fn apply_refreshed_session(
        &mut self,
        session_id: &str,
        detail: SessionDetailResponse,
        cx: &mut Context<Self>,
    ) {
        // An attach may have won the race while the request was in flight.
        // A run bound to another pane is the exception: this refresh is what
        // moves it here (see the attach below).
        let Some(pane_id) = self.pane_showing_session(session_id) else {
            return;
        };
        if self.is_session_running(session_id)
            && !self
                .run_attached_pane(session_id)
                .is_some_and(|pane| pane != pane_id.as_str())
        {
            return;
        }
        let has_more = detail.has_more;
        let next_cursor = detail.next_cursor;
        let working = detail.header.status == "working";
        self.apply_session_header_for_pane(&pane_id, &detail.header, cx);
        self.set_pagination_for_session(
            session_id,
            crate::state::pagination::SessionPaginationState {
                has_more,
                next_cursor,
                changes_partial: false,
            },
            cx,
        );
        self.transcript_for_pane(&pane_id).update(cx, |t, cx| {
            t.set_turns(detail.turns, cx);
            t.set_pagination(has_more, next_cursor);
        });
        self.refresh_turn_changes_for_pane(&pane_id, session_id, cx);
        self.load_session_pull_requests(session_id.to_string(), cx);
        // Same re-attach rule as a reopen: a run streaming into another pane
        // must move here, or this pane shows a snapshot of the run.
        let run_bound_elsewhere = self.is_session_running(session_id)
            && self
                .run_attached_pane(session_id)
                .is_some_and(|pane| pane != pane_id.as_str());
        if run_bound_elsewhere {
            self.set_session_running(session_id, None);
        }
        if working && (!self.is_session_running(session_id) || run_bound_elsewhere) {
            self.attach_session_run_for_pane(pane_id, session_id.to_string(), None, cx);
        }
        cx.notify();
    }

    /// Fetch one chat's header. A burst of changes to the same chat costs one
    /// request, and one more when it changed again meanwhile.
    pub(crate) fn refresh_session_header(
        &mut self,
        env_id: &str,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(url) = self.env_url(env_id) else {
            return;
        };
        let key = (env_id.to_string(), session_id.to_string());
        if let Some(changed_again) = self.session_header_refresh.get_mut(&key) {
            *changed_again = true;
            return;
        }
        self.session_header_refresh.insert(key.clone(), false);
        let request_url = url.clone();
        cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(HEADER_REFRESH_DELAY).await;
            // The request about to leave covers every change up to here.
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, _| {
                        this.session_header_refresh.insert(key.clone(), false);
                    });
                }
            });
            let (env_id, session_id) = &key;
            let client = super::environments::client_for_env(env_id, &request_url).await;
            let header = client.sessions.header(session_id).await;
            cx.update(|cx| {
                let Some(app) = entity.upgrade() else { return };
                app.update(cx, |this, cx| {
                    let changed_again = this.session_header_refresh.remove(&key).unwrap_or(false);
                    // Removed or re-pointed while the fetch was in flight.
                    if this.env_url(env_id).as_deref() != Some(url.as_str()) {
                        return;
                    }
                    match header {
                        Ok(header) => this.apply_changed_header(env_id, header, cx),
                        Err(err) => log::debug!("Failed to refresh session {session_id}: {err:#}"),
                    }
                    if changed_again {
                        this.refresh_session_header(env_id, session_id, cx);
                    }
                });
            });
        })
        .detach();
    }

    /// Adopt a header that changed on the server. A chat that became unread
    /// while the user is looking at it is reported read at once.
    fn apply_changed_header(
        &mut self,
        env_id: &str,
        header: SessionHeader,
        cx: &mut Context<Self>,
    ) {
        let session_id = header.id.clone();
        let seen_now = header.unread
            && header.status != "working"
            && self.is_window_active
            && self.pane_showing_session(&session_id).is_some();
        self.upsert_session_header(env_id, header, cx);
        if seen_now {
            self.force_session_read(&session_id, cx);
        }
    }

    pub(crate) fn upsert_session_header(
        &mut self,
        env_id: &str,
        header: SessionHeader,
        cx: &mut Context<Self>,
    ) {
        let item = session_list_item_from_header(&header);
        let id = item.id.clone();
        self.record_chat_server(&id, env_id);
        self.edit_server_sessions(env_id, |list| {
            if let Some(current) = list.iter().find(|s| s.id == id)
                && current.updated_at > item.updated_at
            {
                // A slower fetch answered after a newer one.
                return;
            }
            list.retain(|s| s.id != id);
            list.push(item);
            list.sort_by(|a, b| session_rank(b).cmp(&session_rank(a)));
        });

        let list = self.sessions_by_env.get(env_id).cloned();
        if let Some(list) = list
            && self.sync_session_titles_in_panes(&list)
        {
            self.persist_workspaces();
        }
        self.refresh_dock_badge();
        self.schedule_list_save(env_id, cx);
        self.sync_pending_question(&header.id, header.status == "needs_attention", cx);
        // A chat already on screen that just started working elsewhere should
        // (re)attach to the run stream, not wait for a reopen.
        if header.status == "working" {
            self.refresh_open_session_transcript(&header.id, cx);
        } else if self.is_session_running(&header.id) {
            self.reconcile_stale_running(&header.id, cx);
        }
        cx.notify();
    }

    /// A header and a question card disagreeing is not proof either way:
    /// headers travel apart from the run stream and can arrive out of order,
    /// and a question answered on another device may only show up here. Ask
    /// the server which questions are still open.
    fn sync_pending_question(&mut self, session_id: &str, open: bool, cx: &mut Context<Self>) {
        let has_card = self.pending_questions.contains_key(session_id);
        if has_card == open || (!has_card && self.pane_showing_session(session_id).is_none()) {
            return;
        }
        let client = self.client_for_session(session_id);
        let session_id = session_id.to_string();
        cx.spawn(async move |entity, cx| {
            // The run stream usually brings the same news within a moment.
            cx.background_executor().timer(QUESTION_SYNC_GRACE).await;
            let settled = cx.update(|cx| {
                entity.upgrade().is_none_or(|app| {
                    app.read(cx).pending_questions.contains_key(&session_id) == open
                })
            });
            if settled {
                return;
            }
            let bootstrap = match client.sessions.get_bootstrap(&session_id, None).await {
                Ok((bootstrap, _)) => bootstrap,
                Err(err) => {
                    log::debug!("Failed to check questions of {session_id}: {err:#}");
                    return;
                }
            };
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.apply_server_questions(&session_id, &bootstrap.pending_questions, cx);
                    });
                }
            });
        })
        .detach();
    }

    fn apply_server_questions(
        &mut self,
        session_id: &str,
        questions: &[console_proto::AskQuestionRequest],
        cx: &mut Context<Self>,
    ) {
        let unanswered = || {
            questions
                .iter()
                .filter(|q| !self.answered_question_ids.contains(&q.request_id))
        };
        let current = self.pending_questions.get(session_id);
        if current.is_some_and(|card| unanswered().any(|q| q.request_id == card.request_id)) {
            return;
        }
        let next = unanswered()
            .next()
            .map(console_core::AskQuestionRequest::from_proto);
        if current.is_none() && next.is_none() {
            return;
        }
        let restored = next.is_some();
        self.set_pending_question_for_session(session_id, next);
        self.clear_question_selected_for_session(session_id);
        self.clear_question_inputs_for_session(session_id, cx);
        if restored && let Some(pane_id) = self.pane_showing_session(session_id) {
            self.transcript_for_pane(&pane_id)
                .update(cx, |t, cx| t.pause_run_for_question(cx));
        }
        cx.notify();
    }

    /// The server says this chat is no longer working but the local run state
    /// still is: its run stream never delivered the end (a quiet connection
    /// drop), and nothing else clears it. Confirm with the server, then settle
    /// the chat the way the run loop would have.
    fn reconcile_stale_running(&mut self, session_id: &str, cx: &mut Context<Self>) {
        // A run started moments ago may not have reached the server yet, so a
        // "not working" header can be the previous run's late end event.
        const MIN_RUN_AGE_SECS: i64 = 10;
        // The run stream is its own connection and usually brings the end
        // itself, just behind this header.
        const STREAM_GRACE: Duration = Duration::from_secs(5);
        let Some(started_at) = self.running_sessions.get(session_id).copied() else {
            return;
        };
        if chrono::Utc::now().timestamp() - started_at < MIN_RUN_AGE_SECS
            || !self.queued_prompts_for_session(session_id).is_empty()
            || !self
                .transcript_refresh_inflight
                .insert(session_id.to_string())
        {
            return;
        }
        let run_token = self.current_run_token_for_session(session_id);
        let client = self.client_for_session(session_id);
        let session_id = session_id.to_string();
        cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(STREAM_GRACE).await;
            let stale = cx.update(|cx| {
                entity.upgrade().is_some_and(|app| {
                    let app = app.read(cx);
                    app.is_session_running(&session_id)
                        && app.current_run_token_for_session(&session_id) == run_token
                })
            });
            let detail = if stale {
                client
                    .sessions
                    .get(
                        &session_id,
                        Some(SessionPageOptions {
                            limit: Some(20),
                            before: None,
                        }),
                    )
                    .await
                    .ok()
            } else {
                None
            };
            let _ = cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.transcript_refresh_inflight.remove(&session_id);
                        if this.transcript_refresh_queued.remove(&session_id) {
                            this.refresh_open_session_transcript(&session_id, cx);
                        }
                        let Some(detail) = detail else {
                            return;
                        };
                        // A run waiting on a question is paused, not over.
                        if detail.header.status == "working"
                            || this.pending_questions.contains_key(&session_id)
                            || !this.is_session_running(&session_id)
                            || this.current_run_token_for_session(&session_id) != run_token
                        {
                            return;
                        }
                        this.set_session_running(&session_id, None);
                        this.run_last_seq.remove(&session_id);
                        this.apply_refreshed_session(&session_id, detail, cx);
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    pub(crate) fn remove_session_from_server(
        &mut self,
        env_id: &str,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        // Same handoff as a local delete: capture the neighbour before the
        // chat leaves the lists, so being shown it does not blank the pane.
        let was_selected = self.selected_session_id.as_deref() == Some(session_id);
        let replacement = (was_selected
            || self.focused_session_id().as_deref() == Some(session_id))
        .then(|| self.neighbour_session_id(session_id))
        .flatten();
        let closed = self.closed_chat(session_id);
        self.edit_server_sessions(env_id, |list| list.retain(|s| s.id != session_id));
        self.forget_session_caches(env_id, session_id);
        self.schedule_list_save(env_id, cx);
        self.sweep_dead_workspaces(Some(closed), cx);
        self.refresh_dock_badge();
        if was_selected
            && let Some(next_id) = replacement
            && self.selected_session_id.as_deref() != Some(next_id.as_str())
            && self
                .selected_session_id
                .as_deref()
                .is_none_or(|selected| selected == session_id)
            && self.sessions_iter().any(|session| session.id == next_id)
        {
            self.select_and_open_session(next_id, cx);
        }
        cx.notify();
    }
}

/// Sort rank matching the server's list: pinned first (most recently pinned),
/// then newest activity.
fn session_rank(session: &SessionListItem) -> (bool, i64, i64) {
    (
        session.pinned_at.is_some(),
        session.pinned_at.unwrap_or(0),
        session.sort_timestamp(),
    )
}

/// What a connect refetches from one server, read in one batch.
struct ServerExtras {
    prompts: anyhow::Result<Vec<Prompt>>,
    remote: anyhow::Result<Option<console_core::services::RemoteAccessStatus>>,
    moved: anyhow::Result<Option<Vec<console_core::services::MovedChat>>>,
    automations: anyhow::Result<Vec<console_core::Automation>>,
    webhooks: anyhow::Result<Vec<console_core::WebhookSubscription>>,
    ports: anyhow::Result<Vec<console_core::ForwardedPort>>,
}

/// None when the server has no `/api/batch`, or the batch itself failed.
async fn batch_server_extras(client: &console_core::ConsoleClient) -> Option<ServerExtras> {
    use console_core::services::batch::batch_get;
    let paths = [
        "/api/prompts",
        "/api/remote-servers",
        "/api/sessions/moved",
        "/api/automations",
        "/api/webhooks",
        "/api/ports",
    ]
    .map(String::from);
    let replies = batch_get(client.transport(), &paths).await.ok()??;
    let [prompts, remote, moved, automations, webhooks, ports] = replies.try_into().ok()?;
    Some(ServerExtras {
        prompts: prompts.data().await,
        remote: remote.json_if_found().await,
        moved: moved.data_if_found().await,
        automations: automations.data().await,
        webhooks: webhooks.data().await,
        ports: ports.data().await,
    })
}

fn apply_server_extras(
    entity: &gpui::WeakEntity<ConsoleDesktopApp>,
    server_id: &str,
    url: &str,
    automations: anyhow::Result<Vec<console_core::Automation>>,
    webhooks: anyhow::Result<Vec<console_core::WebhookSubscription>>,
    ports: anyhow::Result<Vec<console_core::ForwardedPort>>,
    cx: &AsyncApp,
) {
    let _ = cx.update(|cx| {
        if let Some(app) = entity.upgrade() {
            app.update(cx, |this, cx| {
                if this.env_url(server_id).as_deref() != Some(url) {
                    return;
                }
                if let Ok(list) = automations {
                    this.automations_by_server.insert(server_id.to_string(), list);
                }
                if let Ok(list) = webhooks {
                    this.webhooks_by_server.insert(server_id.to_string(), list);
                }
                if let Ok(list) = ports {
                    this.forwarded_ports_by_server
                        .insert(server_id.to_string(), Rc::from(list));
                }
                cx.notify();
            });
        }
    });
}
