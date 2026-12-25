//!
//! The pane and main transcripts both wire image preview + file-link opens
//! with only the pane-id source differing. Centralizing the closures here
//! keeps the two call sites from drifting.

use console_ui::{chat::TranscriptView, markdown::file_status};
use gpui::WeakEntity;
use std::sync::Arc;

use super::ConsoleDesktopApp;

pub(crate) fn wire_preview_image(
    transcript: &mut TranscriptView,
    entity: WeakEntity<ConsoleDesktopApp>,
) {
    let preview_entity = entity.clone();
    let handler = move |image: std::sync::Arc<gpui::Image>,
                        _window: &mut gpui::Window,
                        cx: &mut gpui::App| {
        if let Some(app) = preview_entity.upgrade() {
            app.update(cx, |this, cx| {
                this.preview_image_data(image, cx);
            });
        }
    };
    // Workspace images in markdown/visual cards zoom through the same modal.
    console_ui::chat::set_workspace_image_preview(Some(std::sync::Arc::new(handler)));
    transcript.set_on_preview_image(move |image, _window, cx| {
        if let Some(app) = entity.upgrade() {
            app.update(cx, |this, cx| {
                this.preview_image_data(image, cx);
            });
        }
    });
}

/// Open a turn's changed-file chip as a diff tab in the pane's workspace.
pub(crate) fn wire_open_change_for_pane(
    transcript: &mut TranscriptView,
    entity: WeakEntity<ConsoleDesktopApp>,
    pane_id: String,
) {
    let load_entity = entity.clone();
    let load_pane_id = pane_id;
    transcript.set_load_diff(move |path, turn_index, cx| {
        load_change_diff(&load_entity, &load_pane_id, path, turn_index, cx)
    });
    transcript.set_on_open_change(move |path, turn_index, _window, cx| {
        if let Some(app) = entity.upgrade() {
            app.update(cx, |this, cx| {
                // The diff belongs beside the chat, like every other open, not
                // in the chat's own pane. The chat's session is still resolved
                // from `pane_id`. No diff body rides along: the tab fetches
                // the one file's parsed diff itself.
                let target = this.target_subtab_pane_id();
                this.open_diff_tab_with_text(&target, path, Some(turn_index), None, cx);
            });
        }
    });
}

pub(crate) fn wire_open_change_for_active_pane(
    transcript: &mut TranscriptView,
    entity: WeakEntity<ConsoleDesktopApp>,
) {
    let load_entity = entity.clone();
    transcript.set_load_diff(move |path, turn_index, cx| {
        let pane_id = load_entity
            .upgrade()
            .and_then(|app| app.read(cx).active_pane_id.clone())
            .unwrap_or_else(|| "pane-main".to_string());
        load_change_diff(&load_entity, &pane_id, path, turn_index, cx)
    });
    transcript.set_on_open_change(move |path, turn_index, _window, cx| {
        if let Some(app) = entity.upgrade() {
            app.update(cx, |this, cx| {
                // Route beside the pinned chat like every other open, not
                // into whichever pane happens to be active.
                let pane_id = this.target_subtab_pane_id();
                this.open_diff_tab_with_text(&pane_id, path, Some(turn_index), None, cx);
            });
        }
    });
}

/// Fetch one changed file's diff for the pane's session; `None` when the
/// pane has no session or the request fails.
fn load_change_diff(
    entity: &WeakEntity<ConsoleDesktopApp>,
    pane_id: &str,
    path: &str,
    turn_index: u32,
    cx: &mut gpui::App,
) -> gpui::Task<Option<console_core::ParsedDiff>> {
    let target = entity.upgrade().and_then(|app| {
        let app = app.read(cx);
        app.active_session_for_pane(pane_id)
            .map(|session_id| (app.client_for_session(&session_id), session_id))
    });
    let path = path.to_string();
    cx.spawn(async move |_cx| {
        let (client, session_id) = target?;
        client
            .sessions
            .get_change_diff_parsed(&session_id, &path, u64::from(turn_index))
            .await
            .ok()
    })
}

/// Fork the pane's session through the clicked assistant message.
pub(crate) fn wire_fork_for_pane(
    transcript: &mut TranscriptView,
    entity: WeakEntity<ConsoleDesktopApp>,
    pane_id: String,
) {
    transcript.set_on_fork(move |message_id, _window, cx| {
        if let Some(app) = entity.upgrade() {
            app.update(cx, |this, cx| {
                this.fork_session_for_pane(pane_id.clone(), message_id, cx);
            });
        }
    });
}

/// Cite the pane transcript's selection into the pane's composer.
pub(crate) fn wire_cite_for_pane(
    transcript: &mut TranscriptView,
    entity: WeakEntity<ConsoleDesktopApp>,
    pane_id: String,
) {
    transcript.set_on_cite(move |quote, window, cx| {
        if let Some(app) = entity.upgrade() {
            app.update(cx, |this, cx| {
                this.cite_quote_into_composer(&pane_id, &quote, window, cx);
            });
        }
    });
}

pub(crate) fn wire_cite_for_active_pane(
    transcript: &mut TranscriptView,
    entity: WeakEntity<ConsoleDesktopApp>,
) {
    transcript.set_on_cite(move |quote, window, cx| {
        if let Some(app) = entity.upgrade() {
            app.update(cx, |this, cx| {
                let pane_id = this
                    .visible_chat_pane_id()
                    .or_else(|| this.active_pane_id.clone())
                    .unwrap_or_else(|| "pane-main".to_string());
                this.cite_quote_into_composer(&pane_id, &quote, window, cx);
            });
        }
    });
}

pub(crate) fn wire_fork_for_active_pane(
    transcript: &mut TranscriptView,
    entity: WeakEntity<ConsoleDesktopApp>,
) {
    transcript.set_on_fork(move |message_id, _window, cx| {
        if let Some(app) = entity.upgrade() {
            app.update(cx, |this, cx| {
                let pane_id = this
                    .active_pane_id
                    .clone()
                    .unwrap_or_else(|| "pane-main".to_string());
                this.fork_session_for_pane(pane_id, message_id, cx);
            });
        }
    });
}

/// Install the server probe used by markdown file links. The most recently
/// wired pane supplies the client, which is the transcript repainting now.
fn wire_file_status_probe(fs: console_core::services::FsService) {
    file_status::set_probe(Arc::new(move |path| {
        let fs = fs.clone();
        Box::pin(async move {
            fs.file_exists(&path)
                .await
                .map(|result| result.exists.unwrap_or(false) && !result.is_dir.unwrap_or(false))
                .unwrap_or(false)
        })
    }));
}

pub(crate) fn wire_open_file_for_pane(
    transcript: &mut TranscriptView,
    entity: WeakEntity<ConsoleDesktopApp>,
    pane_id: String,
    fs: console_core::services::FsService,
) {
    wire_file_status_probe(fs);
    let file_entity = entity.clone();
    let download_pane = pane_id.clone();
    let reveal_pane = pane_id.clone();
    transcript.set_on_open_file(move |link, _window, cx| {
        if let Some(app) = file_entity.upgrade() {
            app.update(cx, |this, cx| {
                this.open_file_link(link, &pane_id, cx);
            });
        }
    });
    let download_entity = entity.clone();
    transcript.set_on_download_file(move |link, _window, cx| {
        if let Some(app) = download_entity.upgrade() {
            app.update(cx, |this, cx| {
                this.download_file_link(link, &download_pane, cx);
            });
        }
    });
    let reveal_entity = entity.clone();
    transcript.set_on_reveal_file(move |link, _window, cx| {
        if let Some(app) = reveal_entity.upgrade() {
            app.update(cx, |this, cx| {
                this.reveal_file_link(link, &reveal_pane, cx);
            });
        }
    });
    wire_open_url(transcript, entity);
}

pub(crate) fn wire_open_file_for_active_pane(
    transcript: &mut TranscriptView,
    entity: WeakEntity<ConsoleDesktopApp>,
    fs: console_core::services::FsService,
) {
    wire_file_status_probe(fs);
    let file_entity = entity.clone();
    transcript.set_on_open_file(move |link, _window, cx| {
        if let Some(app) = file_entity.upgrade() {
            app.update(cx, |this, cx| {
                let pane_id = this
                    .active_pane_id
                    .clone()
                    .unwrap_or_else(|| "pane-main".to_string());
                this.open_file_link(link, &pane_id, cx);
            });
        }
    });
    let download_entity = entity.clone();
    transcript.set_on_download_file(move |link, _window, cx| {
        if let Some(app) = download_entity.upgrade() {
            app.update(cx, |this, cx| {
                let pane_id = this
                    .active_pane_id
                    .clone()
                    .unwrap_or_else(|| "pane-main".to_string());
                this.download_file_link(link, &pane_id, cx);
            });
        }
    });
    let reveal_entity = entity.clone();
    transcript.set_on_reveal_file(move |link, _window, cx| {
        if let Some(app) = reveal_entity.upgrade() {
            app.update(cx, |this, cx| {
                let pane_id = this
                    .active_pane_id
                    .clone()
                    .unwrap_or_else(|| "pane-main".to_string());
                this.reveal_file_link(link, &pane_id, cx);
            });
        }
    });
    wire_open_url(transcript, entity);
}

fn wire_open_url(transcript: &mut TranscriptView, entity: WeakEntity<ConsoleDesktopApp>) {
    let app_html_editor = entity.clone();
    transcript.set_on_open_html_editor(move |path, _window, cx| {
        if let Some(app) = app_html_editor.upgrade() {
            app.update(cx, |this, cx| {
                let target_pane = this.target_subtab_pane_id();
                this.open_file_tab_in_pane_force_editor(&target_pane, path, cx);
            });
        }
    });
    let app_html_browser = entity.clone();
    transcript.set_on_open_html_browser(move |path, session_id, _window, cx| {
        if let Some(app) = app_html_browser.upgrade() {
            app.update(cx, |this, cx| {
                let target_pane = this.target_subtab_pane_id();
                this.open_html_in_browser_tab_for_session(&target_pane, path, session_id, cx);
            });
        }
    });
    transcript.set_on_open_url(move |url, window, cx| {
        if let Some(app) = entity.upgrade() {
            app.update(cx, |this, cx| {
                this.open_chat_url_in_browser(url, window, cx);
            });
        }
    });
}

/// Fetch the tool results and scripts that history pages omit.
pub(crate) fn wire_tool_result_for_pane(
    transcript: &mut TranscriptView,
    entity: WeakEntity<ConsoleDesktopApp>,
    pane_id: String,
) {
    transcript.set_load_omitted_bodies(move |omitted, cx| {
        let target = entity.upgrade().and_then(|app| {
            let app = app.read(cx);
            app.active_session_for_pane(&pane_id)
                .map(|session_id| (app.client_for_session(&session_id), session_id))
        });
        cx.spawn(async move |_cx| {
            let Some((client, session_id)) = target else {
                return (None, None);
            };
            client
                .sessions
                .get_omitted_bodies(&session_id, &omitted)
                .await
        })
    });
}

pub(crate) fn wire_view_subagent(
    transcript: &mut TranscriptView,
    entity: WeakEntity<ConsoleDesktopApp>,
) {
    let tool_entity = entity.clone();
    transcript.set_load_omitted_bodies(move |omitted, cx| {
        let target = tool_entity.upgrade().and_then(|app| {
            let app = app.read(cx);
            let pane_id = app
                .active_pane_id
                .clone()
                .unwrap_or_else(|| "pane-main".to_string());
            app.active_session_for_pane(&pane_id)
                .map(|session_id| (app.client_for_session(&session_id), session_id))
        });
        cx.spawn(async move |_cx| {
            let Some((client, session_id)) = target else {
                return (None, None);
            };
            client
                .sessions
                .get_omitted_bodies(&session_id, &omitted)
                .await
        })
    });
    transcript.set_on_view_subagent(move |_call_id, window, cx| {
        if let Some(app) = entity.upgrade() {
            app.update(cx, |this, cx| {
                this.open_subagents_popover(window, cx);
            });
        }
    });
}
