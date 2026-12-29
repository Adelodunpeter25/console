//! Backend-facing state for composer autocomplete.
//!
//! Each workspace pane owns an independent command/file query state so split
//! panes never display or insert suggestions from another active session.

use std::cell::Cell;
use std::rc::Rc;

use console_core::{FileSearchResult, Model, SessionListItem, SlashCommandInfo};
use console_ui::{
    AutocompleteItem, AutocompleteTrigger, AutocompleteView, ComposerInput, detect_trigger,
    filter_items,
};
use gpui::{Bounds, Context, Entity, Pixels, Window};

use super::ConsoleDesktopApp;

#[derive(Default)]
pub(crate) struct PaneAutocompleteState {
    commands: Vec<SlashCommandInfo>,
    command_key: Option<String>,
    command_loading: bool,
    files: Vec<FileSearchResult>,
    file_key: Option<(String, String, String)>,
    file_loading: bool,
    chats: Vec<SessionListItem>,
    models: Vec<(String, Model)>,
    chat_key: Option<String>,
    trigger: Option<AutocompleteTrigger>,
    highlighted: usize,
    dismissed: bool,
    anchor_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

/// Reserved owner key for the floating composer's autocomplete state. The
/// state map is keyed by owner, not strictly by pane, so the card claims a
/// key of its own and never collides with a real pane id.
pub(crate) const FLOATING_AUTOCOMPLETE_KEY: &str = "__floating_composer__";

impl ConsoleDesktopApp {
    /// Reconcile the active trigger, start missing backend requests, and build
    /// the popup for one pane. Requests are keyed by session/project/query so
    /// late responses cannot overwrite another pane's active suggestions.
    pub(crate) fn composer_autocomplete_for_pane(
        &mut self,
        pane_id: &str,
        session_id: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AutocompleteView> {
        let composer = self.composer_for_pane(pane_id);
        let project = self.selected_project_for_pane(pane_id);
        let project_root = project
            .as_ref()
            .map(|project| project.path.clone())
            .unwrap_or_default();
        let chat_scope_project_id = project.as_ref().map(|project| project.id.clone());
        self.composer_autocomplete_for_owner(
            pane_id,
            composer,
            project_root,
            session_id,
            chat_scope_project_id.as_deref(),
            window,
            cx,
        )
    }

    /// Same as [`Self::composer_autocomplete_for_pane`], but for any composer
    /// input rather than a pane's — the floating composer has no pane, and its
    /// project is whatever the card has selected.
    ///
    /// `chat_scope_project_id` scopes `$` chat refs when no session exists
    /// yet (the floating composer, or a fresh pane): the card's or pane's
    /// selected project stands in for the session's own project.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn composer_autocomplete_for_owner(
        &mut self,
        owner: &str,
        composer: Entity<ComposerInput>,
        project_root: String,
        session_id: Option<&str>,
        chat_scope_project_id: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AutocompleteView> {
        let trigger = {
            let input = composer.read(cx);
            if input.focus().is_focused(window) {
                detect_trigger(input.content(), input.cursor())
            } else {
                None
            }
        };

        let active_sessions = self.all_sessions();
        // The # picker shares the catalog with the model picker: prefer
        // live-fetched models per provider, fall back to the static snapshot.
        {
            let server_id = self.catalog_server_for_owner(owner);
            let catalog = self.catalog(server_id.as_deref());
            let (providers, live_models) = (catalog.offered.clone(), catalog.models.clone());
            let state = self
                .autocomplete_states
                .entry(owner.to_owned())
                .or_default();
            state.models.clear();
            for provider in providers.iter() {
                let models = live_models
                    .get(&provider.name)
                    .map(Vec::as_slice)
                    .unwrap_or(&provider.models);
                for model in models {
                    state.models.push((provider.name.clone(), model.clone()));
                }
            }
        }
        let state = self
            .autocomplete_states
            .entry(owner.to_owned())
            .or_default();
        if state.trigger != trigger {
            state.trigger = trigger.clone();
            state.highlighted = 0;
            state.dismissed = false;
        }
        let trigger = trigger?;
        if state.dismissed {
            return None;
        }

        let session_key = session_id.unwrap_or_default().to_owned();
        let scope_key = chat_scope_project_id.unwrap_or_default();
        // `$` chat refs need no backend round trip: the app already holds
        // every session header, so the same-project siblings are a local
        // filter (mirroring the server's ResolveReference scope). With no
        // session yet, the selected project scopes the candidates instead.
        let chat_key = format!("{session_key}\u{0}{scope_key}");
        if state.chat_key.as_deref() != Some(chat_key.as_str()) {
            state.chat_key = Some(chat_key);
            state.chats = chat_ref_candidates(&active_sessions, session_id, chat_scope_project_id);
        }
        let session_for_request = (!session_key.is_empty()).then(|| session_key.clone());
        let command_key = format!("{session_key}\u{0}{project_root}");
        let command_root = (!project_root.is_empty()).then(|| project_root.clone());
        let load_commands = if trigger.kind == console_ui::AutocompleteKind::Command
            && state.command_key.as_deref() != Some(command_key.as_str())
        {
            state.command_key = Some(command_key.clone());
            state.commands.clear();
            state.command_loading = true;
            true
        } else {
            false
        };

        let file_key = (session_key, trigger.query.clone(), project_root.clone());
        let load_files = if trigger.kind == console_ui::AutocompleteKind::File
            && state.file_key.as_ref() != Some(&file_key)
        {
            state.file_key = Some(file_key.clone());
            state.files.clear();
            state.file_loading = true;
            true
        } else {
            false
        };

        let session_for_file = session_for_request.clone();
        if load_commands {
            let client = session_for_file
                .as_deref()
                .map(|id| self.client_for_session(id))
                .unwrap_or_else(|| self.client_for_desk());
            let entity = cx.entity().downgrade();
            let owner = owner.to_owned();
            let apply_key = command_key;
            cx.spawn(async move |_, cx| {
                let commands = client
                    .assist
                    .list_commands(session_for_request.as_deref(), command_root.as_deref())
                    .await
                    .unwrap_or_default();
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            if let Some(state) = this.autocomplete_states.get_mut(&owner)
                                && state.command_key.as_deref() == Some(apply_key.as_str())
                            {
                                state.commands = commands;
                                state.command_loading = false;
                                cx.notify();
                            }
                        });
                    }
                });
            })
            .detach();
        }

        if load_files {
            let client = session_for_file
                .as_deref()
                .map(|id| self.client_for_session(id))
                .unwrap_or_else(|| self.client_for_desk());
            let entity = cx.entity().downgrade();
            let owner = owner.to_owned();
            let apply_key = file_key;
            let query = trigger.query.clone();
            let root = (!project_root.is_empty()).then_some(project_root);
            cx.spawn(async move |_, cx| {
                let files = client
                    .assist
                    // @-mentions may reference directories, so keep them here.
                    .search_files(session_for_file.as_deref(), &query, root.as_deref(), true)
                    .await
                    .map(|response| response.items)
                    .unwrap_or_default();
                cx.update(|cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            if let Some(state) = this.autocomplete_states.get_mut(&owner)
                                && state.file_key.as_ref() == Some(&apply_key)
                            {
                                state.files = files;
                                state.file_loading = false;
                                cx.notify();
                            }
                        });
                    }
                });
            })
            .detach();
        }

        let (highlighted, anchor_bounds, loading, items) = {
            let state = self
                .autocomplete_states
                .get(owner)
                .expect("autocomplete state inserted above");
            let loading = match trigger.kind {
                console_ui::AutocompleteKind::Command => state.command_loading,
                console_ui::AutocompleteKind::File => state.file_loading,
                console_ui::AutocompleteKind::Chat => false,
                console_ui::AutocompleteKind::Model => false,
            };
            // Borrow straight from state — cloning the whole files vec (potentially
            // thousands of FileSearchResult with paths) per frame was the hot path
            // for jank. `filter_items` caps to MAX_AUTOCOMPLETE_ITEMS and short-
            // circuits, so we only clone the ~80 that will be painted.
            let items = filter_items(
                &state.commands,
                &state.files,
                &state.chats,
                &state.models,
                &trigger,
            );
            (
                state.highlighted,
                state.anchor_bounds.clone(),
                loading,
                items,
            )
        };
        if items.is_empty() && !loading {
            return None;
        }

        let owner = owner.to_owned();
        let entity = cx.entity().downgrade();
        let composer = composer;
        Some(
            AutocompleteView::new(items, highlighted, loading)
                .with_anchor_cell(anchor_bounds)
                .on_select(move |item, _window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.accept_autocomplete_for_owner(&owner, &composer, item, cx);
                        });
                    }
                }),
        )
    }

    pub(crate) fn move_autocomplete_for_pane(
        &mut self,
        pane_id: &str,
        next: bool,
        cx: &mut Context<Self>,
    ) {
        self.move_autocomplete_for_owner(pane_id, next, cx)
    }

    pub(crate) fn move_autocomplete_for_owner(
        &mut self,
        owner: &str,
        next: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.autocomplete_states.get_mut(owner) else {
            return;
        };
        let Some(trigger) = state.trigger.clone() else {
            return;
        };
        if state.dismissed {
            return;
        }
        let items = filter_items(
            &state.commands,
            &state.files,
            &state.chats,
            &state.models,
            &trigger,
        );
        if items.is_empty() {
            return;
        }
        state.highlighted = if next {
            (state.highlighted + 1) % items.len()
        } else {
            state.highlighted.checked_sub(1).unwrap_or(items.len() - 1)
        };
        cx.notify();
    }

    pub(crate) fn accept_highlighted_autocomplete_for_pane(
        &mut self,
        pane_id: &str,
        cx: &mut Context<Self>,
    ) {
        let composer = self.composer_for_pane(pane_id);
        self.accept_highlighted_autocomplete_for_owner(pane_id, &composer, cx)
    }

    pub(crate) fn accept_highlighted_autocomplete_for_owner(
        &mut self,
        owner: &str,
        composer: &Entity<ComposerInput>,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.autocomplete_states.get(owner) else {
            return;
        };
        let Some(trigger) = state.trigger.clone() else {
            return;
        };
        let items = filter_items(
            &state.commands,
            &state.files,
            &state.chats,
            &state.models,
            &trigger,
        );
        let Some(item) = items
            .get(state.highlighted.min(items.len().saturating_sub(1)))
            .cloned()
        else {
            return;
        };
        self.accept_autocomplete_for_owner(owner, composer, item, cx);
    }

    pub(crate) fn accept_autocomplete_for_owner(
        &mut self,
        owner: &str,
        composer: &Entity<ComposerInput>,
        item: AutocompleteItem,
        cx: &mut Context<Self>,
    ) {
        // Prefer the stored trigger from the frame that built the popup: click can
        // land after the caret moved or focus changed, so re-detecting from the
        // current cursor often returns None and silently drops the insert.
        let (content, cursor, stored_trigger) = {
            let input = composer.read(cx);
            (
                input.content().to_owned(),
                input.cursor(),
                self.autocomplete_states
                    .get(owner)
                    .and_then(|state| state.trigger.clone()),
            )
        };
        let trigger = stored_trigger
            .or_else(|| detect_trigger(&content, cursor))
            .or_else(|| {
                // Fallback: truncated or stale cursor — find last @/ trigger in content.
                detect_trigger(&content, content.len())
            });
        let Some(trigger) = trigger else {
            return;
        };
        composer.update(cx, |input, cx| {
            // Clamp to current content so a stale range from an earlier frame can't panic.
            let range = trigger.range.start.min(input.content().len())
                ..trigger.range.end.min(input.content().len());
            match &item {
                AutocompleteItem::File(file) => {
                    let mut path = if file.relative_path.is_empty() {
                        file.absolute_path
                            .rsplit('/')
                            .next()
                            .unwrap_or(&file.absolute_path)
                            .to_string()
                    } else {
                        file.relative_path.clone()
                    };
                    if file.is_dir && !path.ends_with('/') {
                        path.push('/');
                    }
                    input.insert_file_mention(range, &path, cx);
                }
                AutocompleteItem::Command(command) => {
                    input.insert_skill_mention(range, &command.name, cx);
                }
                // `$` chat refs become chips (like file mentions); the
                // buffer keeps the plain `$slug` the server parses.
                AutocompleteItem::Model { provider, model } => {
                    input.insert_model_mention(range, &provider, &model.id, cx);
                }
                AutocompleteItem::Chat(session) => {
                    let slug = if session.slug.is_empty() {
                        console_ui::slugify_chat_title(&session.title)
                    } else {
                        session.slug.clone()
                    };
                    let slug = if slug.is_empty() {
                        session.id.as_str()
                    } else {
                        slug.as_str()
                    };
                    input.insert_chat_mention(range, slug, cx);
                }
            }
        });
        if let Some(state) = self.autocomplete_states.get_mut(owner) {
            state.trigger = None;
            state.dismissed = false;
            state.highlighted = 0;
        }
        cx.notify();
    }

    pub(crate) fn dismiss_autocomplete_for_pane(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        self.dismiss_autocomplete_for_owner(pane_id, cx)
    }

    pub(crate) fn dismiss_autocomplete_for_owner(&mut self, owner: &str, cx: &mut Context<Self>) {
        if let Some(state) = self.autocomplete_states.get_mut(owner) {
            state.dismissed = true;
            cx.notify();
        }
    }
}

/// Same-project siblings of the current chat, excluding the chat itself —
/// the exact scope the server resolves `$` refs in (project first, cwd as
/// the fallback). No current session falls back to the scope project's chats.
fn chat_ref_candidates(
    all: &[SessionListItem],
    current_id: Option<&str>,
    scope_project_id: Option<&str>,
) -> Vec<SessionListItem> {
    let Some(current) = current_id.and_then(|id| all.iter().find(|s| s.id == id)) else {
        // No session yet (floating composer, fresh pane): fall back to the
        // selected project's chats. Without a project to scope to there is
        // nothing sensible to suggest.
        return match scope_project_id {
            Some(project_id) => all
                .iter()
                .filter(|s| s.project_id.as_deref() == Some(project_id))
                .cloned()
                .collect(),
            None => Vec::new(),
        };
    };
    if let Some(project_id) = current.project_id.as_deref() {
        return all
            .iter()
            .filter(|s| s.project_id.as_deref() == Some(project_id) && s.id != current.id)
            .cloned()
            .collect();
    }
    if current.cwd.is_empty() {
        return Vec::new();
    }
    all.iter()
        .filter(|s| s.cwd == current.cwd && s.id != current.id)
        .cloned()
        .collect()
}
