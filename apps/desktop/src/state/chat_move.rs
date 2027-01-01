//! Moving a chat to another server: the dialog that starts it, following a
//! move until it is done, and what is known about chats that moved.
//!
//! The server the chat is on does the work. Closing the dialog, or the app,
//! changes nothing about a move that has started.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use console_core::ConsoleClient;
use console_core::services::{
    ChatMove, MoveModel, MoveProvider, MoveServer, MoveState, MoveStatus, MovedChat, cancel_move,
    RemoteAccessStatus, move_options, move_status, moved_chats, refusal_code, remote_access,
    start_move, unlock_moved_chat,
};
use gpui::{App, Context, Window};

use super::ConsoleDesktopApp;

gpui::actions!(console_move_chat, [MoveChatClose]);
pub const MOVE_CHAT_CONTEXT: &str = "ConsoleMoveChat";

const POLL_EVERY: Duration = Duration::from_secs(1);

/// What the move dialog shows.
pub(crate) enum MoveStep {
    /// Waiting for an answer; the text says for what.
    Busy(String),
    /// There is nothing to choose; the text says why.
    Notice(String),
    Pick {
        servers: Vec<MoveServer>,
        /// Why the chat cannot move right now, or "".
        blocked: String,
    },
    /// The new server lacks the chat's model.
    Model {
        server: MoveServer,
        providers: Vec<MoveProvider>,
    },
    /// The move is big enough to ask first.
    Large {
        server: MoveServer,
        size: u64,
    },
    /// Under way; the numbers are in [`ChatMoves::running`].
    Running,
    Done(MovedChat),
}

pub(crate) struct MoveDialog {
    pub chat_id: String,
    pub step: MoveStep,
    pub error: Option<String>,
    /// The model picked for the new server, kept for a move that asks again.
    model: Option<MoveModel>,
    /// The other server went silent at the very end, so cancelling cannot tell
    /// where the chat is active.
    pub undecided: bool,
    /// Only the reply to the newest request may change the dialog.
    ticket: u64,
}

#[derive(Default)]
pub(crate) struct ChatMoves {
    /// Servers whose chats can move.
    servers: HashSet<String>,
    /// Old chats that moved, by the server they were on and their id.
    moved: HashMap<String, HashMap<String, MovedChat>>,
    /// Moves under way, by chat.
    running: HashMap<String, ChatMove>,
    /// Chats a loop is following. It ends by itself once the move does.
    watched: HashSet<String>,
    /// Chats on screen being replaced by the one they became.
    replacing: HashSet<String>,
    /// Chats being asked about because another device may be moving them.
    asking: HashSet<String>,
    pub dialog: Option<MoveDialog>,
    last_ticket: u64,
}

impl ChatMoves {
    pub(crate) fn forget_server(&mut self, env_id: &str) {
        self.servers.remove(env_id);
        self.moved.remove(env_id);
    }

    pub(crate) fn running(&self, chat_id: &str) -> Option<&ChatMove> {
        self.running.get(chat_id)
    }

    pub(crate) fn is_replacing(&self, chat_id: &str) -> bool {
        self.replacing.contains(chat_id)
    }

    fn store_moved(&mut self, env_id: &str, list: Vec<MovedChat>) {
        self.moved.insert(
            env_id.to_string(),
            list.into_iter()
                .map(|moved| (moved.session_id.clone(), moved))
                .collect(),
        );
    }

    pub(crate) fn moved_on(&self, env_id: &str, chat_id: &str) -> Option<&MovedChat> {
        self.moved.get(env_id)?.get(chat_id)
    }

    /// Names of the servers this server's old chats went to, by old id.
    pub(crate) fn moved_names(&self, env_id: &str) -> HashMap<String, String> {
        self.moved
            .get(env_id)
            .into_iter()
            .flatten()
            .filter(|(_, moved)| !moved.pending)
            .map(|(id, moved)| (id.clone(), moved.server_name.clone()))
            .collect()
    }

    /// The dialog, when it is open for this chat.
    fn dialog_for(&mut self, chat_id: &str) -> Option<&mut MoveDialog> {
        self.dialog
            .as_mut()
            .filter(|dialog| dialog.chat_id == chat_id)
    }

    /// Show a step that waits for a request, and return the request's ticket.
    fn wait(&mut self, chat_id: &str, text: &str) -> u64 {
        self.last_ticket += 1;
        let ticket = self.last_ticket;
        if let Some(dialog) = self.dialog_for(chat_id) {
            dialog.step = MoveStep::Busy(text.to_string());
            dialog.error = None;
            dialog.ticket = ticket;
        }
        ticket
    }

    /// The dialog, when `ticket` is still its newest request.
    fn answered(&mut self, ticket: u64) -> Option<&mut MoveDialog> {
        self.dialog
            .as_mut()
            .filter(|dialog| dialog.ticket == ticket)
    }
}

/// How the dialog and the chat describe a move under way, and how far it is.
pub(crate) fn move_progress(m: &ChatMove) -> (String, Option<f32>) {
    let name = &m.server_name;
    match m.state {
        MoveState::Sending if m.total_bytes > 0 => {
            let sent = m.sent_bytes.min(m.total_bytes);
            (
                format!(
                    "Sending to {name}: {} of {}",
                    console_ui::format_bytes(sent),
                    console_ui::format_bytes(m.total_bytes)
                ),
                Some(sent as f32 / m.total_bytes as f32),
            )
        }
        MoveState::Sending => (format!("Sending to {name}…"), None),
        MoveState::Unpacking => (format!("Setting up on {name}…"), None),
        MoveState::Finishing if !m.waiting.is_empty() => (m.waiting.clone(), None),
        MoveState::Finishing => ("Finishing…".to_string(), None),
        _ => (format!("Preparing to move to {name}…"), None),
    }
}

impl ConsoleDesktopApp {
    fn env_client(env_id: &str) -> Option<ConsoleClient> {
        console_core::connections::shared().get(env_id)
    }

    /// Ask a server whether its chats can move, and which already did.
    pub(crate) fn refresh_chat_moves(&mut self, env_id: &str, cx: &mut Context<Self>) {
        let Some(client) = Self::env_client(env_id) else {
            return;
        };
        let env_id = env_id.to_string();
        cx.spawn(async move |entity, cx| {
            let (feature, moved) = futures::join!(
                remote_access(client.transport()),
                moved_chats(client.transport())
            );
            let _ = entity.update(cx, |this, cx| {
                this.apply_chat_moves(&env_id, feature, moved, cx)
            });
        })
        .detach();
    }

    pub(crate) fn apply_chat_moves(
        &mut self,
        env_id: &str,
        feature: anyhow::Result<Option<RemoteAccessStatus>>,
        moved: anyhow::Result<Option<Vec<MovedChat>>>,
        cx: &mut Context<Self>,
    ) {
        let Ok(moved) = moved else { return };
        if let Ok(feature) = feature {
            if feature.is_some() && moved.is_some() {
                self.chat_moves.servers.insert(env_id.to_string());
            } else {
                self.chat_moves.servers.remove(env_id);
            }
        }
        self.chat_moves
            .store_moved(env_id, moved.unwrap_or_default());
        cx.notify();
    }

    /// The chats whose menu offers a move.
    pub(crate) fn movable_sessions(&self) -> HashSet<String> {
        self.chat_moves
            .servers
            .iter()
            .filter_map(|env_id| Some((env_id, self.sessions_by_env.get(env_id)?)))
            .flat_map(|(env_id, list)| {
                let moved = self.chat_moves.moved.get(env_id);
                list.iter()
                    .filter(move |s| !moved.is_some_and(|moved| moved.contains_key(&s.id)))
                    .map(|s| s.id.clone())
            })
            .collect()
    }

    /// Where a chat went, when it moved and this is the old one.
    pub(crate) fn moved_chat(&self, chat_id: &str) -> Option<&MovedChat> {
        let env_id = self.env_id_for_session(chat_id)?;
        self.chat_moves.moved_on(&env_id, chat_id)
    }

    fn chat_is_on_screen(&self, chat_id: &str) -> bool {
        self.selected_session_id.as_deref() == Some(chat_id)
            || self.focused_session_id().as_deref() == Some(chat_id)
    }

    // ── The dialog ─────────────────────────────────────────────────────────

    pub(crate) fn open_move_chat(
        &mut self,
        chat_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let running = self.chat_moves.running.contains_key(&chat_id);
        self.chat_moves.dialog = Some(MoveDialog {
            chat_id: chat_id.clone(),
            step: MoveStep::Running,
            error: None,
            model: None,
            undecided: false,
            ticket: 0,
        });
        let focus = self.move_chat_focus.clone();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| window.focus(&focus, cx));
        });
        if !running {
            self.read_chat_move(chat_id, None, cx);
        }
        cx.notify();
    }

    /// Closing the dialog leaves a move that has started running.
    pub(crate) fn close_move_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_moves.dialog.take().is_some() {
            let focus = self.active_composer_input().read(cx).focus();
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    /// Ask where the chat stands and show that, together with what went wrong
    /// just before, if anything did.
    fn read_chat_move(&mut self, chat_id: String, error: Option<String>, cx: &mut Context<Self>) {
        let ticket = self.chat_moves.wait(&chat_id, "Looking for your servers…");
        let env_id = self.env_id_for_session(&chat_id).unwrap_or_default();
        let client = Self::env_client(&env_id);
        cx.spawn(async move |entity, cx| {
            let answer = match &client {
                Some(client) => move_status(client.transport(), &chat_id).await,
                None => Err(anyhow::anyhow!("This chat's server is not connected.")),
            };
            let _ = entity.update(cx, |this, cx| {
                if this.chat_moves.answered(ticket).is_none() {
                    return;
                }
                this.show_move_status(&env_id, &chat_id, answer, error, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn show_move_status(
        &mut self,
        env_id: &str,
        chat_id: &str,
        answer: anyhow::Result<Option<MoveStatus>>,
        mut error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let step = match answer {
            Err(failed) => MoveStep::Notice(error.take().unwrap_or_else(|| failed.to_string())),
            Ok(None) => {
                MoveStep::Notice("Update this chat's server to move its chats.".to_string())
            }
            Ok(Some(status)) => {
                if let Some(moved) = status.moved.filter(|moved| !moved.pending) {
                    MoveStep::Done(moved)
                } else {
                    match status.current {
                        Some(current) if current.is_running() => {
                            self.follow_move(env_id, chat_id, current, cx);
                            MoveStep::Running
                        }
                        Some(failed)
                            if failed.state == MoveState::Failed && failed.code == "large" =>
                        {
                            MoveStep::Large {
                                size: failed.size,
                                server: server_named(&status.servers, &failed),
                            }
                        }
                        current => {
                            if error.is_none() {
                                error = current
                                    .map(|failed| failed.error)
                                    .filter(|text| !text.is_empty());
                            }
                            MoveStep::Pick {
                                servers: status.servers,
                                blocked: if status.can_move {
                                    String::new()
                                } else {
                                    status.reason
                                },
                            }
                        }
                    }
                }
            }
        };
        if let Some(dialog) = self.chat_moves.dialog_for(chat_id) {
            dialog.step = step;
            dialog.error = error;
        }
    }

    /// The user picked a server: move there, or ask for a model first.
    pub(crate) fn pick_move_server(&mut self, server: MoveServer, cx: &mut Context<Self>) {
        self.check_move_server(server, false, cx);
    }

    fn check_move_server(&mut self, server: MoveServer, ask_model: bool, cx: &mut Context<Self>) {
        let Some(chat_id) = self.chat_moves.dialog.as_ref().map(|d| d.chat_id.clone()) else {
            return;
        };
        let ticket = self
            .chat_moves
            .wait(&chat_id, &format!("Checking {}…", server.name));
        let env_id = self.env_id_for_session(&chat_id).unwrap_or_default();
        let Some(client) = Self::env_client(&env_id) else {
            self.read_chat_move(chat_id, None, cx);
            return;
        };
        cx.spawn(async move |entity, cx| {
            let answer = move_options(client.transport(), &chat_id, &server.id).await;
            let _ = entity.update(cx, |this, cx| {
                let Some(dialog) = this.chat_moves.answered(ticket) else {
                    return;
                };
                match answer {
                    Ok(options) if options.model_available && !ask_model => {
                        dialog.model = None;
                        this.start_chat_move(server, None, false, cx);
                    }
                    Ok(options) => {
                        dialog.step = MoveStep::Model {
                            server,
                            providers: options
                                .providers
                                .into_iter()
                                .filter(|provider| !provider.models.is_empty())
                                .collect(),
                        };
                    }
                    Err(error) => this.read_chat_move(chat_id, Some(error.to_string()), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// `model` is None to keep what was picked before, if anything was.
    pub(crate) fn start_chat_move(
        &mut self,
        server: MoveServer,
        model: Option<MoveModel>,
        confirm_large: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.chat_moves.dialog.as_mut() else {
            return;
        };
        if model.is_some() {
            dialog.model = model;
        }
        let model = dialog.model.clone();
        let chat_id = dialog.chat_id.clone();
        let ticket = self.chat_moves.wait(&chat_id, "Starting…");
        let env_id = self.env_id_for_session(&chat_id).unwrap_or_default();
        let Some(client) = Self::env_client(&env_id) else {
            self.read_chat_move(chat_id, None, cx);
            return;
        };
        cx.spawn(async move |entity, cx| {
            let answer = start_move(
                client.transport(),
                &chat_id,
                &server.id,
                model.as_ref(),
                confirm_large,
            )
            .await;
            let _ = entity.update(cx, |this, cx| {
                match answer {
                    // Followed even when the dialog was closed meanwhile.
                    Ok(started) => {
                        this.follow_move(&env_id, &chat_id, started, cx);
                        if let Some(dialog) = this.chat_moves.dialog_for(&chat_id) {
                            dialog.step = MoveStep::Running;
                        }
                    }
                    Err(_) if this.chat_moves.answered(ticket).is_none() => {}
                    Err(error) if refusal_code(&error) == "model" => {
                        this.check_move_server(server, true, cx)
                    }
                    // A lost reply looks the same as a refusal here, so ask
                    // whether it is moving.
                    Err(error) => this.read_chat_move(chat_id, Some(error.to_string()), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn cancel_chat_move(&mut self, cx: &mut Context<Self>) {
        let Some(chat_id) = self.chat_moves.dialog.as_ref().map(|d| d.chat_id.clone()) else {
            return;
        };
        let env_id = self.env_id_for_session(&chat_id).unwrap_or_default();
        let Some(client) = Self::env_client(&env_id) else {
            return;
        };
        cx.spawn(async move |entity, cx| {
            let answer = cancel_move(client.transport(), &chat_id).await;
            let _ = entity.update(cx, |this, cx| {
                match answer {
                    // It had already happened: the loop following it says so.
                    Ok(Some(ended)) if ended.state == MoveState::Moved => {}
                    Ok(_) => {
                        this.chat_moves.running.remove(&chat_id);
                        if this.chat_moves.dialog_for(&chat_id).is_some() {
                            this.chat_moves.dialog = None;
                        }
                    }
                    Err(error) => {
                        if let Some(dialog) = this.chat_moves.dialog_for(&chat_id) {
                            dialog.undecided = refusal_code(&error) == "offline";
                            dialog.error = Some(error.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── Following a move ───────────────────────────────────────────────────

    fn follow_move(
        &mut self,
        env_id: &str,
        chat_id: &str,
        current: ChatMove,
        cx: &mut Context<Self>,
    ) {
        self.chat_moves.running.insert(chat_id.to_string(), current);
        cx.notify();
        if !self.chat_moves.watched.insert(chat_id.to_string()) {
            return;
        }
        let env_id = env_id.to_string();
        let chat_id = chat_id.to_string();
        cx.spawn(async move |entity, cx| {
            loop {
                cx.background_executor().timer(POLL_EVERY).await;
                // Looked up each time: the server may answer elsewhere by now.
                let answer = match Self::env_client(&env_id) {
                    Some(client) => move_status(client.transport(), &chat_id).await,
                    None => Ok(None),
                };
                let on = entity.update(cx, |this, cx| {
                    let on = this.apply_followed_move(&env_id, &chat_id, answer, cx);
                    if !on {
                        this.chat_moves.watched.remove(&chat_id);
                    }
                    cx.notify();
                    on
                });
                if !on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Returns whether the move is still under way.
    fn apply_followed_move(
        &mut self,
        env_id: &str,
        chat_id: &str,
        answer: anyhow::Result<Option<MoveStatus>>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.chat_moves.running.contains_key(chat_id) {
            // Cancelled here while the request was out.
            return false;
        }
        let status = match answer {
            Ok(Some(status)) => status,
            Ok(None) => {
                self.chat_moves.running.remove(chat_id);
                if self.chat_moves.dialog_for(chat_id).is_some() {
                    self.chat_moves.dialog = None;
                }
                return false;
            }
            // The move does not need this app, so just look again.
            Err(_) => return true,
        };
        if let Some(moved) = status.moved.as_ref().filter(|moved| !moved.pending) {
            let moved = moved.clone();
            self.finish_chat_move(env_id, moved, cx);
            return false;
        }
        if let Some(current) = status.current.as_ref()
            && (current.is_running() || current.state == MoveState::Moved)
        {
            self.chat_moves
                .running
                .insert(chat_id.to_string(), current.clone());
            return true;
        }
        self.chat_moves.running.remove(chat_id);
        let failed = status
            .current
            .as_ref()
            .filter(|current| current.state == MoveState::Failed)
            .map(|current| (current.server_name.clone(), current.error.clone()));
        if self.chat_moves.dialog_for(chat_id).is_some() {
            self.show_move_status(env_id, chat_id, Ok(Some(status)), None, cx);
        } else if let Some((server, error)) = failed {
            self.set_error_for_session(
                chat_id,
                format!("This chat was not moved to {server}: {error}"),
                cx,
            );
        }
        false
    }

    fn finish_chat_move(&mut self, env_id: &str, moved: MovedChat, cx: &mut Context<Self>) {
        let chat_id = moved.session_id.clone();
        self.chat_moves.running.remove(&chat_id);
        self.chat_moves
            .moved
            .entry(env_id.to_string())
            .or_default()
            .insert(chat_id.clone(), moved.clone());
        let on_screen = self.chat_is_on_screen(&chat_id);
        if let Some(dialog) = self.chat_moves.dialog_for(&chat_id) {
            if on_screen && moved.left.is_empty() {
                self.chat_moves.dialog = None;
            } else {
                dialog.step = MoveStep::Done(moved.clone());
                dialog.error = None;
            }
        }
        if on_screen {
            self.replace_moved_chat(env_id, moved, cx);
        }
    }

    /// A chat on screen was deleted on its server, or may have moved: show the
    /// chat it became, or close it when it is just gone.
    pub(crate) fn chat_on_screen_deleted(
        &mut self,
        env_id: &str,
        chat_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.chat_moves.is_replacing(chat_id) {
            return;
        }
        let client = Self::env_client(env_id).filter(|_| {
            self.chat_moves.servers.contains(env_id) && self.chat_is_on_screen(chat_id)
        });
        let Some(client) = client else {
            self.remove_session_from_server(env_id, chat_id, cx);
            return;
        };
        self.chat_moves.replacing.insert(chat_id.to_string());
        let env_id = env_id.to_string();
        let chat_id = chat_id.to_string();
        cx.spawn(async move |entity, cx| {
            let answer = moved_chats(client.transport()).await;
            let _ = entity.update(cx, |this, cx| {
                if let Ok(Some(list)) = answer {
                    this.chat_moves.store_moved(&env_id, list);
                }
                let moved = this
                    .chat_moves
                    .moved_on(&env_id, &chat_id)
                    .filter(|moved| !moved.pending)
                    .cloned();
                this.chat_moves.running.remove(&chat_id);
                match moved {
                    Some(moved) => this.replace_moved_chat(&env_id, moved, cx),
                    None => {
                        this.chat_moves.replacing.remove(&chat_id);
                        this.remove_session_from_server(&env_id, &chat_id, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Open the new chat, then take the old one off the screen and the lists.
    fn replace_moved_chat(&mut self, env_id: &str, moved: MovedChat, cx: &mut Context<Self>) {
        self.chat_moves.replacing.insert(moved.session_id.clone());
        self.load_moved_chat(moved, Some(env_id.to_string()), cx);
    }

    /// The user asked for the chat an old one became.
    pub(crate) fn open_moved_chat(&mut self, moved: MovedChat, cx: &mut Context<Self>) {
        self.chat_moves.dialog = None;
        self.load_moved_chat(moved, None, cx);
        cx.notify();
    }

    fn load_moved_chat(
        &mut self,
        moved: MovedChat,
        replaces_on: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let target = format!("acct-{}", moved.server_id);
        let url = self.env_url(&target);
        cx.spawn(async move |entity, cx| {
            let header = match &url {
                Some(url) => {
                    let client = super::environments::client_for_env(&target, url).await;
                    client
                        .sessions
                        .header(&moved.chat_id)
                        .await
                        .map_err(|error| {
                            format!("Could not open it on {}: {error}", moved.server_name)
                        })
                }
                None => Err(format!(
                    "This app is not connected to {}. Open Settings > Account to check it.",
                    moved.server_name
                )),
            };
            let _ = entity.update(cx, |this, cx| {
                let wanted = replaces_on.is_none() || this.chat_is_on_screen(&moved.session_id);
                match header {
                    Ok(header) => {
                        this.upsert_session_header(&target, header, cx);
                        if wanted {
                            this.select_and_open_session(moved.chat_id.clone(), cx);
                        }
                    }
                    Err(error) => this.set_error(
                        format!("This chat moved to {}. {error}", moved.server_name),
                        cx,
                    ),
                }
                if let Some(env_id) = replaces_on {
                    this.chat_moves.replacing.remove(&moved.session_id);
                    this.remove_session_from_server(&env_id, &moved.session_id, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Something about a chat on screen changed: another device may be moving
    /// it.
    pub(crate) fn check_chat_move(&mut self, env_id: &str, chat_id: &str, cx: &mut Context<Self>) {
        if !self.chat_moves.servers.contains(env_id)
            || self.chat_moves.running.contains_key(chat_id)
            || self.is_session_running(chat_id)
            || !self.chat_is_on_screen(chat_id)
            || !self.chat_moves.asking.insert(chat_id.to_string())
        {
            return;
        }
        let client = Self::env_client(env_id);
        let env_id = env_id.to_string();
        let chat_id = chat_id.to_string();
        cx.spawn(async move |entity, cx| {
            let answer = match &client {
                Some(client) => move_status(client.transport(), &chat_id).await,
                None => Ok(None),
            };
            let _ = entity.update(cx, |this, cx| {
                this.chat_moves.asking.remove(&chat_id);
                if let Ok(Some(status)) = answer
                    && let Some(current) = status.current.filter(ChatMove::is_running)
                {
                    this.follow_move(&env_id, &chat_id, current, cx);
                }
            });
        })
        .detach();
    }

    // ── Using an old chat again ────────────────────────────────────────────

    /// Unlock an old chat. The server first makes sure that the new one is
    /// gone; when it cannot, the user decides.
    pub(crate) fn unlock_chat(
        &mut self,
        chat_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let env_id = self.env_id_for_session(&chat_id).unwrap_or_default();
        let Some(client) = Self::env_client(&env_id) else {
            return;
        };
        let server = self
            .chat_moves
            .running
            .get(&chat_id)
            .map(|current| current.server_name.clone())
            .or_else(|| {
                self.moved_chat(&chat_id)
                    .map(|moved| moved.server_name.clone())
            })
            .unwrap_or_else(|| "the other server".to_string());
        let entity = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let mut answer = unlock_moved_chat(client.transport(), &chat_id, false).await;
                if answer
                    .as_ref()
                    .is_err_and(|error| refusal_code(error) == "offline")
                {
                    let reply = cx.update(|window, cx| {
                        window.prompt(
                            gpui::PromptLevel::Warning,
                            &format!("{server} does not answer. Use this chat here anyway?"),
                            Some(&format!(
                                "If the chat still exists on {server}, you will have two copies that go separate ways."
                            )),
                            &["Use it here", "Cancel"],
                            cx,
                        )
                    });
                    let Ok(reply) = reply else { return };
                    if reply.await != Ok(0) {
                        return;
                    }
                    answer = unlock_moved_chat(client.transport(), &chat_id, true).await;
                }
                cx.update(|_, cx| {
                    let Some(app) = entity.upgrade() else { return };
                    app.update(cx, |this, cx| {
                        match answer {
                            Ok(()) => {
                                this.chat_moves.running.remove(&chat_id);
                                if let Some(moved) = this.chat_moves.moved.get_mut(&env_id) {
                                    moved.remove(&chat_id);
                                }
                                if this.chat_moves.dialog_for(&chat_id).is_some() {
                                    this.chat_moves.dialog = None;
                                }
                            }
                            Err(error) => {
                                let text = error.to_string();
                                match this.chat_moves.dialog_for(&chat_id) {
                                    Some(dialog) => dialog.error = Some(text),
                                    None => this.set_error_for_session(&chat_id, text, cx),
                                }
                            }
                        }
                        cx.notify();
                    });
                })
                .ok();
            })
            .detach();
    }
}

fn server_named(servers: &[MoveServer], current: &ChatMove) -> MoveServer {
    servers
        .iter()
        .find(|server| server.id == current.server_id)
        .cloned()
        .unwrap_or_else(|| MoveServer {
            id: current.server_id.clone(),
            name: current.server_name.clone(),
            allows: true,
            online: true,
        })
}

pub fn init(cx: &mut App) {
    cx.bind_keys([gpui::KeyBinding::new(
        "escape",
        MoveChatClose,
        Some(MOVE_CHAT_CONTEXT),
    )]);
}
