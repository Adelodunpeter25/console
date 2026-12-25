//! Sidebar search: the query field, server results and opening the first match.

use std::collections::HashSet;
use std::rc::Rc;

use console_core::SessionListItem;
use gpui::{Context, Window};

use super::ConsoleDesktopApp;
use super::types::rc_slice_edit;

impl ConsoleDesktopApp {
    pub fn start_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_visible = true;
        self.sidebar_search_active = true;
        if self.sidebar_search_query.is_empty() {
            self.sidebar_search_input.update(cx, |input, cx| {
                input.clear(cx);
            });
        } else {
            self.sidebar_search_input.update(cx, |input, cx| {
                input.select_all_text(cx);
            });
        }
        let focus = self.sidebar_search_input.read(cx).focus();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn clear_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_search_active = false;
        self.sidebar_search_query.clear();
        self.sidebar_search_task = None;
        self.sidebar_search_input.update(cx, |input, cx| {
            input.clear(cx);
        });
        let focus = self.active_composer_input().read(cx).focus();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn reset_or_close_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_text = !self.sidebar_search_input.read(cx).content().is_empty();
        if has_text {
            self.sidebar_search_query.clear();
            self.sidebar_search_task = None;
            self.sidebar_search_input.update(cx, |input, cx| {
                input.clear(cx);
            });
            let focus = self.sidebar_search_input.read(cx).focus();
            window.focus(&focus, cx);
            cx.notify();
        } else {
            self.clear_sidebar_search(window, cx);
        }
    }

    pub fn open_first_search_result(&mut self, cx: &mut Context<Self>) {
        let ids = self.visible_session_ids();
        if let Some(first_id) = ids.into_iter().next() {
            self.select_and_open_session(first_id, cx);
        }
    }

    pub fn on_sidebar_search_query_changed(&mut self, query: String, cx: &mut Context<Self>) {
        self.sidebar_search_query = query.clone();
        self.sidebar_list_state.scroll_to_reveal_item(0);
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            self.sidebar_search_task = None;
            cx.notify();
            return;
        }
        let server_ids: Vec<String> = self.environments.iter().map(|e| e.id.clone()).collect();
        self.sidebar_search_task = Some(cx.spawn(async move |entity, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(150))
                .await;
            // Every saved server answers; one that is down just adds nothing.
            let searches = server_ids.into_iter().map(|id| {
                let query = trimmed.clone();
                async move {
                    let client = console_core::connections::shared().get(&id)?;
                    let results = client.sessions.search_by_title(&query).await.ok()?;
                    Some((id, results))
                }
            });
            let answers = futures::future::join_all(searches).await;
            cx.update(|cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        if this.sidebar_search_query.trim() != trimmed {
                            return;
                        }
                        for (id, results) in answers.into_iter().flatten() {
                            this.merge_sidebar_search_results(&id, results, cx);
                        }
                    });
                }
            });
        }));
        cx.notify();
    }

    pub fn merge_sidebar_search_results(
        &mut self,
        env_id: &str,
        server_sessions: Vec<SessionListItem>,
        cx: &mut Context<Self>,
    ) {
        let existing_ids: HashSet<String> = self.sessions_iter().map(|s| s.id.clone()).collect();
        let new_sessions: Vec<SessionListItem> = server_sessions
            .into_iter()
            .filter(|s| !existing_ids.contains(&s.id))
            .collect();
        if !new_sessions.is_empty() {
            rc_slice_edit(
                self.sessions_by_env
                    .entry(env_id.to_string())
                    .or_insert_with(|| Rc::from([])),
                |all| all.extend(new_sessions),
            );
        }
        cx.notify();
    }
}
