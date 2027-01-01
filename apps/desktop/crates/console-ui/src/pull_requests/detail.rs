use std::rc::Rc;

use console_core::types::{
    ChangesRow, PullRequestCheck, PullRequestCommit, PullRequestDetail, PullRequestFile,
    PullRequestSummary,
};
use gpui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder,
    px,
};

use super::list::{pill, state_color};
use super::view::{
    DetailState, DetailTab, FileDiff, FilesState, Load, PrKey, PullRequestsView, TimelineEntry,
};
use crate::markdown::render::{
    self as markdown_render, Ctx, MONO_FAMILY, MarkdownView, Metrics, Palette, ParsedMarkdown,
    TranscriptSelection, markdown,
};
use crate::primitives::menu::{MenuAlign, MenuItem, dropdown_menu};
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;
use crate::utils::time::format_commit_time_ago;
use crate::viewer::render_review_entry;

/// How many rows from the end of the files list the next page is requested.
const FILES_PREFETCH_ROWS: usize = 12;
/// The server sends at most this many commits.
const COMMITS_LIMIT: usize = 100;

impl PullRequestsView {
    pub(super) fn open_detail(&mut self, key: PrKey, cx: &mut Context<Self>) {
        self.selection.clear();
        let server_key = self.server_id.clone().unwrap_or_default();
        let state = DetailState {
            key: key.clone(),
            detail: Load::Loading,
            files: FilesState::new(),
            tab: DetailTab::Overview,
            open_files: Default::default(),
            diffs: Default::default(),
            rows_cache: Default::default(),
            merging: false,
            marking_ready: false,
            merge_error: None,
            merged: false,
            body_md: None,
            timeline: Default::default(),
            overview_list: gpui::ListState::new(1, gpui::ListAlignment::Top, px(200.0)),
            files_list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(240.0)),
        };
        // A pull request seen before shows what it had at once; the fetch below
        // refreshes it. Only one never opened starts from the skeleton.
        let cached = self.cache.details.get(&(server_key, key.clone())).cloned();
        self.detail = Some(state);
        if let Some(cached) = cached {
            self.show_detail(key, cached, cx);
        }
        self.fetch_detail(cx);
        cx.notify();
    }

    pub(super) fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.selection.clear();
        self.detail = None;
        cx.notify();
    }

    /// Fetch the pull request itself: summary, checks, reviews, comments. The
    /// changed files are not part of it; they load when the Code tab opens.
    pub(super) fn fetch_detail(&mut self, cx: &mut Context<Self>) {
        let server_key = self.server_id.clone().unwrap_or_default();
        let Some(state) = &self.detail else { return };
        let key = state.key.clone();
        let Some(client) = self.client() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let detail = client
                .pull_requests
                .detail(&key.owner, &key.repo, key.number)
                .await;
            let _ = this.update(cx, |this, cx| {
                match &detail {
                    Ok(d) => {
                        this.cache
                            .details
                            .insert((server_key.clone(), key.clone()), d.clone());
                    }
                    Err(_) => {}
                }
                match detail {
                    Ok(d) => this.show_detail(key, d, cx),
                    Err(e) => {
                        if let Some(state) = this.detail.as_mut().filter(|s| s.key == key) {
                            // A failed refresh keeps what was already showing.
                            if !matches!(state.detail, Load::Ready(_)) {
                                state.detail = Load::Failed(e.to_string());
                            }
                            cx.notify();
                        }
                    }
                }
            });
        })
        .detach();
    }

    /// Parse the description and timeline off the UI thread, then show them;
    /// a busy pull request has hundreds of comment bodies.
    fn show_detail(&mut self, key: PrKey, detail: PullRequestDetail, cx: &mut Context<Self>) {
        let generation = self.detail_parse_generation.wrapping_add(1);
        self.detail_parse_generation = generation;
        cx.spawn(async move |this, cx| {
            let (detail, body, timeline) = cx
                .background_executor()
                .spawn(async move {
                    let body = parse_off_thread(&detail.body);
                    let timeline = timeline_parts(&detail);
                    (detail, body, timeline)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.detail_parse_generation != generation {
                    return;
                }
                let Some(state) = this.detail.as_mut().filter(|s| s.key == key) else {
                    return;
                };
                state.body_md = body.map(|p| std::rc::Rc::new(MarkdownView::from(p)));
                state.timeline = std::rc::Rc::new(
                    timeline
                        .into_iter()
                        .map(|(author, verb, at, body)| TimelineEntry {
                            author,
                            verb,
                            at,
                            body: body.map(|p| std::rc::Rc::new(MarkdownView::from(p))),
                        })
                        .collect(),
                );
                // A refresh of the same pull request must not jump the reader
                // back to the top, which `reset` would.
                let rows = 1 + state.timeline.len();
                let shown = state.overview_list.item_count();
                if rows >= shown {
                    state.overview_list.remeasure_items(0..shown);
                    state.overview_list.splice(shown..shown, rows - shown);
                } else {
                    state.overview_list.reset(rows);
                }
                state.detail = Load::Ready(detail);
                cx.notify();
            });
        })
        .detach();
    }

    /// Load the next page of changed files, or the first if none has been asked
    /// for. Called when the Code tab opens and again as the list nears its end.
    pub(super) fn load_files(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client() else {
            return;
        };
        let Some(state) = self.detail.as_mut() else {
            return;
        };
        let files = &mut state.files;
        if files.loading || (files.requested && files.cursor.is_none()) {
            return;
        }
        files.loading = true;
        files.requested = true;
        files.error = None;
        let cursor = files.cursor.clone();
        let key = state.key.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = client
                .pull_requests
                .files(&key.owner, &key.repo, key.number, cursor.as_deref())
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(state) = this.detail.as_mut().filter(|s| s.key == key) else {
                    return;
                };
                state.files.loading = false;
                match result {
                    Ok(page) => {
                        let before = state.files.files.len();
                        state.files.files.extend(page.files);
                        state.rows_cache.take();
                        state.files.cursor = page.has_more.then_some(page.cursor);
                        let after = state.files.files.len();
                        if before == 0 {
                            state.files_list.reset(after);
                        } else {
                            state.files_list.splice(before..before, after - before);
                        }
                    }
                    Err(error) => state.files.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Expand or collapse a file. Several can be open at once, like the Changes
    /// review: opening one fetches its patch, and collapsing keeps what was loaded.
    pub(super) fn toggle_file(&mut self, path: String, cx: &mut Context<Self>) {
        let client = self.client();
        let Some(state) = self.detail.as_mut() else {
            return;
        };
        let index = state.files.files.iter().position(|f| f.filename == path);
        if !state.open_files.remove(&path) {
            state.open_files.insert(path.clone());
            if !state.diffs.contains_key(&path) {
                state.diffs.insert(path.clone(), FileDiff::Loading);
                state.rows_cache.take();
                let key = state.key.clone();
                if let Some(client) = client {
                    cx.spawn(async move |this, cx| {
                        let result = client
                            .pull_requests
                            .file_diff(&key.owner, &key.repo, key.number, &path)
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            let diff = match result {
                                Ok(r) if r.too_large => FileDiff::TooLarge,
                                Ok(r) => FileDiff::Ready(r.parsed_diff),
                                Err(_) => FileDiff::Failed,
                            };
                            if let Some(state) = this.detail.as_mut().filter(|s| s.key == key) {
                                state.diffs.insert(path.clone(), diff);
                                state.rows_cache.take();
                                if let Some(ix) =
                                    state.files.files.iter().position(|f| f.filename == path)
                                {
                                    state.files_list.splice(ix..ix + 1, 1);
                                }
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
            }
        }
        if let Some(ix) = index {
            state.files_list.splice(ix..ix + 1, 1);
        }
        cx.notify();
    }

    fn mark_ready(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client() else {
            return;
        };
        let Some(state) = self.detail.as_mut() else {
            return;
        };
        if state.marking_ready {
            return;
        }
        let key = state.key.clone();
        state.marking_ready = true;
        state.merge_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = client
                .pull_requests
                .mark_ready(&key.owner, &key.repo, key.number)
                .await;
            let _ = this.update(cx, |this, cx| {
                let done = result.is_ok();
                if let Some(state) = this.detail.as_mut().filter(|s| s.key == key) {
                    state.marking_ready = false;
                    if let Err(e) = result {
                        state.merge_error = Some(e.to_string());
                    }
                }
                if done {
                    this.fetch_detail(cx);
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn merge(&mut self, method: String, cx: &mut Context<Self>) {
        let Some(client) = self.client() else {
            return;
        };
        let Some(state) = self.detail.as_mut() else {
            return;
        };
        let Load::Ready(detail) = &state.detail else {
            return;
        };
        if state.merging {
            return;
        }
        let head = detail.head_ref_oid.clone();
        let key = state.key.clone();
        state.merging = true;
        state.merge_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = client
                .pull_requests
                .merge(&key.owner, &key.repo, key.number, &method, &head, true)
                .await;
            let _ = this.update(cx, |this, cx| {
                let merged = result.is_ok();
                if let Some(state) = this.detail.as_mut().filter(|s| s.key == key) {
                    state.merging = false;
                    match result {
                        Ok(_) => state.merged = true,
                        Err(e) => state.merge_error = Some(e.to_string()),
                    }
                }
                if merged {
                    this.fetch_detail(cx);
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_detail(
        &mut self,
        theme: &Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = *theme;
        let entity = cx.entity().downgrade();
        let detail_only = self.detail_only;
        let Some(state) = &self.detail else {
            return div().into_any_element();
        };
        let key = state.key.clone();
        let tab = state.tab;
        let selection = self.selection.clone();

        let back: AnyElement = if detail_only {
            div().into_any_element()
        } else {
            div()
                .id("pull-request-back")
                .h(px(28.0))
                .pl(px(6.0))
                .pr(px(10.0))
                .rounded(px(7.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .cursor_pointer()
                .hover(|s| s.bg(theme.overlay))
                .text_size(px(12.5))
                .text_color(theme.text_secondary)
                .on_click(cx.listener(|this, _, _w, cx| this.close_detail(cx)))
                .child(app_icon(IconName::ChevronLeft, 14.0, theme.text_secondary))
                .child("Pull requests")
                .into_any_element()
        };

        let loaded = match &state.detail {
            Load::Ready(detail) => Some(detail),
            _ => None,
        };
        let files_label = match loaded.and_then(|d| d.summary.as_ref()) {
            Some(summary) => format!("Files changed {}", summary.changed_files),
            None => "Files changed".to_string(),
        };
        let commits_label = match loaded.map(|d| d.commits.len()) {
            Some(count) if count >= COMMITS_LIMIT => format!("Commits {count}+"),
            Some(count) => format!("Commits {count}"),
            None => "Commits".to_string(),
        };
        let tabs = div().flex().gap(px(22.0)).children(
            [
                (
                    DetailTab::Overview,
                    "pr-tab-overview",
                    "Overview".to_string(),
                ),
                (DetailTab::Files, "pr-tab-files", files_label),
                (DetailTab::Commits, "pr-tab-commits", commits_label),
            ]
            .map(|(value, id, label)| {
                let active = tab == value;
                div()
                    .id(id)
                    .pb(px(9.0))
                    .border_b_2()
                    .border_color(if active {
                        theme.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .cursor_pointer()
                    .text_size(px(13.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if active {
                        theme.text
                    } else {
                        theme.text_tertiary
                    })
                    .hover(|s| s.text_color(theme.text))
                    .on_click(cx.listener(move |this, _, _w, cx| {
                        if let Some(state) = this.detail.as_mut() {
                            state.tab = value;
                        }
                        this.selection.clear();
                        // The files are fetched when somebody looks at them.
                        if value == DetailTab::Files {
                            this.load_files(cx);
                        }
                        cx.notify();
                    }))
                    .child(label)
            }),
        );

        let mut external: Option<AnyElement> = None;
        let mut merge_control: Option<AnyElement> = None;
        let mut heading: Option<AnyElement> = None;
        if let Some(detail) = loaded
            && let Some(summary) = &detail.summary
        {
            heading = Some(title_block(&theme, summary, state.merged));
            if !summary.url.is_empty() {
                let url = summary.url.clone();
                external = Some(
                    div()
                        .id("pull-request-external")
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded(px(8.0))
                        .bg(theme.surface)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.overlay))
                        .text_size(px(12.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.text)
                        .on_click(move |_, _w, cx| cx.open_url(&url))
                        .child(app_icon(IconName::ExternalLink, 13.0, theme.text_secondary))
                        .child("GitHub")
                        .into_any_element(),
                );
            }
            if summary.state == "open" && !state.merged {
                merge_control = Some(self.merge_control(
                    &theme,
                    detail,
                    state.merging,
                    state.marking_ready,
                    entity,
                ));
            }
        }

        let body: AnyElement = match &state.detail {
            Load::Loading => match tab {
                DetailTab::Overview => skeleton_detail(theme),
                DetailTab::Files => self.code_tab(&theme, state, cx),
                DetailTab::Commits => skeleton_files(theme),
            },
            Load::Failed(message) => div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(theme.danger)
                        .child(message.clone()),
                )
                .child(
                    div()
                        .id("pull-request-detail-retry")
                        .px(px(14.0))
                        .h(px(30.0))
                        .rounded(px(8.0))
                        .bg(theme.surface)
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.overlay))
                        .text_size(px(13.0))
                        .text_color(theme.text)
                        .on_click(cx.listener(|this, _, _window, cx| {
                            if let Some(state) = this.detail.as_mut() {
                                state.detail = Load::Loading;
                            }
                            this.fetch_detail(cx);
                            cx.notify();
                        }))
                        .child("Retry"),
                )
                .into_any_element(),
            Load::Ready(detail) => match tab {
                DetailTab::Overview => overview_tab(
                    &theme,
                    detail,
                    state,
                    merge_control,
                    selection.clone(),
                    self.on_open_session.clone(),
                ),
                DetailTab::Files => self.code_tab(&theme, state, cx),
                DetailTab::Commits => commits_tab(&theme, detail),
            },
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .relative()
            .tab_index(0)
            .on_key_down({
                let selection = selection.clone();
                move |event: &KeyDownEvent, _, cx| {
                    if (event.keystroke.modifiers.platform || event.keystroke.modifiers.control)
                        && event.keystroke.key == "c"
                        && let Some(text) = selection.selection.borrow().selected_text()
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                }
            })
            .child(markdown_render::frame_reset(selection.clone()))
            .child(
                div()
                    .flex_none()
                    .px(px(20.0))
                    .pt(px(14.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div().flex().items_center().gap(px(12.0)).child(back).child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(theme.text_tertiary)
                                        .child(format!(
                                            "{}/{} #{}",
                                            key.owner, key.repo, key.number
                                        )),
                                ),
                            )
                            .children(external),
                    )
                    .children(heading)
                    .child(div().pt(px(6.0)).child(tabs)),
            )
            .child(div().h(px(1.0)).w_full().bg(theme.border))
            .children(state.merge_error.as_ref().map(|e| {
                div()
                    .px(px(20.0))
                    .py(px(8.0))
                    .text_size(px(12.5))
                    .text_color(theme.danger)
                    .child(e.clone())
            }))
            .child(body)
            .child(selection_input(selection))
            .into_any_element()
    }

    fn merge_control(
        &self,
        theme: &Theme,
        detail: &PullRequestDetail,
        merging: bool,
        marking_ready: bool,
        entity: gpui::WeakEntity<PullRequestsView>,
    ) -> AnyElement {
        let theme = *theme;
        if detail.merge_state == "draft" {
            return div()
                .id("pull-request-ready")
                .w_full()
                .h(px(40.0))
                .rounded(px(9.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .text_size(px(13.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .when(!marking_ready, |el| {
                    el.bg(theme.text)
                        .text_color(theme.chat_canvas)
                        .cursor_pointer()
                        .on_click(move |_, _w, cx| {
                            if let Some(view) = entity.upgrade() {
                                view.update(cx, |this, cx| this.mark_ready(cx));
                            }
                        })
                })
                .when(marking_ready, |el| {
                    el.bg(theme.surface).text_color(theme.text_ghost)
                })
                .child(if marking_ready {
                    crate::primitives::motion::spin(IconName::LoaderCircle, 13.0, theme.text_ghost)
                } else {
                    app_icon(IconName::Check, 13.0, theme.chat_canvas).into_any_element()
                })
                .child(if marking_ready {
                    "Marking ready…"
                } else {
                    "Ready for review"
                })
                .into_any_element();
        }
        let ready = detail.merge_state == "ready" && !detail.allowed_merge_methods.is_empty();
        let enabled = ready && !merging;
        let methods = detail.allowed_merge_methods.clone();
        let trigger = div()
            .id("pull-request-merge")
            .w_full()
            .h(px(40.0))
            .rounded(px(9.0))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.0))
            .text_size(px(13.0))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .when(enabled, |el| {
                el.bg(theme.text)
                    .text_color(theme.chat_canvas)
                    .cursor_pointer()
            })
            .when(!enabled, |el| {
                el.bg(theme.surface).text_color(theme.text_ghost)
            })
            .when(merging, |el| {
                el.child(crate::primitives::motion::spin(
                    IconName::LoaderCircle,
                    13.0,
                    theme.text_ghost,
                ))
            })
            .child(if merging {
                "Merging…"
            } else {
                "Merge pull request"
            });
        if !enabled {
            return trigger.into_any_element();
        }
        dropdown_menu(
            trigger,
            "pull-request-merge-menu",
            &self.menus.merge,
            MenuAlign::BelowRight,
            move |_| {
                methods
                    .iter()
                    .map(|method| {
                        let (entity, method) = (entity.clone(), method.clone());
                        let (label, hint) = match method.as_str() {
                            "squash" => ("Squash and merge", "Combine all commits into one"),
                            "rebase" => ("Rebase and merge", "Replay commits onto the base branch"),
                            _ => (
                                "Create a merge commit",
                                "Keep every commit with a merge commit",
                            ),
                        };
                        MenuItem::custom(move |_w, cx| {
                            let theme = Theme::current(cx);
                            div()
                                .w(px(270.0))
                                .py(px(4.0))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(theme.text)
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(theme.text_tertiary)
                                        .child(hint),
                                )
                                .into_any_element()
                        })
                        .on_click(move |_w, cx| {
                            if let Some(view) = entity.upgrade() {
                                let method = method.clone();
                                view.update(cx, |this, cx| this.merge(method, cx));
                            }
                        })
                    })
                    .collect()
            },
        )
        .into_any_element()
    }

    fn code_tab(&self, theme: &Theme, state: &DetailState, cx: &mut Context<Self>) -> AnyElement {
        let theme = *theme;
        let files = &state.files;
        if files.files.is_empty() {
            return match &files.error {
                Some(message) => centered(theme, message, true),
                None if files.requested && !files.loading => {
                    centered(theme, "No changed files", false)
                }
                None => skeleton_files(theme),
            };
        }
        // The Changes review's own rows, fed from the pull request: the same
        // header, status badge, counts and editor diff, expanded in place and
        // scrolled through the one virtualised list.
        let rows: Rc<Vec<ChangesRow>> = state
            .rows_cache
            .borrow_mut()
            .get_or_insert_with(|| {
                Rc::new(
                    files
                        .files
                        .iter()
                        .map(|file| changes_row(file, state.diffs.get(&file.filename)))
                        .collect(),
                )
            })
            .clone();
        let open = Rc::new(state.open_files.clone());
        let entity = cx.entity().downgrade();
        let more = files.cursor.is_some();
        let loading_more = files.loading;
        let error = files.error.clone();
        let on_toggle: Rc<dyn Fn(String, &mut gpui::Window, &mut gpui::App)> = {
            let entity = entity.clone();
            Rc::new(move |path, _window, cx| {
                if let Some(view) = entity.upgrade() {
                    view.update(cx, |this, cx| this.toggle_file(path, cx));
                }
            })
        };
        // Ask for the next page while the reader is still a screen away from
        // the end, so it arrives before they stall at the bottom.
        let paging = entity;
        state
            .files_list
            .set_scroll_handler(move |event, _window, cx| {
                if event.count > 0
                    && event.visible_range.end + FILES_PREFETCH_ROWS >= event.count
                    && let Some(view) = paging.upgrade()
                {
                    cx.defer(move |cx| view.update(cx, |this, cx| this.load_files(cx)));
                }
            });
        let list_state = state.files_list.clone();
        let total = rows.len();
        gpui::list(state.files_list.clone(), move |index, window, cx| {
            let Some(entry) = rows.get(index) else {
                return div().into_any_element();
            };
            let row = render_review_entry(
                index,
                entry,
                !open.contains(&entry.path),
                Some(&list_state),
                &on_toggle,
                None,
                None,
                window,
                cx,
            );
            div()
                .w_full()
                .flex()
                .flex_col()
                .when(index > 0, |el| {
                    el.border_t_1().border_color(Theme::current(cx).border)
                })
                .child(row)
                .when(index + 1 == total && (more || loading_more), |el| {
                    el.child(
                        div()
                            .px(px(14.0))
                            .py(px(8.0))
                            .child(skeleton_file_row(theme)),
                    )
                })
                .when(index + 1 == total && error.is_some(), |el| {
                    el.child(note(&theme, error.as_deref().unwrap_or_default(), true))
                })
                .into_any_element()
        })
        .flex_1()
        .min_h_0()
        .into_any_element()
    }
}

/// A pull request file as a review row. Its patch, once fetched, is what the
/// shared row builds the editor diff from; a patch too large to send, or one
/// that failed, is carried as the reason to show instead.
fn changes_row(file: &PullRequestFile, diff: Option<&FileDiff>) -> ChangesRow {
    let rel = file.filename.clone();
    let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
    let status = match file.status.as_str() {
        "added" => "A",
        "removed" => "D",
        "renamed" | "copied" => "R",
        _ => "M",
    };
    ChangesRow {
        path: rel.clone(),
        rel,
        name,
        status,
        additions: file.additions.unwrap_or(0),
        deletions: file.deletions.unwrap_or(0),
        parsed_diff: match diff {
            Some(FileDiff::Ready(parsed)) => parsed.clone(),
            _ => None,
        },
        icon_key: file.icon_key.clone(),
        diff_failed: matches!(diff, Some(FileDiff::Failed)),
        diff_note: matches!(diff, Some(FileDiff::TooLarge))
            .then(|| "This diff is too large to show here. Open it on GitHub.".to_string()),
    }
}

/// `None` for an empty body.
fn parse_off_thread(text: &str) -> Option<ParsedMarkdown> {
    (!text.trim().is_empty()).then(|| ParsedMarkdown::new(text))
}

fn render_parsed(
    view: &MarkdownView,
    id: &str,
    theme: &Theme,
    selection: TranscriptSelection,
) -> AnyElement {
    let palette = Palette::from_theme(theme);
    let ctx = Ctx::new(id, &palette, Metrics::BODY, selection);
    markdown(view, &ctx).unwrap_or_else(|| div().into_any_element())
}

fn selection_input(selection: TranscriptSelection) -> impl gpui::IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, _| markdown_render::install_selection_input(window, &selection, None),
    )
    .absolute()
    .w(px(0.0))
    .h(px(0.0))
}

type TimelinePart = (String, String, String, Option<ParsedMarkdown>);

fn timeline_parts(detail: &PullRequestDetail) -> Vec<TimelinePart> {
    let mut entries: Vec<TimelinePart> = detail
        .reviews
        .iter()
        .filter(|r| !r.body.is_empty() || r.state != "COMMENTED")
        .map(|r| {
            (
                r.author.clone(),
                review_label(&r.state).to_string(),
                r.submitted_at.clone(),
                parse_off_thread(&r.body),
            )
        })
        .chain(detail.comments.iter().map(|c| {
            (
                c.author.clone(),
                "commented".to_string(),
                c.created_at.clone(),
                parse_off_thread(&c.body),
            )
        }))
        .collect();
    entries.sort_by(|a, b| a.2.cmp(&b.2));
    entries
}

const PULSE_PERIOD: std::time::Duration = std::time::Duration::from_millis(1400);

/// A pulsing placeholder: `body` gets the bar colour for this instant of the
/// shared clock, so every bar on the page breathes together.
fn pulsing(
    theme: Theme,
    body: impl Fn(&dyn Fn(f32, f32, f32) -> gpui::Div) -> AnyElement + 'static,
) -> AnyElement {
    crate::primitives::motion::pulse(PULSE_PERIOD, move |phase| {
        let wave = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
        let color = theme.raised.opacity(0.45 + 0.35 * wave);
        let bar = move |w: f32, h: f32, r: f32| div().w(px(w)).h(px(h)).rounded(px(r)).bg(color);
        body(&bar)
    })
    .into_any_element()
}

fn skeleton_file_row(theme: Theme) -> AnyElement {
    pulsing(theme, move |bar| {
        div()
            .rounded(px(8.0))
            .bg(theme.surface)
            .px(px(12.0))
            .py(px(12.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(bar(13.0, 13.0, 4.0))
            .child(bar(13.0, 13.0, 4.0))
            .child(div().flex_1().child(bar(280.0, 12.0, 4.0)))
            .child(bar(34.0, 12.0, 4.0))
            .child(bar(26.0, 12.0, 4.0))
            .into_any_element()
    })
}

fn skeleton_files(theme: Theme) -> AnyElement {
    div()
        .flex_1()
        .overflow_hidden()
        .px(px(20.0))
        .py(px(14.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .children((0..9).map(|_| skeleton_file_row(theme)))
        .into_any_element()
}

/// Placeholder shaped like the Summary tab while the pull request loads.
fn skeleton_detail(theme: Theme) -> AnyElement {
    pulsing(theme, move |bar| {
        let card = |rows: usize| {
            div()
                .p(px(16.0))
                .rounded(px(10.0))
                .bg(theme.surface)
                .flex()
                .flex_col()
                .gap(px(14.0))
                .children((0..rows).map(|i| {
                    div()
                        .flex()
                        .gap(px(12.0))
                        .child(bar(80.0, 12.0, 4.0))
                        .child(bar(240.0 - (i as f32) * 30.0, 12.0, 4.0))
                }))
        };
        div()
            .flex_1()
            .overflow_hidden()
            .px(px(20.0))
            .py(px(18.0))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(bar(560.0, 22.0, 6.0))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(bar(58.0, 20.0, 10.0))
                    .child(bar(84.0, 20.0, 10.0))
                    .child(bar(150.0, 14.0, 4.0)),
            )
            .child(card(4))
            .child(card(3))
            .child(bar(110.0, 13.0, 4.0))
            .child(bar(640.0, 14.0, 4.0))
            .child(bar(600.0, 14.0, 4.0))
            .child(bar(420.0, 14.0, 4.0))
            .into_any_element()
    })
}

fn note(theme: &Theme, text: &str, error: bool) -> AnyElement {
    div()
        .px(px(14.0))
        .pb(px(12.0))
        .text_size(px(12.5))
        .text_color(if error {
            theme.danger
        } else {
            theme.text_tertiary
        })
        .child(text.to_string())
        .into_any_element()
}

fn centered(theme: Theme, text: &str, error: bool) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.0))
        .text_color(if error {
            theme.danger
        } else {
            theme.text_tertiary
        })
        .child(text.to_string())
        .into_any_element()
}

fn title_block(theme: &Theme, summary: &PullRequestSummary, merged: bool) -> AnyElement {
    let merged = merged || summary.state == "merged";
    let state_label = if merged {
        "Merged".to_string()
    } else {
        let mut s = summary.state.clone();
        if let Some(first) = s.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        s
    };
    let state_tint = if merged {
        gpui::rgb(0xB583E8).into()
    } else {
        state_color(summary, theme)
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(22.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(summary.title.clone()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(pill(state_label, state_tint))
                .when(!summary.status_label.is_empty(), |el| {
                    el.child(pill(summary.status_label.clone(), theme.text_secondary))
                })
                .child(
                    div()
                        .font_family(MONO_FAMILY)
                        .text_size(px(12.0))
                        .text_color(theme.text)
                        .child(format!(
                            "{} → {}",
                            summary.head_ref_name, summary.base_ref_name
                        )),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_tertiary)
                        .child(format!(
                            "{} · {}",
                            summary.author,
                            format_commit_time_ago(&summary.updated_at)
                        )),
                ),
        )
        .into_any_element()
}

fn avatar(theme: &Theme, name: &str) -> AnyElement {
    let initials = name.chars().take(2).collect::<String>().to_uppercase();
    div()
        .flex_none()
        .size(px(26.0))
        .rounded_full()
        .bg(theme.raised)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(10.5))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(theme.text)
        .child(initials)
        .into_any_element()
}

fn byline(theme: &Theme, name: &str, note: String, color: gpui::Hsla) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(avatar(theme, name))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(name.to_string()),
        )
        .child(div().text_size(px(12.0)).text_color(color).child(note))
}

fn card(theme: &Theme) -> gpui::Div {
    div()
        .flex_none()
        .rounded(px(12.0))
        .bg(theme.surface)
        .flex()
        .flex_col()
}

fn card_title(theme: &Theme, title: &'static str) -> gpui::Div {
    div()
        .px(px(16.0))
        .py(px(11.0))
        .text_size(px(13.0))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(theme.text)
        .child(title)
}

fn overview_tab(
    theme: &Theme,
    detail: &PullRequestDetail,
    state: &DetailState,
    merge_control: Option<AnyElement>,
    selection: TranscriptSelection,
    on_open_session: Option<std::rc::Rc<dyn Fn(String, &mut Window, &mut gpui::App) + 'static>>,
) -> AnyElement {
    let theme = *theme;
    if detail.summary.is_none() {
        return centered(theme, "No summary", true);
    }

    let body_md = state.body_md.clone();
    let timeline = state.timeline.clone();
    let overview_selection = selection.clone();
    let column = gpui::list(state.overview_list.clone(), move |index, _window, _cx| {
        let selection = overview_selection.clone();
        let row = if index == 0 {
            card(&theme)
                .px(px(18.0))
                .py(px(16.0))
                .gap(px(10.0))
                .child(match &body_md {
                    Some(view) => render_parsed(view, "pr-body", &theme, selection),
                    None => div()
                        .text_size(px(13.0))
                        .text_color(theme.text_tertiary)
                        .child("No description provided.")
                        .into_any_element(),
                })
                .into_any_element()
        } else {
            let Some(entry) = timeline.get(index - 1) else {
                return div().into_any_element();
            };
            let color = match entry.verb.as_str() {
                "Approved" => theme.success,
                "Changes requested" => theme.danger,
                _ => theme.text_tertiary,
            };
            let note = format!("{} · {}", entry.verb, format_commit_time_ago(&entry.at));
            let header = byline(&theme, &entry.author, note, color);
            match &entry.body {
                Some(view) => card(&theme)
                    .px(px(18.0))
                    .py(px(14.0))
                    .gap(px(8.0))
                    .child(header)
                    .child(render_parsed(
                        view,
                        &format!("pr-timeline-{}", index - 1),
                        &theme,
                        selection,
                    ))
                    .into_any_element(),
                None => div().px(px(6.0)).child(header).into_any_element(),
            }
        };
        div()
            .w_full()
            .pt(px(if index == 0 { 18.0 } else { 14.0 }))
            .child(row)
            .into_any_element()
    })
    .size_full();

    let checks = (!detail.checks.is_empty()).then(|| {
        card(&theme)
            .child(card_title(&theme, "Checks"))
            .children(detail.checks.iter().map(|c| check_row(&theme, c)))
    });

    let sessions = (!detail.linked_sessions.is_empty()).then(|| {
        card(&theme)
            .pb(px(6.0))
            .child(card_title(&theme, "Sessions"))
            .children(detail.linked_sessions.iter().map(|session| {
                let id = session.id.clone();
                let handler = on_open_session.clone();
                div()
                    .id(format!("linked-session-{}", session.id))
                    .mx(px(6.0))
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(handler.is_some(), |el| {
                        el.cursor_pointer().hover(|s| s.bg(theme.overlay))
                    })
                    .on_click(move |_, window, cx| {
                        if let Some(handler) = &handler {
                            handler(id.clone(), window, cx);
                        }
                    })
                    .child(app_icon(
                        IconName::ChatRoundLine,
                        13.0,
                        theme.text_secondary,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.0))
                            .text_color(theme.text)
                            .child(session.title.clone()),
                    )
                    .when(session.settled_at.is_some(), |el| {
                        el.child(pill("Settled", theme.text_tertiary))
                    })
                    .child(app_icon(IconName::AltArrowRight, 13.0, theme.text_tertiary))
            }))
    });

    // The side column stays put beside the virtualised one, scrolling on its
    // own; a list needs a definite height, so the two no longer wrap.
    div()
        .id("pull-request-overview")
        .flex_1()
        .min_h_0()
        .px(px(20.0))
        .flex()
        .items_start()
        .gap(px(20.0))
        .child(div().flex_1().min_w_0().h_full().pb(px(18.0)).child(column))
        .child(
            div()
                .id("pull-request-overview-side")
                .flex_none()
                .w(px(300.0))
                .h_full()
                .overflow_y_scroll()
                .py(px(18.0))
                .flex()
                .flex_col()
                .gap(px(14.0))
                .children(merge_control)
                .children(checks)
                .children(sessions),
        )
        .into_any_element()
}

fn day_label(iso: &str) -> String {
    let Ok(at) = chrono::DateTime::parse_from_rfc3339(iso) else {
        return String::new();
    };
    let day = at.with_timezone(&chrono::Local).date_naive();
    let today = chrono::Local::now().date_naive();
    if day == today {
        "Today".to_string()
    } else if Some(day) == today.pred_opt() {
        "Yesterday".to_string()
    } else {
        day.format("%b %-d, %Y").to_string()
    }
}

fn commits_tab(theme: &Theme, detail: &PullRequestDetail) -> AnyElement {
    let theme = *theme;
    if detail.commits.is_empty() {
        return centered(theme, "No commits", false);
    }
    // Newest first; the server sends them oldest first.
    let mut days: Vec<(String, Vec<&PullRequestCommit>)> = Vec::new();
    for commit in detail.commits.iter().rev() {
        let label = day_label(&commit.committed_at);
        match days.last_mut() {
            Some((day, commits)) if *day == label => commits.push(commit),
            _ => days.push((label, vec![commit])),
        }
    }
    div()
        .id("pull-request-commits")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(20.0))
        .py(px(18.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .children(days.into_iter().flat_map(|(day, commits)| {
            let heading = div()
                .flex_none()
                .text_size(px(12.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text_tertiary)
                .child(day)
                .into_any_element();
            let rows = card(&theme)
                .children(
                    commits
                        .into_iter()
                        .enumerate()
                        .map(|(index, commit)| commit_row(&theme, index, commit)),
                )
                .into_any_element();
            [heading, rows]
        }))
        .into_any_element()
}

fn commit_row(theme: &Theme, index: usize, commit: &PullRequestCommit) -> AnyElement {
    let checks = match commit.checks_state.as_str() {
        "passing" => Some((IconName::Check, theme.success)),
        "failing" => Some((IconName::Close, theme.danger)),
        "pending" => Some((IconName::LoaderCircle, theme.warning)),
        _ => None,
    };
    div()
        .px(px(16.0))
        .py(px(12.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .when(index > 0, |el| el.border_t_1().border_color(theme.border))
        .child(avatar(theme, &commit.author))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_size(px(13.5))
                        .text_color(theme.text)
                        .child(commit.message.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_tertiary)
                        .child(format!(
                            "{} committed {}",
                            commit.author,
                            format_commit_time_ago(&commit.committed_at)
                        )),
                ),
        )
        .children(checks.map(|(icon, color)| app_icon(icon, 14.0, color)))
        .child(
            div()
                .flex_none()
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(6.0))
                .bg(theme.raised)
                .font_family(MONO_FAMILY)
                .text_size(px(12.0))
                .text_color(theme.text_secondary)
                .child(commit.sha.chars().take(7).collect::<String>()),
        )
        .into_any_element()
}

fn check_row(theme: &Theme, check: &PullRequestCheck) -> AnyElement {
    let outcome = if check.conclusion.is_empty() {
        &check.status
    } else {
        &check.conclusion
    };
    let color = match outcome.as_str() {
        "success" => theme.success,
        "failure" | "timed_out" | "cancelled" => theme.danger,
        "completed" | "skipped" | "neutral" => theme.text_tertiary,
        _ => theme.warning,
    };
    div()
        .px(px(16.0))
        .py(px(11.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .border_t_1()
        .border_color(theme.border)
        .child(div().size(px(9.0)).rounded_full().bg(color))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .text_color(theme.text)
                .child(check.name.clone()),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text_tertiary)
                .child(outcome.replace('_', " ")),
        )
        .into_any_element()
}

fn review_label(state: &str) -> &'static str {
    match state {
        "APPROVED" => "Approved",
        "CHANGES_REQUESTED" => "Changes requested",
        "COMMENTED" => "Commented",
        "DISMISSED" => "Dismissed",
        _ => "Pending",
    }
}
