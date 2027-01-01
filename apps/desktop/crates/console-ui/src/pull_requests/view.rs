use std::collections::HashMap;

use console_core::types::{PullRequestDetail, PullRequestFile, PullRequestSummary};
use console_core::{ConsoleClient, ProjectInfo};
use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Subscription, Window, div, px,
};
use gpui::{ListAlignment, ListState};

use super::filters::{
    ChecksFilter, DraftFilter, PullRequestFilters, ReviewFilter, Scope, StateFilter,
};
use crate::input::{ComposerEvent, ComposerInput};
use crate::markdown::render::{MarkdownView, TranscriptSelection};
use crate::primitives::ContextMenuHandle;
use crate::theme::Theme;

/// One saved server, as the page needs it: who it is, how to talk to it, and
/// which projects it has. The app supplies these; the page never looks servers up.
#[derive(Clone)]
pub struct PullRequestServer {
    pub id: String,
    pub name: String,
    pub client: ConsoleClient,
    pub projects: Vec<ProjectInfo>,
}

/// Called with the server's id when the reader picks one, so it can be remembered.
pub type PickedServer = std::rc::Rc<dyn Fn(&str, &mut gpui::App)>;

/// Called with the filters whenever one changes, so they can be remembered.
pub type FiltersChanged = std::rc::Rc<dyn Fn(PullRequestFilters, &mut gpui::App)>;

pub(super) enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct PrKey {
    pub owner: String,
    pub repo: String,
    pub number: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DetailTab {
    Overview,
    Files,
    Commits,
}

/// A changed file's server-parsed diff, as the server answered. The shared
/// review row builds the editor from the parsed lines; a long diff is
/// scrolled like any other.
pub(super) enum FileDiff {
    Loading,
    Ready(Option<console_core::ParsedDiff>),
    TooLarge,
    Failed,
}

/// One timeline row. Its markdown is parsed once, when the detail arrives.
pub(super) struct TimelineEntry {
    pub author: String,
    pub verb: String,
    pub at: String,
    pub body: Option<std::rc::Rc<MarkdownView>>,
}

/// The changed files, loaded a page at a time and only once the Code tab has
/// been opened.
pub(super) struct FilesState {
    pub files: Vec<PullRequestFile>,
    pub cursor: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
    /// False until the first page has been asked for.
    pub requested: bool,
}

impl FilesState {
    pub fn new() -> Self {
        Self {
            files: Vec::new(),
            cursor: None,
            loading: false,
            error: None,
            requested: false,
        }
    }
}

/// What a list or detail looked like the last time it loaded. Showing it at
/// once while the fetch runs is what stops going back to a filter, or into a PR
/// already seen, from starting at a blank skeleton.
#[derive(Default)]
pub(super) struct Cache {
    pub lists: HashMap<ListKey, CachedList>,
    pub details: HashMap<(String, PrKey), PullRequestDetail>,
}

/// Every page loaded so far for one filter combination, and where the next starts.
#[derive(Clone)]
pub(super) struct CachedList {
    pub rows: Vec<PullRequestSummary>,
    pub cursor: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct ListKey {
    pub server: String,
    pub scope: Scope,
    pub state: StateFilter,
    pub draft: DraftFilter,
    pub project: Option<String>,
}

pub(super) struct DetailState {
    pub key: PrKey,
    pub detail: Load<PullRequestDetail>,
    pub files: FilesState,
    pub tab: DetailTab,
    /// Files expanded in the Code tab; any number can be open at once.
    pub open_files: std::collections::HashSet<String>,
    pub diffs: HashMap<String, FileDiff>,
    pub merging: bool,
    /// A draft is being taken out of draft.
    pub marking_ready: bool,
    pub merge_error: Option<String>,
    pub merged: bool,
    /// The description and timeline, parsed once per load instead of per frame.
    pub body_md: Option<std::rc::Rc<MarkdownView>>,
    pub timeline: std::rc::Rc<Vec<TimelineEntry>>,
    /// Virtualised Overview column: the description, then one row per
    /// timeline entry, so only what is on screen is laid out.
    pub overview_list: ListState,
    /// Virtualised changed-files list; an expanded diff changes a row's height,
    /// so toggling and loading splice the affected row.
    pub files_list: ListState,
    /// The Code tab's rows, built once per change to `files` or `diffs`
    /// instead of per frame: a row holds its whole parsed diff.
    pub rows_cache: std::cell::RefCell<Option<std::rc::Rc<Vec<console_core::types::ChangesRow>>>>,
}

pub(super) struct Menus {
    pub server: ContextMenuHandle,
    pub scope: ContextMenuHandle,
    pub project: ContextMenuHandle,
    pub state: ContextMenuHandle,
    pub draft: ContextMenuHandle,
    pub checks: ContextMenuHandle,
    pub review: ContextMenuHandle,
    pub merge: ContextMenuHandle,
}

pub struct PullRequestsView {
    pub(super) servers: Vec<PullRequestServer>,
    pub(super) server_id: Option<String>,
    pub(super) on_pick_server: Option<PickedServer>,
    on_filters_changed: Option<FiltersChanged>,
    pub(super) search: Entity<ComposerInput>,
    pub(super) scope: Scope,
    pub(super) state: StateFilter,
    pub(super) draft: DraftFilter,
    pub(super) checks: ChecksFilter,
    pub(super) review: ReviewFilter,
    pub(super) project_id: Option<String>,
    pub(super) rows: Load<Vec<PullRequestSummary>>,
    pub(super) refreshing: bool,
    /// Where the next page of the list starts, when there is one, and whether
    /// that page is being fetched.
    pub(super) next_cursor: Option<String>,
    pub(super) loading_more: bool,
    pub(super) more_error: Option<String>,
    pub(super) cache: Cache,
    /// Virtualised rows: only the ones in view are built. The count is kept in
    /// step with the filtered rows by `sync_list`.
    pub(super) list_state: ListState,
    /// The rows the list is showing, filtered once per change rather than on
    /// every render.
    pub(super) shown: std::rc::Rc<Vec<PullRequestSummary>>,
    generation: u64,
    pub(super) menus: Menus,
    pub(super) detail: Option<DetailState>,
    pub(super) selection: TranscriptSelection,
    pub(super) on_open_session:
        Option<std::rc::Rc<dyn Fn(String, &mut Window, &mut gpui::App) + 'static>>,
    pub(super) detail_only: bool,
    /// Bumped per detail parse, so a slower parse never overwrites a newer one.
    pub(super) detail_parse_generation: u64,
    _subscriptions: Vec<Subscription>,
}

impl PullRequestsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Search pull requests...")
        });
        let subscriptions = vec![cx.subscribe(&search, |this, _, event: &ComposerEvent, cx| {
            if let ComposerEvent::Edited = event {
                this.refilter(cx);
            }
        })];
        let menus = Menus {
            server: ContextMenuHandle::new(cx),
            scope: ContextMenuHandle::new(cx),
            project: ContextMenuHandle::new(cx),
            state: ContextMenuHandle::new(cx),
            draft: ContextMenuHandle::new(cx),
            checks: ContextMenuHandle::new(cx),
            review: ContextMenuHandle::new(cx),
            merge: ContextMenuHandle::new(cx),
        };
        let view = Self {
            servers: Vec::new(),
            server_id: None,
            on_pick_server: None,
            on_filters_changed: None,
            search,
            scope: Scope::Mine,
            state: StateFilter::Open,
            draft: DraftFilter::All,
            checks: ChecksFilter::Any,
            review: ReviewFilter::Any,
            project_id: None,
            rows: Load::Loading,
            refreshing: false,
            next_cursor: None,
            loading_more: false,
            more_error: None,
            cache: Cache::default(),
            list_state: ListState::new(0, ListAlignment::Top, px(240.0)),
            shown: std::rc::Rc::new(Vec::new()),
            generation: 0,
            menus,
            detail: None,
            selection: TranscriptSelection::default(),
            on_open_session: None,
            detail_only: false,
            detail_parse_generation: 0,
            _subscriptions: subscriptions,
        };
        view.watch_scroll(cx);
        view
    }

    /// One PR tab: no list, server picker, or back button — just the detail.
    pub fn new_for_detail(
        client: ConsoleClient,
        server_id: String,
        owner: String,
        repo: String,
        number: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::new(window, cx);
        view.servers = vec![PullRequestServer {
            id: server_id.clone(),
            name: server_id.clone(),
            client,
            projects: Vec::new(),
        }];
        view.server_id = Some(server_id);
        view.detail_only = true;
        view.open_detail(
            PrKey {
                owner,
                repo,
                number,
            },
            cx,
        );
        view
    }

    /// The saved servers, the one to show if none is chosen yet, and what to do
    /// when the reader picks another. A choice that is no longer saved falls back
    /// to `preferred`, then to the first server.
    pub fn set_servers(
        &mut self,
        servers: Vec<PullRequestServer>,
        preferred: Option<String>,
        on_pick: PickedServer,
    ) {
        let valid = |id: &Option<String>| {
            id.as_ref()
                .is_some_and(|id| servers.iter().any(|s| &s.id == id))
        };
        let chosen = if valid(&self.server_id) {
            self.server_id.clone()
        } else if valid(&preferred) {
            preferred
        } else {
            servers.first().map(|s| s.id.clone())
        };
        // The first server chosen is not a switch: the restored project stays.
        let changed = self.server_id.is_some() && chosen != self.server_id;
        self.servers = servers;
        self.server_id = chosen;
        self.on_pick_server = Some(on_pick);
        if changed {
            self.project_id = None;
            self.detail = None;
        }
        // Only the chosen server's projects can be resolved by it.
        if self
            .project_id
            .as_ref()
            .is_some_and(|id| !self.projects().iter().any(|p| &p.id == id))
        {
            self.project_id = None;
        }
    }

    /// Restore saved filters (once, when the page is created) and report later changes.
    pub fn set_filters(&mut self, filters: Option<PullRequestFilters>, on_change: FiltersChanged) {
        if let Some(f) = filters {
            self.scope = f.scope;
            self.state = f.state;
            self.draft = f.draft;
            self.checks = f.checks;
            self.review = f.review;
            self.project_id = f.project_id;
        }
        self.on_filters_changed = Some(on_change);
    }

    fn filters_changed(&self, cx: &mut Context<Self>) {
        if let Some(on_change) = self.on_filters_changed.clone() {
            on_change(
                PullRequestFilters {
                    scope: self.scope,
                    state: self.state,
                    draft: self.draft,
                    checks: self.checks,
                    review: self.review,
                    project_id: self.project_id.clone(),
                },
                cx,
            );
        }
    }

    /// Open a specific pull request on the current (or named) server.
    pub fn open_pull_request(
        &mut self,
        server_id: Option<String>,
        owner: String,
        repo: String,
        number: u32,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = server_id
            && self.servers.iter().any(|server| server.id == id)
            && self.server_id.as_deref() != Some(id.as_str())
        {
            self.set_server(id, cx);
        }
        self.open_detail(
            PrKey {
                owner,
                repo,
                number,
            },
            cx,
        );
    }

    /// Opens one of the sessions linked to the PR being shown.
    pub fn set_on_open_session(
        &mut self,
        handler: std::rc::Rc<dyn Fn(String, &mut Window, &mut gpui::App) + 'static>,
    ) {
        self.on_open_session = Some(handler);
    }

    pub(super) fn current_server(&self) -> Option<&PullRequestServer> {
        let id = self.server_id.as_ref()?;
        self.servers.iter().find(|s| &s.id == id)
    }

    /// A detail tab built before its server finished connecting holds a stand-in
    /// client; swap in the real one and refetch a failed load.
    pub fn set_detail_client(&mut self, client: ConsoleClient, cx: &mut Context<Self>) {
        let Some(server) = self.servers.first_mut() else {
            return;
        };
        server.client = client;
        if matches!(
            self.detail.as_ref().map(|s| &s.detail),
            Some(Load::Failed(_))
        ) {
            if let Some(state) = self.detail.as_mut() {
                state.detail = Load::Loading;
            }
            self.fetch_detail(cx);
            cx.notify();
        }
    }

    pub(super) fn client(&self) -> Option<ConsoleClient> {
        self.current_server().map(|s| s.client.clone())
    }

    pub(super) fn projects(&self) -> &[ProjectInfo] {
        self.current_server()
            .map(|s| s.projects.as_slice())
            .unwrap_or(&[])
    }

    /// Switch to another server: its own cached lists show at once, a project of
    /// the old server is dropped, and a pull request open on the old one closes.
    pub(super) fn set_server(&mut self, id: String, cx: &mut Context<Self>) {
        if self.server_id.as_deref() == Some(id.as_str()) {
            return;
        }
        self.server_id = Some(id.clone());
        self.project_id = None;
        self.detail = None;
        self.filters_changed(cx);
        if let Some(on_pick) = self.on_pick_server.clone() {
            on_pick(&id, cx);
        }
        self.reload(cx);
    }

    fn list_key(&self) -> ListKey {
        ListKey {
            server: self.server_id.clone().unwrap_or_default(),
            scope: self.scope,
            state: self.state,
            draft: self.draft,
            project: (self.scope == Scope::Project)
                .then(|| self.project_id.clone())
                .flatten(),
        }
    }

    /// Fetch the first page of the list for the current scope, state and draft
    /// filters. What this combination looked like last time (every page loaded)
    /// is shown at once, and only a combination never seen before starts from the
    /// skeleton; the fetch then replaces the first page.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.fetch_first_page(false, cx);
    }

    /// The Refresh button and Retry: start over from page one, dropping the pages
    /// read so far, since the reader asked for fresh data rather than a recheck.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.fetch_first_page(true, cx);
    }

    /// `hard` replaces the list with the fresh first page. Otherwise (switching
    /// back to a filter, reopening the page) the fresh first page is merged into
    /// what was cached: its rows come first, and the cached rows after them stay,
    /// so every page the reader loaded is still there and the scroll does not jump.
    fn fetch_first_page(&mut self, hard: bool, cx: &mut Context<Self>) {
        if self.scope == Scope::Project && self.project_id.is_none() {
            self.project_id = self.projects().first().map(|p| p.id.clone());
        }
        if self.scope == Scope::Project && self.project_id.is_none() {
            self.rows = Load::Ready(Vec::new());
            self.next_cursor = None;
            self.refilter(cx);
            return;
        }
        let key = self.list_key();
        self.generation += 1;
        let generation = self.generation;
        self.loading_more = false;
        self.more_error = None;
        let cached_before = if hard {
            None
        } else {
            self.cache.lists.get(&key).cloned()
        };
        match self.cache.lists.get(&key) {
            Some(cached) => {
                self.rows = Load::Ready(cached.rows.clone());
                self.next_cursor = cached.cursor.clone();
            }
            None => {
                self.rows = Load::Loading;
                self.next_cursor = None;
            }
        }
        self.refilter(cx);
        self.refreshing = true;
        cx.notify();

        let Some(client) = self.client() else {
            self.rows = Load::Ready(Vec::new());
            self.refreshing = false;
            self.refilter(cx);
            return;
        };
        let (scope, state, draft) = (self.scope.wire(), self.state.wire(), self.draft.wire());
        let project = key.project.clone();
        cx.spawn(async move |this, cx| {
            let result = client
                .pull_requests
                .list(scope, state, project.as_deref(), draft, None)
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.refreshing = false;
                match result {
                    Ok(page) => {
                        let first_cursor = page.has_more.then_some(page.cursor);
                        let (rows, cursor) = match cached_before {
                            // More than the first page was loaded: keep the rest.
                            Some(cached) if cached.rows.len() > page.pull_requests.len() => {
                                let fresh: std::collections::HashSet<_> =
                                    page.pull_requests.iter().map(row_id).collect();
                                let mut merged = page.pull_requests;
                                merged.extend(
                                    cached
                                        .rows
                                        .into_iter()
                                        .filter(|r| !fresh.contains(&row_id(r))),
                                );
                                (merged, cached.cursor)
                            }
                            _ => (page.pull_requests, first_cursor),
                        };
                        this.cache.lists.insert(
                            key,
                            CachedList {
                                rows: rows.clone(),
                                cursor: cursor.clone(),
                            },
                        );
                        this.next_cursor = cursor;
                        this.rows = Load::Ready(rows);
                    }
                    // A failed refresh keeps what was already showing.
                    Err(_) if matches!(this.rows, Load::Ready(_)) => {}
                    Err(error) => this.rows = Load::Failed(error.to_string()),
                }
                this.refilter(cx);
            });
        })
        .detach();
    }

    /// Load the page after the last one, when there is one. Called as the list
    /// scrolls near its end; a request already in flight makes it a no-op.
    pub(super) fn load_more(&mut self, cx: &mut Context<Self>) {
        let Some(cursor) = self.next_cursor.clone() else {
            return;
        };
        if self.loading_more || !matches!(self.rows, Load::Ready(_)) {
            return;
        }
        self.loading_more = true;
        self.more_error = None;
        let key = self.list_key();
        let generation = self.generation;
        let Some(client) = self.client() else {
            self.loading_more = false;
            return;
        };
        let (scope, state, draft) = (self.scope.wire(), self.state.wire(), self.draft.wire());
        let project = key.project.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = client
                .pull_requests
                .list(scope, state, project.as_deref(), draft, Some(&cursor))
                .await;
            let _ = this.update(cx, |this, cx| {
                // The filters changed while this was in flight: its page belongs
                // to a list that is no longer on screen.
                if this.generation != generation {
                    return;
                }
                this.loading_more = false;
                match result {
                    Ok(page) => {
                        let next = page.has_more.then_some(page.cursor);
                        if let Load::Ready(rows) = &mut this.rows {
                            // GitHub's search can repeat a row across a page
                            // boundary when one updates between requests.
                            let known: std::collections::HashSet<(String, String, u32)> = rows
                                .iter()
                                .map(|r| (r.repo_owner.clone(), r.repo_name.clone(), r.number))
                                .collect();
                            rows.extend(page.pull_requests.into_iter().filter(|r| {
                                !known.contains(&(
                                    r.repo_owner.clone(),
                                    r.repo_name.clone(),
                                    r.number,
                                ))
                            }));
                            this.cache.lists.insert(
                                key,
                                CachedList {
                                    rows: rows.clone(),
                                    cursor: next.clone(),
                                },
                            );
                        }
                        this.next_cursor = next;
                    }
                    Err(error) => this.more_error = Some(error.to_string()),
                }
                this.refilter(cx);
            });
        })
        .detach();
    }

    pub(super) fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.scope = scope;
        self.filters_changed(cx);
        self.reload(cx);
    }

    pub(super) fn set_project(&mut self, id: String, cx: &mut Context<Self>) {
        self.project_id = Some(id);
        self.filters_changed(cx);
        self.reload(cx);
    }

    pub(super) fn set_state(&mut self, state: StateFilter, cx: &mut Context<Self>) {
        self.state = state;
        self.filters_changed(cx);
        self.reload(cx);
    }

    pub(super) fn set_draft(&mut self, draft: DraftFilter, cx: &mut Context<Self>) {
        self.draft = draft;
        self.filters_changed(cx);
        self.reload(cx);
    }

    pub(super) fn set_checks(&mut self, checks: ChecksFilter, cx: &mut Context<Self>) {
        self.checks = checks;
        self.filters_changed(cx);
        self.refilter(cx);
    }

    pub(super) fn set_review(&mut self, review: ReviewFilter, cx: &mut Context<Self>) {
        self.review = review;
        self.filters_changed(cx);
        self.refilter(cx);
    }

    /// Re-derive the rows on screen from the loaded ones, and tell the list how
    /// many there are. Runs when the data or a filter changes, not per frame.
    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).content().trim().to_lowercase();
        let shown: Vec<PullRequestSummary> = match &self.rows {
            Load::Ready(rows) => rows
                .iter()
                .filter(|pr| {
                    self.checks.wire().is_none_or(|c| pr.checks_state == c)
                        && self.review.wire().is_none_or(|r| pr.review_decision == r)
                        && (query.is_empty()
                            || [&pr.title, &pr.author, &pr.head_ref_name, &pr.repo_name]
                                .iter()
                                .any(|field| field.to_lowercase().contains(&query)))
                })
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        // Rows added at the end (the next page) are spliced in so the reader
        // keeps their place; anything else (a filter, a search, a fresh first
        // page) is a different list and starts again at the top.
        let appended = !self.shown.is_empty()
            && shown.len() > self.shown.len()
            && shown[..self.shown.len()]
                .iter()
                .zip(self.shown.iter())
                .all(|(a, b)| {
                    a.number == b.number
                        && a.repo_name == b.repo_name
                        && a.repo_owner == b.repo_owner
                });
        if appended {
            let before = self.shown.len();
            self.list_state.splice(before..before, shown.len() - before);
        } else if self.list_state.item_count() != shown.len() || self.shown.len() != shown.len() {
            self.list_state.reset(shown.len());
        }
        self.shown = std::rc::Rc::new(shown);
        cx.notify();
    }

    /// A page is wanted once the reader is within a few rows of the end.
    pub(super) fn watch_scroll(&self, cx: &mut Context<Self>) {
        let entity = cx.entity().downgrade();
        self.list_state
            .set_scroll_handler(move |event, _window, cx| {
                if event.count > 0
                    && event.visible_range.end + LIST_PREFETCH_ROWS >= event.count
                    && let Some(view) = entity.upgrade()
                {
                    cx.defer(move |cx| view.update(cx, |this, cx| this.load_more(cx)));
                }
            });
    }
}

fn row_id(row: &PullRequestSummary) -> (String, String, u32) {
    (row.repo_owner.clone(), row.repo_name.clone(), row.number)
}

/// How many rows from the end of the list the next page is requested.
const LIST_PREFETCH_ROWS: usize = 8;

impl Render for PullRequestsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let body: AnyElement = if self.detail.is_some() {
            self.render_detail(&theme, window, cx)
        } else if self.detail_only {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .text_color(theme.text_tertiary)
                .child("Loading pull request…")
                .into_any_element()
        } else {
            self.render_list(&theme, cx)
        };
        div()
            .id("pull-requests-page")
            .size_full()
            .bg(theme.chat_canvas)
            .flex()
            .justify_center()
            .child(
                div()
                    .h_full()
                    .w_full()
                    .max_w(px(if self.detail.is_some() { 1100.0 } else { 920.0 }))
                    .flex()
                    .flex_col()
                    .child(body),
            )
    }
}
