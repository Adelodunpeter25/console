//! Saved prompts shared by chat chips and Settings.

use std::rc::Rc;

use console_core::Prompt;
use gpui::Context;

fn prompt_order(a: &Prompt, b: &Prompt) -> std::cmp::Ordering {
    a.created_at
        .cmp(&b.created_at)
        .then_with(|| a.name.cmp(&b.name))
}

use super::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// Fetch one server's prompts. The list is kept by server id so chats can
    /// read the right copy without a request during render.
    pub(crate) fn load_saved_prompts(&mut self, server_id: String, cx: &mut Context<Self>) {
        let client = self.client_for_server(&server_id);
        let url = self.env_url(&server_id);
        cx.spawn(async move |this, cx| {
            let Ok(list) = client.prompts.list(None).await else {
                return;
            };
            let _ = cx.update(|cx| {
                let _ = this.update(cx, |this, cx| {
                    if url.is_some() && this.env_url(&server_id).as_ref() != url.as_ref() {
                        return;
                    }
                    this.saved_prompts_by_server
                        .insert(server_id, Rc::from(list));
                    cx.notify();
                });
            });
        })
        .detach();
    }

    pub(crate) fn replace_saved_prompts(
        &mut self,
        server_id: String,
        list: Vec<Prompt>,
        cx: &mut Context<Self>,
    ) {
        self.saved_prompts_by_server
            .insert(server_id, Rc::from(list));
        cx.notify();
    }

    pub(crate) fn apply_saved_prompt_event(
        &mut self,
        server_id: &str,
        id: &str,
        op: &str,
        prompt: Option<Prompt>,
        cx: &mut Context<Self>,
    ) {
        let mut list = self
            .saved_prompts_by_server
            .get(server_id)
            .map(|list| list.to_vec())
            .unwrap_or_default();
        if op == "deleted" {
            list.retain(|prompt| prompt.id != id);
        } else if let Some(prompt) = prompt {
            if let Some(existing) = list.iter_mut().find(|p| p.id == prompt.id) {
                *existing = prompt;
            } else {
                list.push(prompt);
            }
            list.sort_by(prompt_order);
        } else {
            return;
        }
        self.saved_prompts_by_server
            .insert(server_id.to_string(), Rc::from(list));
        cx.notify();
    }

    /// Global prompts plus prompts scoped to this chat's project. Disabled
    /// prompts stay stored but never become chips.
    pub(crate) fn saved_prompts_for_session(&self, session_id: &str) -> Vec<Prompt> {
        let Some(server_id) = self.env_id_for_session(session_id) else {
            return Vec::new();
        };
        let project_id = self
            .find_session(session_id)
            .and_then(|session| session.project_id.as_deref())
            .unwrap_or_default();
        self.saved_prompts_by_server
            .get(&server_id)
            .map(|list| {
                list.iter()
                    .filter(|prompt| {
                        prompt.enabled
                            && (prompt.project_id.is_empty() || prompt.project_id == project_id)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }
}
