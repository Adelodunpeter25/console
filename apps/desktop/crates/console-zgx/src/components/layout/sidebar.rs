use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use console_core::{ProjectInfo, ProjectInfoExt, SessionHeaderExt, SessionListItem};
use zgx::{
    compose::{View, prelude::*},
    cursor::Cursor,
    reactive::Signal,
    theme::token,
};

use crate::{
    components::primitives::{ContextMenuHandle, MenuAlign, MenuItem, dropdown_menu},
    icons::{IconName, app_icon},
};

use super::{
    Action, Action1, SessionRowMeta, pinned_group_header, project_header,
    render_sidebar_session_item, search_results_group_header, settled_group_header,
    workspaces_label,
};

/// One unsent prompt draft, with preview and target session if any.
#[derive(Clone, Debug)]
pub struct DraftSummary {
    pub session_id: Option<String>,
    pub title: String,
    pub preview: String,
    pub project_name: Option<String>,
    pub updated_at: i64,
}

/// One environment (server) the sidebar can filter its list by, standing in
/// for the GPUI port's `settings::EnvironmentRow`. A row that is not
/// `reachable` shows in the server-offline strip.
#[derive(Clone, Debug)]
pub struct EnvironmentRow {
    pub id: String,
    pub name: String,
    pub reachable: bool,
}

/// Collapsed-project key for sessions without a known project.
pub const NO_PROJECT_KEY: &str = "none";

/// Display project names as sentence case without changing the persisted name.
fn sentence_case_project_name(name: &str) -> String {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    first.to_uppercase().chain(chars).collect()
}

/// A row of the sidebar's session list.
#[derive(Clone)]
enum SidebarRow {
    /// Position into the sidebar's shared session list.
    Session(usize),
    /// Settled section header — always the last section of the list.
    SettledHeader(usize),
    EmptySearch,
    /// Pinned section header, shown above the pinned rows.
    PinnedHeader(usize),
    /// "My workspaces" label that heads Pinned and the project cards.
    WorkspacesLabel,
    /// Project section header: display name plus the collapse key (project id
    /// or [`NO_PROJECT_KEY`]).
    ProjectHeader {
        name: String,
        key: String,
        count: usize,
        collapsed: bool,
    },
}

/// The project a session belongs to: its id, or `None` (No Project).
pub type ProjectSectionKey = Option<String>;

/// Split item positions `0..len` into active and settled, the settled ones
/// most recently settled first.
pub fn partition_settled(
    len: usize,
    is_settled: impl Fn(usize) -> bool,
    settled_at: impl Fn(usize) -> i64,
) -> (Vec<usize>, Vec<usize>) {
    let mut active = Vec::new();
    let mut settled = Vec::new();
    for index in 0..len {
        if is_settled(index) {
            settled.push(index);
        } else {
            active.push(index);
        }
    }
    settled.sort_by_key(|&index| std::cmp::Reverse(settled_at(index)));
    (active, settled)
}

/// Bucket item positions `0..len` by project section, ordered by when each
/// project was added (newest project first, `None` always last), while sorting
/// positions within each section most recent first. Callers keep the shared
/// item collection and resolve each position on demand.
pub fn group_indices_by_project(
    len: usize,
    project_key: impl Fn(usize) -> ProjectSectionKey,
    timestamp: impl Fn(usize) -> i64,
    project_created_at: impl Fn(&str) -> i64,
) -> Vec<(ProjectSectionKey, Vec<usize>)> {
    let mut buckets: HashMap<ProjectSectionKey, Vec<usize>> = HashMap::new();
    for index in 0..len {
        buckets.entry(project_key(index)).or_default().push(index);
    }
    let mut grouped: Vec<(ProjectSectionKey, Vec<usize>)> = buckets
        .into_iter()
        .map(|(key, mut positions)| {
            positions.sort_by_key(|&index| std::cmp::Reverse(timestamp(index)));
            (key, positions)
        })
        .collect();
    // Most recently added project first; `None` (no project) always last.
    grouped.sort_by(
        |(key_a, _), (key_b, _)| match (key_a.as_deref(), key_b.as_deref()) {
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(_), None) => std::cmp::Ordering::Less,
            (Some(a), Some(b)) => project_created_at(b)
                .cmp(&project_created_at(a))
                .then_with(|| a.cmp(b)),
            (None, None) => std::cmp::Ordering::Equal,
        },
    );
    grouped
}

/// The full sidebar: search row, environment filter, server-health strip,
/// grouped session list, settings footer and resize edge.
///
/// Not carried over from the GPUI port: the virtualized `ListState` (zgx's
/// `scroll` viewport keeps child geometry instead), row fade-in animations,
/// the spring collapse animation, drag-to-workspace, the keyboard-bound
/// rename/search actions, and the fade tracker (`SidebarScrollTracker`,
/// `SidebarRowKey`, `resolve_scroll_offset_after_row_change`).
#[allow(clippy::too_many_arguments)]
pub struct SidebarView {
    pub visible: bool,
    pub loading: bool,
    pub width: f32,
    pub sessions: Rc<[SessionListItem]>,
    pub projects: Rc<[ProjectInfo]>,
    pub selected_session_id: Option<String>,
    /// Collapsed project sections (project id or [`NO_PROJECT_KEY`]).
    pub collapsed_projects: Rc<HashSet<String>>,
    /// Sessions with a locally active run, keyed by session id with the run's
    /// Unix-second start time. Each running chat row shows its own Working
    /// indicator — one per pane — instead of a single derived id that could
    /// attach the indicator to the wrong chat after a pane switch.
    pub running_sessions: HashMap<String, i64>,
    /// Sessions waiting for a permission or question response, keyed by
    /// session id. Each shows its own Waiting indicator.
    pub waiting_sessions: HashSet<String>,
    /// Unsent prompt drafts, each with preview and target session if any.
    pub draft_summaries: Vec<DraftSummary>,
    /// Sessions with an active or paused automation.
    pub automation_sessions: HashSet<String>,
    /// Sessions with an active webhook subscription.
    pub webhook_sessions: HashSet<String>,
    /// Host badge per session id (omitted for local host by default).
    pub host_badges: HashMap<String, SessionRowMeta>,
    /// Active environment filter (`None` = all environments).
    pub env_filter: Option<String>,
    pub env_filter_open: Option<Signal<bool>>,
    pub on_select_env_filter: Option<Action1<Option<String>>>,
    /// Whether the Pinned section is collapsed (rows hidden, header chevron
    /// flipped).
    pub pinned_collapsed: bool,
    pub workspaces_collapsed: bool,
    /// Whether the Settled section at the bottom of the list is collapsed.
    /// Settled chats hide behind it; the section is omitted when empty.
    pub settled_collapsed: bool,
    pub environments: Vec<EnvironmentRow>,
    /// Reprobe every unreachable server and restart its event stream now.
    pub on_retry_unreachable: Option<Action>,
    pub search_active: bool,
    pub search_query: String,
    pub search_input: Option<Signal<String>>,
    pub on_start_search: Option<Action>,
    pub on_clear_search: Option<Action>,
    pub on_close_search: Option<Action>,
    on_select_session: Action1<String>,
    on_open_in_new_window: Action1<String>,
    on_new_chat: Action,
    on_new_chat_in_project: Action1<String>,
    on_search: Action,
    on_toggle_project: Action1<String>,
    on_toggle_pinned: Action,
    on_toggle_workspaces: Action,
    on_toggle_settled: Action,
    on_rename_session: Action1<String>,
    on_commit_rename: Action,
    on_cancel_rename: Action,
    on_toggle_pin_session: Action1<String>,
    on_settle_session: Action1<String>,
    on_unsettle_session: Action1<String>,
    on_toggle_read_session: Action1<String>,
    on_delete_session: Action1<String>,
    renaming_session_id: Option<String>,
    rename_input: Option<Signal<String>>,
    on_resize_start: Action1<f32>,
    on_open_settings: Action,
}

impl SidebarView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        visible: bool,
        width: f32,
        sessions: Rc<[SessionListItem]>,
        projects: Rc<[ProjectInfo]>,
        selected_session_id: Option<String>,
        collapsed_projects: Rc<HashSet<String>>,
        running_sessions: HashMap<String, i64>,
        waiting_sessions: HashSet<String>,
        draft_summaries: Vec<DraftSummary>,
        pinned_collapsed: bool,
        workspaces_collapsed: bool,
        settled_collapsed: bool,
        environments: Vec<EnvironmentRow>,
        on_select_session: Action1<String>,
        on_open_in_new_window: Action1<String>,
        on_new_chat: Action,
        on_new_chat_in_project: Action1<String>,
        on_search: Action,
        on_toggle_project: Action1<String>,
        on_toggle_pinned: Action,
        on_toggle_workspaces: Action,
        on_toggle_settled: Action,
        on_rename_session: Action1<String>,
        on_commit_rename: Action,
        on_cancel_rename: Action,
        on_toggle_pin_session: Action1<String>,
        on_settle_session: Action1<String>,
        on_unsettle_session: Action1<String>,
        on_toggle_read_session: Action1<String>,
        on_delete_session: Action1<String>,
        renaming_session_id: Option<String>,
        rename_input: Option<Signal<String>>,
        on_resize_start: Action1<f32>,
        on_open_settings: Action,
    ) -> Self {
        Self {
            visible,
            loading: false,
            width,
            sessions,
            projects,
            selected_session_id,
            collapsed_projects,
            running_sessions,
            waiting_sessions,
            draft_summaries,
            automation_sessions: HashSet::new(),
            webhook_sessions: HashSet::new(),
            host_badges: HashMap::new(),
            env_filter: None,
            env_filter_open: None,
            on_select_env_filter: None,
            pinned_collapsed,
            workspaces_collapsed,
            settled_collapsed,
            environments,
            on_retry_unreachable: None,
            search_active: false,
            search_query: String::new(),
            search_input: None,
            on_start_search: None,
            on_clear_search: None,
            on_close_search: None,
            on_select_session,
            on_open_in_new_window,
            on_new_chat,
            on_new_chat_in_project,
            on_search,
            on_toggle_project,
            on_toggle_pinned,
            on_toggle_workspaces,
            on_toggle_settled,
            on_rename_session,
            on_commit_rename,
            on_cancel_rename,
            on_toggle_pin_session,
            on_settle_session,
            on_unsettle_session,
            on_toggle_read_session,
            on_delete_session,
            renaming_session_id,
            rename_input,
            on_resize_start,
            on_open_settings,
        }
    }

    pub fn search(
        mut self,
        active: bool,
        query: String,
        input: Option<Signal<String>>,
        on_start: Action,
        on_clear: Action,
        on_close: Action,
    ) -> Self {
        self.search_active = active;
        self.search_query = query;
        self.search_input = input;
        self.on_start_search = Some(on_start);
        self.on_clear_search = Some(on_clear);
        self.on_close_search = Some(on_close);
        self
    }

    pub fn scheduled_sessions(
        mut self,
        automation_sessions: HashSet<String>,
        webhook_sessions: HashSet<String>,
    ) -> Self {
        self.automation_sessions = automation_sessions;
        self.webhook_sessions = webhook_sessions;
        self
    }

    pub fn multihost(
        mut self,
        host_badges: HashMap<String, SessionRowMeta>,
        env_filter: Option<String>,
        env_filter_open: Signal<bool>,
        on_select_env_filter: Action1<Option<String>>,
    ) -> Self {
        self.host_badges = host_badges;
        self.env_filter = env_filter;
        self.env_filter_open = Some(env_filter_open);
        self.on_select_env_filter = Some(on_select_env_filter);
        self
    }

    /// The action behind the sidebar's "server offline" strip.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn retry_unreachable(mut self, retry: Action) -> Self {
        self.on_retry_unreachable = Some(retry);
        self
    }

    pub fn render(self, offset: Signal<f32>) -> View {
        let projects = self.projects.clone();
        let selected_id = self.selected_session_id.clone();
        let has_sessions = !self.sessions.is_empty();
        let sessions = self.sessions.clone();

        // Settled chats leave every active section (pinned, project) and
        // gather in their own Settled section at the bottom.
        let is_settled = |index: usize| sessions[index].settled_at.is_some();
        let settled_at = |index: usize| sessions[index].settled_at.unwrap_or(0);
        let (active_positions, settled_positions) =
            partition_settled(sessions.len(), is_settled, settled_at);
        let active: HashSet<usize> = active_positions.iter().copied().collect();
        let has_settled = !settled_positions.is_empty();
        let session_timestamp = |index: usize| sessions[index].sort_timestamp();
        let is_pinned = |index: usize| sessions[index].pinned_at.is_some();
        let pinned_positions: Vec<usize> = (0..sessions.len())
            .filter(|&index| is_pinned(index) && active.contains(&index))
            .collect();
        let visible_positions: HashSet<usize> = (0..sessions.len())
            .filter(|&index| !is_pinned(index) && active.contains(&index))
            .collect();
        let project_key = |index: usize| -> ProjectSectionKey {
            let session = &sessions[index];
            projects
                .iter()
                .find(|project| project.matches_session(session))
                .map(|project| project.id.clone())
        };
        let project_name_for = |key: &ProjectSectionKey| -> String {
            match key {
                Some(id) => projects
                    .iter()
                    .find(|project| &project.id == id)
                    .map(|project| sentence_case_project_name(&project.name))
                    .unwrap_or_else(|| "Unknown Project".to_string()),
                None => "No Project".to_string(),
            }
        };
        let project_created_at = |id: &str| {
            projects
                .iter()
                .find(|project| project.id == id)
                .map(|project| project.created_at)
                .unwrap_or(i64::MIN)
        };
        let project_sections: Vec<(ProjectSectionKey, String, Vec<usize>)> =
            group_indices_by_project(
                sessions.len(),
                project_key,
                session_timestamp,
                project_created_at,
            )
            .into_iter()
            .map(|(key, positions)| {
                let filtered: Vec<usize> = positions
                    .into_iter()
                    .filter(|index| visible_positions.contains(index))
                    .collect();
                let name = project_name_for(&key);
                (key, name, filtered)
            })
            .filter(|(_, _, positions)| !positions.is_empty())
            .collect();
        let collapse_key = |key: &ProjectSectionKey| -> String {
            key.clone().unwrap_or_else(|| NO_PROJECT_KEY.to_string())
        };

        let has_pinned = !pinned_positions.is_empty();

        // While searching, a single Search Results header replaces all section
        // headers.
        let is_searching = self.search_active && !self.search_query.trim().is_empty();

        // Scrollable rows: when search is active with a non-empty query, shows
        // matching sessions directly under the Search Results header. When the
        // query is empty (or search is inactive), shows the normal pinned,
        // new-chat draft, and project sections.
        let mut list_rows: Vec<SidebarRow> = Vec::new();
        if is_searching {
            let mut ordered_positions: Vec<usize> = Vec::new();
            ordered_positions.extend(pinned_positions.iter().copied());
            for (_, _, positions) in &project_sections {
                ordered_positions.extend(positions.iter().copied());
            }
            ordered_positions.extend(settled_positions.iter().copied());
            let in_ordered: HashSet<usize> = ordered_positions.iter().copied().collect();
            for index in 0..sessions.len() {
                if !in_ordered.contains(&index) {
                    ordered_positions.push(index);
                }
            }

            let query_lower = self.search_query.trim().to_lowercase();
            let matching_positions: Vec<usize> = ordered_positions
                .into_iter()
                .filter(|&index| {
                    let session = &sessions[index];
                    session
                        .display_title()
                        .to_lowercase()
                        .contains(&query_lower)
                        || session.title.to_lowercase().contains(&query_lower)
                })
                .collect();

            if matching_positions.is_empty() {
                list_rows.push(SidebarRow::EmptySearch);
            } else {
                list_rows.extend(matching_positions.into_iter().map(SidebarRow::Session));
            }
        } else {
            if has_pinned || has_settled || !project_sections.is_empty() {
                list_rows.push(SidebarRow::WorkspacesLabel);
            }
            if !self.workspaces_collapsed {
                if has_pinned {
                    list_rows.push(SidebarRow::PinnedHeader(pinned_positions.len()));
                    if !self.pinned_collapsed {
                        list_rows.extend(pinned_positions.iter().copied().map(SidebarRow::Session));
                    }
                }
                for (key, name, positions) in project_sections {
                    let key = collapse_key(&key);
                    let collapsed = self.collapsed_projects.contains(&key);
                    list_rows.push(SidebarRow::ProjectHeader {
                        name,
                        key,
                        count: positions.len(),
                        collapsed,
                    });
                    if !collapsed {
                        list_rows.extend(positions.into_iter().map(SidebarRow::Session));
                    }
                }
                // Settled chats always come last, in their own
                // collapsed-by-default section, most recently settled first.
                if has_settled {
                    list_rows.push(SidebarRow::SettledHeader(settled_positions.len()));
                    if !self.settled_collapsed {
                        list_rows
                            .extend(settled_positions.iter().copied().map(SidebarRow::Session));
                    }
                }
            }
        }

        let draft_sessions: HashSet<String> = self
            .draft_summaries
            .iter()
            .filter_map(|draft| draft.session_id.clone())
            .collect();

        // The row builder borrows the view's shared data; rows are placed
        // eagerly under the scroll viewport, so no 'static clone dance is
        // needed.
        let sessions_for_rows = sessions.clone();
        let projects_for_rows = projects.clone();
        let selected_for_rows = selected_id.clone();
        let running_for_rows = self.running_sessions.clone();
        let waiting_for_rows = self.waiting_sessions.clone();
        let drafts_for_rows = draft_sessions.clone();
        let automation_for_rows = self.automation_sessions.clone();
        let webhook_for_rows = self.webhook_sessions.clone();
        let badges_for_rows = self.host_badges.clone();
        let select_for_rows = self.on_select_session.clone();
        let open_for_rows = self.on_open_in_new_window.clone();
        let rename_for_rows = self.on_rename_session.clone();
        let commit_rename_for_rows = self.on_commit_rename.clone();
        let cancel_rename_for_rows = self.on_cancel_rename.clone();
        let pin_for_rows = self.on_toggle_pin_session.clone();
        let settle_for_rows = self.on_settle_session.clone();
        let unsettle_for_rows = self.on_unsettle_session.clone();
        let read_for_rows = self.on_toggle_read_session.clone();
        let delete_for_rows = self.on_delete_session.clone();
        let renaming_for_rows = self.renaming_session_id.clone();
        let rename_input_for_rows = self.rename_input.clone();
        let workspaces_collapsed = self.workspaces_collapsed;
        let pinned_collapsed = self.pinned_collapsed;
        let settled_collapsed = self.settled_collapsed;
        let toggle_workspaces = self.on_toggle_workspaces.clone();
        let toggle_pinned = self.on_toggle_pinned.clone();
        let toggle_settled = self.on_toggle_settled.clone();
        let toggle_project = self.on_toggle_project.clone();
        let new_chat_in_project = self.on_new_chat_in_project.clone();

        let row_count = list_rows.len();
        let row_at = move |index: usize| -> View {
            let Some(row) = list_rows.get(index) else {
                return div();
            };
            // Session rows indent one card's worth under their section header
            // unless the list is showing search results.
            let indent = matches!(row, SidebarRow::Session(_)) && !is_searching;
            let row = match row {
                SidebarRow::Session(session_index) => {
                    let Some(session) = sessions_for_rows.get(*session_index).cloned() else {
                        return div();
                    };
                    // Resolve this row's own running/waiting/draft state from
                    // the per-session maps so each chat shows its own
                    // indicator.
                    let session_id = session.id.clone();
                    let running_started_at = running_for_rows.get(&session_id).copied();
                    let is_waiting = waiting_for_rows.contains(&session_id);
                    let has_draft = drafts_for_rows.contains(&session_id);
                    let has_automation = automation_for_rows.contains(&session_id);
                    let has_webhook = webhook_for_rows.contains(&session_id);
                    let host_badge = badges_for_rows.get(&session_id).cloned();
                    let mut item = render_sidebar_session_item(
                        session,
                        &projects_for_rows,
                        selected_for_rows.as_deref(),
                        running_started_at,
                        is_waiting,
                        has_draft,
                        has_automation,
                        has_webhook,
                        host_badge,
                        &select_for_rows,
                        &open_for_rows,
                        &rename_for_rows,
                        &commit_rename_for_rows,
                        &cancel_rename_for_rows,
                        &pin_for_rows,
                        &settle_for_rows,
                        &unsettle_for_rows,
                        &read_for_rows,
                        &delete_for_rows,
                        renaming_for_rows.as_deref(),
                        rename_input_for_rows.clone(),
                    );
                    if indent {
                        item = div().pl(6.).w_full().child(item);
                    }
                    item
                }
                SidebarRow::SettledHeader(count) => {
                    settled_group_header(*count, settled_collapsed, toggle_settled.clone())
                }
                SidebarRow::WorkspacesLabel => {
                    workspaces_label(workspaces_collapsed, toggle_workspaces.clone())
                }
                SidebarRow::PinnedHeader(count) => {
                    pinned_group_header(*count, pinned_collapsed, toggle_pinned.clone())
                }
                SidebarRow::ProjectHeader {
                    name,
                    key,
                    count,
                    collapsed,
                } => project_header(
                    name.clone(),
                    key.clone(),
                    *count,
                    *collapsed,
                    new_chat_in_project.clone(),
                    toggle_project.clone(),
                ),
                SidebarRow::EmptySearch => text("No matching sessions")
                    .px(10.)
                    .py(12.)
                    .text_size(12.5)
                    .text_color(token("console.text_tertiary")),
            };
            div().w_full().pb(2.).child(row)
        };

        let session_list_rows: Vec<View> = (0..row_count).map(row_at).collect();
        let session_list = scroll(offset).grow().min_h(0.).scrollbar(false).child(
            column()
                .w_full()
                .items_stretch()
                .children(session_list_rows),
        );

        let compose_button = row()
            .id("btn-new-chat")
            .w(32.)
            .h(32.)
            .shrink_0()
            .rounded(7.)
            .items_center()
            .justify_center()
            .text_color(token("console.text_secondary"))
            .hover(|style| style.bg(token("console.sidebar_item")))
            .active(|style| style.bg(token("console.overlay_strong")))
            .tooltip("New task")
            .child(app_icon(IconName::Compose, 16.))
            .on_click({
                let on_new = self.on_new_chat.clone();
                move || on_new()
            });

        let search_row = if self.search_active {
            let on_clear = self.on_clear_search.clone();
            let has_query = !self.search_query.trim().is_empty();
            let clear_tooltip = if has_query {
                "Clear search"
            } else {
                "Close search (Esc)"
            };
            // The GPUI port closes search through a bound Escape action; zgx
            // has no key-context actions, so the X button does both jobs.
            row()
                .id("sidebar-search-active")
                .grow()
                .min_w(0.)
                .h(32.)
                .px(6.)
                .rounded(7.)
                .items_center()
                .gap(10.)
                .text_size(13.)
                .child(
                    row()
                        .w(20.)
                        .h(20.)
                        .shrink_0()
                        .items_center()
                        .justify_center()
                        .child(app_icon(IconName::Search, 16.)),
                )
                .child(match self.search_input.clone() {
                    Some(input) => text_input("Search", input)
                        .grow()
                        .min_w(0.)
                        .h_full()
                        .rounded(6.)
                        .bg(token("console.surface"))
                        .text_color(token("console.text"))
                        .text_size(13.),
                    None => text(self.search_query.clone())
                        .grow()
                        .min_w(0.)
                        .text_size(13.),
                })
                .child(
                    row()
                        .id("btn-clear-search")
                        .w(18.)
                        .h(18.)
                        .shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded(4.)
                        .text_color(token("console.text_tertiary"))
                        .hover(|style| style.bg(token("console.overlay")))
                        .active(|style| style.bg(token("console.overlay_strong")))
                        .tooltip(clear_tooltip)
                        .child(app_icon(IconName::X, 12.))
                        .when_some(on_clear, |el, on_clear| el.on_click(move || on_clear())),
                )
        } else {
            let on_start = self
                .on_start_search
                .clone()
                .unwrap_or_else(|| self.on_search.clone());
            row()
                .id("btn-search")
                .grow()
                .min_w(0.)
                .h(32.)
                .px(6.)
                .rounded(7.)
                .items_center()
                .text_color(token("console.text_secondary"))
                .hover(|style| style.bg(token("console.sidebar_item")))
                .active(|style| style.bg(token("console.overlay_strong")))
                .child(
                    row()
                        .items_center()
                        .gap(10.)
                        .child(
                            row()
                                .w(20.)
                                .h(20.)
                                .shrink_0()
                                .items_center()
                                .justify_center()
                                .child(app_icon(IconName::Search, 16.)),
                        )
                        .child(
                            text("Search")
                                .min_w(0.)
                                .truncate()
                                .text_size(13.)
                                .text_color(token("console.text_secondary")),
                        ),
                )
                .on_click(move || on_start())
        };

        let environments = self.environments.clone();
        let unreachable: Vec<EnvironmentRow> = environments
            .iter()
            .filter(|environment| !environment.reachable)
            .cloned()
            .collect();

        let mut content = column()
            .id("console-sidebar")
            .w_full()
            .h_full()
            .relative()
            .px(12.)
            .bg(token("console.sidebar"))
            .border(1.)
            .border_color(token("console.border"))
            .flex()
            .flex_col()
            // Action rows (New Chat & Search) — the unified window title bar
            // owns the sidebar toggle now, so the sidebar starts here.
            .child(
                row()
                    .pt(4.)
                    .pb(4.)
                    .items_center()
                    .gap_x(4.)
                    .child(search_row)
                    .when(!self.search_active, |el| el.child(compose_button)),
            );

        // Environment filter: one entry per environment, the active one
        // marked. The GPUI port renders a dropdown menu through a context-menu
        // handle; zgx gets an anchored popover on an owned open signal.
        if environments.len() > 1
            && let (Some(env_filter_open), Some(on_select_filter)) = (
                self.env_filter_open.clone(),
                self.on_select_env_filter.clone(),
            )
        {
            let active_label = self
                .env_filter
                .as_deref()
                .and_then(|id| environments.iter().find(|environment| environment.id == id))
                .map(|environment| environment.name.clone())
                .unwrap_or_else(|| "All environments".to_string());
            let envs_for_menu = environments.clone();
            let current_filter = self.env_filter.clone();
            let menu_handle = ContextMenuHandle::from_signal(env_filter_open.clone());

            let trigger = row()
                .id("sidebar-env-filter")
                .h(24.)
                .px(8.)
                .rounded(6.)
                .bg(token("console.overlay"))
                .text_color(token("console.text_secondary"))
                .items_center()
                .gap_x(5.)
                .child(app_icon(IconName::Server, 11.))
                .child(text(active_label).min_w(0.).truncate().text_size(11.5))
                .child(app_icon(IconName::ChevronDown, 11.))
                .on_click({
                    let open = env_filter_open.clone();
                    move || {
                        open.set(true);
                    }
                });

            let mut entries = Vec::new();
            let close = env_filter_open.clone();
            let on_all = on_select_filter.clone();
            entries.push(MenuItem::new("All environments", move || {
                close.set(false);
                on_all(None);
            }));
            for environment in &envs_for_menu {
                let env_id = environment.id.clone();
                let on_one = on_select_filter.clone();
                let close = env_filter_open.clone();
                let selected = current_filter.as_deref() == Some(&environment.id);
                let label = if environment.reachable {
                    environment.name.clone()
                } else {
                    format!("{} (unreachable)", environment.name)
                };
                entries.push(
                    MenuItem::new(label, move || {
                        close.set(false);
                        on_one(Some(env_id.clone()));
                    })
                    .selected(selected),
                );
            }

            content = content.child(div().pb(4.).flex().items_center().child(dropdown_menu(
                trigger,
                "sidebar-env-filter-menu",
                &menu_handle,
                MenuAlign::BelowLeft,
                entries,
            )));
        }

        if !unreachable.is_empty() {
            let retry_label = if unreachable.len() > 1 {
                "Retry all"
            } else {
                "Retry"
            };
            let label = if unreachable.len() == 1 {
                format!("Can't reach {}", unreachable[0].name)
            } else if unreachable.len() == environments.len() {
                "Connection problem".to_string()
            } else {
                format!("{} servers offline", unreachable.len())
            };
            content = content.child(
                row()
                    .id("sidebar-server-health")
                    .mt(2.)
                    .mb(6.)
                    .h(30.)
                    .px(8.)
                    .rounded(7.)
                    .bg(token("console.overlay"))
                    .border(1.)
                    .border_color(token("console.badge"))
                    .items_center()
                    .gap(7.)
                    .child(app_icon(IconName::TriangleAlert, 12.))
                    .child(
                        text(label)
                            .grow()
                            .min_w(0.)
                            .truncate()
                            .text_size(11.5)
                            .text_color(token("console.text_secondary")),
                    )
                    .when_some(self.on_retry_unreachable.clone(), |el, retry| {
                        el.child(
                            text(retry_label)
                                .id("sidebar-server-retry")
                                .shrink_0()
                                .px(5.)
                                .py(2.)
                                .rounded(5.)
                                .text_size(11.5)
                                .text_color(token("console.accent"))
                                .hover(|style| style.bg(token("console.overlay")))
                                .active(|style| style.bg(token("console.overlay_strong")))
                                .on_click(move || retry()),
                        )
                    }),
            );
        }

        if is_searching {
            content = content.child(search_results_group_header("Search Results"));
        }

        content = content
            // Session list container: the remaining groups' headers and all
            // sessions live here and scroll; toggling a group only changes
            // this container's content, never the pinned row above. The
            // sidebar's 12px inset applies left and right to every row.
            .child(
                div()
                    .id("sidebar-session-list")
                    .grow()
                    .min_h(0.)
                    .relative()
                    .child(session_list)
                    .when(!has_sessions && self.loading, |el| {
                        el.child(
                            column()
                                .absolute()
                                .top(0.)
                                .bottom(0.)
                                .left(0.)
                                .right(0.)
                                .pt(12.)
                                .gap_y(8.)
                                .children((0..5).map(|i| {
                                    let w = if i % 2 == 0 { 160. } else { 120. };
                                    row()
                                        .h(28.)
                                        .px(8.)
                                        .rounded(6.)
                                        .items_center()
                                        .gap(8.)
                                        .child(div().w(14.).h(14.).rounded(4.).bg(token("console.overlay")))
                                        .child(div().w(w).h(10.).rounded(4.).bg(token("console.overlay")))
                                }))
                        )
                    })
                    .when(!has_sessions && !self.loading, |el| {
                        el.child(
                            column()
                                .absolute()
                                .top(0.)
                                .bottom(0.)
                                .left(0.)
                                .right(0.)
                                .items_center()
                                .justify_center()
                                .gap_y(6.)
                                .child(app_icon(IconName::Folder, 20.))
                                .child(
                                    text("No tasks yet")
                                        .text_size(12.)
                                        .text_color(token("console.text_tertiary")),
                                ),
                        )
                    }),
            )
            // Footer: Settings + Server Dropdown
            .child(
                row()
                    .shrink_0()
                    .h(40.)
                    .px(2.)
                    .items_center()
                    .justify_between()
                    .child({
                        let on_open_settings = self.on_open_settings.clone();
                        row()
                            .id("open-settings")
                            .w(26.)
                            .h(26.)
                            .rounded(6.)
                            .items_center()
                            .justify_center()
                            .text_color(token("console.text_tertiary"))
                            .hover(|style| style.bg(token("console.overlay")))
                            .active(|style| style.bg(token("console.overlay_strong")))
                            .tooltip("Settings")
                            .child(app_icon(IconName::Settings, 15.))
                            .on_click(move || on_open_settings())
                    }),
            )
            // The divider is also the resize target. Keep the hit area a few
            // pixels wide without changing the visible border position.
            .child(
                div()
                    .id("sidebar-resize-handle")
                    .absolute()
                    .top(0.)
                    .bottom(0.)
                    .right(-3.)
                    .w(6.)
                    .cursor(Cursor::EwResize)
                    .on_click({
                        let on_resize_start = self.on_resize_start.clone();
                        let width = self.width;
                        move || on_resize_start(width)
                    }),
            );

        // Collapse animation: the GPUI port drives width with a spring; zgx
        // has no spring animation, so hiding clamps the width to zero and
        // fades the whole column at once.
        content.when(!self.visible, |style| style.opacity(0.))
    }
}
