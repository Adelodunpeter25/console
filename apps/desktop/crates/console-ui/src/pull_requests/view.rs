use std::collections::HashMap;

use console_core::types::{PullRequestDetail, PullRequestFile, PullRequestSummary};
use console_core::{ConsoleClient, ProjectInfo};
use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Subscription, Window, div, px,
};
use gpui::{ListAlignment, ListState};

use super::filters::{ChecksFilter, DraftFilter, ReviewFilter, Scope, StateFilter};
use crate::input::{ComposerEvent, ComposerInput};
use crate::markdown::render::MarkdownView;
use crate::primitives::ContextMenuHandle;
use crate::theme::Theme;

pub(super) enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

#[derive(Clone, PartialEq)]
pub(super) struct PrKey {
    pub owner: String,
    pub repo: String,
    pub number: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DetailTab {
    Summary,
    Timeline,
    Code,
}

pub(super) enum FileDiff {
    Loading,
    /// The built diff, and the true line count when it was cut short.
    Ready(crate::viewer::diff_viewer::EditorDiff, Option<usize>),
    TooLarge,
    Failed(String),
}

/// One timeline row. Its markdown is parsed once, when the detail arrives.
pub(super) struct TimelineEntry {
    pub author: String,
    pub verb: String,
    pub at: String,
    pub body: Option<std::rc::Rc<MarkdownView>>,
}

pub(super) struct DetailState {
    pub key: PrKey,
    pub detail: Load<PullRequestDetail>,
    pub files: Load<Vec<PullRequestFile>>,
    pub tab: DetailTab,
    pub open_file: Option<String>,
    pub diffs: HashMap<String, FileDiff>,
    pub merging: bool,
    pub merge_error: Option<String>,
    pub merged: bool,
    /// The description and timeline, parsed once per load instead of per frame.
    pub body_md: Option<std::rc::Rc<MarkdownView>>,
    pub timeline: Vec<TimelineEntry>,
    /// Virtualised changed-files list; an expanded diff changes a row's height,
    /// so toggling and loading splice the affected row.
    pub files_list: ListState,
}

pub(super) struct Menus {
    pub scope: ContextMenuHandle,
    pub project: ContextMenuHandle,
    pub state: ContextMenuHandle,
    pub draft: ContextMenuHandle,
    pub checks: ContextMenuHandle,
    pub review: ContextMenuHandle,
    pub merge: ContextMenuHandle,
}

pub struct PullRequestsView {
    pub(super) client: ConsoleClient,
    pub(super) projects: Vec<ProjectInfo>,
    pub(super) search: Entity<ComposerInput>,
    pub(super) scope: Scope,
    pub(super) state: StateFilter,
    pub(super) draft: DraftFilter,
    pub(super) checks: ChecksFilter,
    pub(super) review: ReviewFilter,
    pub(super) project_id: Option<String>,
    pub(super) rows: Load<Vec<PullRequestSummary>>,
    pub(super) refreshing: bool,
    /// Virtualised rows: only the ones in view are built. The count is kept in
    /// step with the filtered rows by `sync_list`.
    pub(super) list_state: ListState,
    /// The rows the list is showing, filtered once per change rather than on
    /// every render.
    pub(super) shown: std::rc::Rc<Vec<PullRequestSummary>>,
    generation: u64,
    pub(super) menus: Menus,
    pub(super) detail: Option<DetailState>,
    _subscriptions: Vec<Subscription>,
}

impl PullRequestsView {
    pub fn new(client: ConsoleClient, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
            scope: ContextMenuHandle::new(cx),
            project: ContextMenuHandle::new(cx),
            state: ContextMenuHandle::new(cx),
            draft: ContextMenuHandle::new(cx),
            checks: ContextMenuHandle::new(cx),
            review: ContextMenuHandle::new(cx),
            merge: ContextMenuHandle::new(cx),
        };
        let mut view = Self {
            client,
            projects: Vec::new(),
            search,
            scope: Scope::Mine,
            state: StateFilter::Open,
            draft: DraftFilter::All,
            checks: ChecksFilter::Any,
            review: ReviewFilter::Any,
            project_id: None,
            rows: Load::Loading,
            refreshing: false,
            list_state: ListState::new(0, ListAlignment::Top, px(240.0)),
            shown: std::rc::Rc::new(Vec::new()),
            generation: 0,
            menus,
            detail: None,
            _subscriptions: subscriptions,
        };
        view.reload(cx);
        view
    }

    pub fn set_client(&mut self, client: ConsoleClient) {
        self.client = client;
    }

    pub fn set_projects(&mut self, projects: Vec<ProjectInfo>) {
        self.projects = projects;
        if self
            .project_id
            .as_ref()
            .is_some_and(|id| !self.projects.iter().any(|p| &p.id == id))
        {
            self.project_id = None;
        }
    }

    /// Fetch the list for the current scope, state and draft filters. The rows
    /// already on screen stay up while it runs, so a refresh never flashes empty.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if self.scope == Scope::Project && self.project_id.is_none() {
            self.project_id = self.projects.first().map(|p| p.id.clone());
        }
        if self.scope == Scope::Project && self.project_id.is_none() {
            self.rows = Load::Ready(Vec::new());
            self.refilter(cx);
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        if !matches!(self.rows, Load::Ready(_)) {
            self.rows = Load::Loading;
        }
        self.refreshing = true;
        cx.notify();

        let client = self.client.clone();
        let (scope, state, draft) = (self.scope.wire(), self.state.wire(), self.draft.wire());
        let project = (self.scope == Scope::Project)
            .then(|| self.project_id.clone())
            .flatten();
        cx.spawn(async move |this, cx| {
            let result = client
                .pull_requests
                .list(scope, state, project.as_deref(), draft)
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.refreshing = false;
                this.rows = match result {
                    Ok(rows) => Load::Ready(rows),
                    Err(error) => Load::Failed(error.to_string()),
                };
                this.refilter(cx);
            });
        })
        .detach();
    }

    pub(super) fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.scope = scope;
        self.reload(cx);
    }

    pub(super) fn set_project(&mut self, id: String, cx: &mut Context<Self>) {
        self.project_id = Some(id);
        self.reload(cx);
    }

    pub(super) fn set_state(&mut self, state: StateFilter, cx: &mut Context<Self>) {
        self.state = state;
        self.reload(cx);
    }

    pub(super) fn set_draft(&mut self, draft: DraftFilter, cx: &mut Context<Self>) {
        self.draft = draft;
        self.reload(cx);
    }

    pub(super) fn set_checks(&mut self, checks: ChecksFilter, cx: &mut Context<Self>) {
        self.checks = checks;
        self.refilter(cx);
    }

    pub(super) fn set_review(&mut self, review: ReviewFilter, cx: &mut Context<Self>) {
        self.review = review;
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
        self.list_state.reset(shown.len());
        self.shown = std::rc::Rc::new(shown);
        cx.notify();
    }
}

impl Render for PullRequestsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let body: AnyElement = if self.detail.is_some() {
            self.render_detail(&theme, window, cx)
        } else {
            self.render_list(&theme, cx)
        };
        div()
            .id("pull-requests-page")
            .size_full()
            .bg(theme.canvas)
            .flex()
            .justify_center()
            .child(
                div()
                    .h_full()
                    .w_full()
                    .max_w(px(920.0))
                    .flex()
                    .flex_col()
                    .child(body),
            )
    }
}
