use super::*;

/// Fixed row height so the results list stays cheap without per-row
/// measuring. File-heading rows and match rows share this height.
const SEARCH_ROW_HEIGHT: f32 = 26.;

/// One file's matches, grouped for rendering.
#[derive(Clone)]
struct FileGroup {
    rel_path: String,
    file_name: String,
    matches: Vec<console_core::GrepMatch>,
}

fn group_matches(matches: Vec<console_core::GrepMatch>) -> Vec<FileGroup> {
    let mut groups: Vec<FileGroup> = Vec::new();
    for m in matches {
        if let Some(last) = groups.last_mut()
            && last.rel_path == m.rel_path
        {
            last.matches.push(m);
            continue;
        }
        groups.push(FileGroup {
            file_name: m
                .rel_path
                .rsplit('/')
                .next()
                .unwrap_or(&m.rel_path)
                .to_string(),
            rel_path: m.rel_path.clone(),
            matches: vec![m],
        });
    }
    groups
}

/// One flattened row: a file heading or a match line, so keyboard selection
/// moves through them uniformly.
#[derive(Clone, Copy)]
enum SearchRow {
    Heading { group_ix: usize },
    Match { group_ix: usize, match_ix: usize },
}

/// ⌘⇧F global content search panel.
///
/// A hand-rolled modal: results grouped under their file name with the match
/// substring highlighted from the server's byte-offset `matchRanges`. The
/// GPUI version owned a `ConsoleClient` and debounced via the async runtime;
/// zgx here keeps the same state machine but the search is a callback seam —
/// the caller registers [`GlobalSearchPanel::set_search`] and pushes a
/// [`GrepResult`] back with [`GlobalSearchPanel::set_results`]. The GPUI
/// `uniform_list` virtualization has no zgx counterpart, so all rows build
/// (the server caps result pages, so the count stays bounded).
#[derive(Clone)]
pub struct GlobalSearchPanel {
    open: Signal<bool>,
    query: Signal<String>,
    groups: Signal<Vec<FileGroup>>,
    rows: Signal<Vec<SearchRow>>,
    selected_row: Signal<Option<usize>>,
    total_matched: Signal<usize>,
    matched_files: Signal<usize>,
    has_searched: Signal<bool>,
    loading: Signal<bool>,
    case_sensitive: Signal<bool>,
    whole_word: Signal<bool>,
    regex: Signal<bool>,
    on_open_match: Signal<Option<Rc<dyn Fn(String, u32)>>>,
    search_handler: Signal<Option<Rc<dyn Fn(String, bool, bool, bool)>>>,
}

impl GlobalSearchPanel {
    pub fn new(cx: &mut Context) -> Self {
        Self {
            open: cx.state(false),
            query: cx.state(String::new()),
            groups: cx.state(Vec::new()),
            rows: cx.state(Vec::new()),
            selected_row: cx.state(None),
            total_matched: cx.state(0),
            matched_files: cx.state(0),
            has_searched: cx.state(false),
            loading: cx.state(false),
            case_sensitive: cx.state(false),
            whole_word: cx.state(false),
            regex: cx.state(false),
            on_open_match: cx.state(None),
            search_handler: cx.state(None),
        }
    }

    /// Callback invoked when a match row is confirmed: path and 1-based line
    /// number.
    pub fn set_on_open_match(&self, callback: impl Fn(String, u32) + 'static) {
        self.on_open_match.mutate(|slot| {
            *slot = Some(Rc::new(callback));
            true
        });
    }

    /// Register the search seam: (query, case_sensitive, whole_word, regex).
    pub fn set_search(&self, search: impl Fn(String, bool, bool, bool) + 'static) {
        self.search_handler.mutate(|slot| {
            *slot = Some(Rc::new(search));
            true
        });
    }

    pub fn open(&self, root: Option<String>) {
        let _ = root;
        self.open.set(true);
        self.groups.mutate(|slot| {
            *slot = Vec::new();
            true
        });
        self.rows.mutate(|slot| {
            *slot = Vec::new();
            true
        });
        self.selected_row.set(None);
        self.total_matched.set(0);
        self.matched_files.set(0);
        self.has_searched.set(false);
        self.loading.set(false);
        self.query.set(String::new());
    }

    pub fn hide(&self) {
        self.open.set(false);
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Push a finished search. Called by the caller's async task.
    pub fn set_results(&self, result: Option<console_core::GrepResult>) {
        self.loading.set(false);
        self.has_searched.set(true);
        match result {
            Some(result) => {
                self.total_matched.set(result.total_matched as usize);
                let groups = group_matches(result.matches);
                self.matched_files.set(if result.filtered_files > 0 {
                    result.filtered_files as usize
                } else {
                    groups.len()
                });
                let mut rows = Vec::new();
                for (group_ix, group) in groups.iter().enumerate() {
                    rows.push(SearchRow::Heading { group_ix });
                    for match_ix in 0..group.matches.len() {
                        rows.push(SearchRow::Match { group_ix, match_ix });
                    }
                }
                self.selected_row.set(
                    rows.iter()
                        .position(|row| matches!(row, SearchRow::Match { .. })),
                );
                self.groups.mutate(|slot| {
                    *slot = groups;
                    true
                });
                self.rows.mutate(|slot| {
                    *slot = rows;
                    true
                });
            }
            None => {
                self.total_matched.set(0);
                self.matched_files.set(0);
                self.groups.mutate(|slot| {
                    *slot = Vec::new();
                    true
                });
                self.rows.mutate(|slot| {
                    *slot = Vec::new();
                    true
                });
                self.selected_row.set(None);
            }
        }
    }

    fn dispatch_search(&self, query: String) {
        self.query.set(query.clone());
        if query.trim().is_empty() {
            self.groups.mutate(|slot| {
                *slot = Vec::new();
                true
            });
            self.rows.mutate(|slot| {
                *slot = Vec::new();
                true
            });
            self.selected_row.set(None);
            self.total_matched.set(0);
            self.matched_files.set(0);
            self.has_searched.set(false);
            self.loading.set(false);
            return;
        }
        self.loading.set(true);
        if let Some(search) = self.search_handler.get() {
            search(
                query,
                self.case_sensitive.get(),
                self.whole_word.get(),
                self.regex.get(),
            );
        }
    }

    fn toggle_option(&self, option: usize) {
        match option {
            0 => {
                self.case_sensitive.set(!self.case_sensitive.get());
            }
            1 => {
                self.whole_word.set(!self.whole_word.get());
            }
            _ => {
                self.regex.set(!self.regex.get());
            }
        }
        self.dispatch_search(self.query.get());
    }

    /// Move the selection across match rows only, wrapping at both ends.
    pub fn move_selection(&self, delta: isize) {
        let rows = self.rows.get();
        let match_row_ixs: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| matches!(row, SearchRow::Match { .. }))
            .map(|(ix, _)| ix)
            .collect();
        if match_row_ixs.is_empty() {
            return;
        }
        let current_pos = self
            .selected_row
            .get()
            .and_then(|sel| match_row_ixs.iter().position(|&ix| ix == sel))
            .unwrap_or(0);
        let len = match_row_ixs.len() as isize;
        let next_pos = (current_pos as isize + delta).rem_euclid(len) as usize;
        self.selected_row.set(Some(match_row_ixs[next_pos]));
    }

    pub fn confirm_row(&self) {
        let selected = self.selected_row.get();
        let Some(row_ix) = selected else { return };
        self.confirm_row_ix(row_ix);
    }

    fn confirm_row_ix(&self, row_ix: usize) {
        let rows = self.rows.get();
        let groups = self.groups.get();
        let Some(SearchRow::Match { group_ix, match_ix }) = rows.get(row_ix) else {
            return;
        };
        let Some(m) = groups
            .get(*group_ix)
            .and_then(|group| group.matches.get(*match_ix))
        else {
            return;
        };
        let rel_path = m.rel_path.clone();
        let line_number = m.line_number;
        self.hide();
        if let Some(callback) = self.on_open_match.get() {
            callback(rel_path, line_number);
        }
    }

    /// The panel: a dimmed overlay, one card with a search field, optional
    /// toggle row, the grouped results, and a footer key hint.
    pub fn view(&self) -> View {
        if !self.open.get() {
            return div();
        }
        let rows = self.rows.get();
        let groups = self.groups.get();
        let selected_row = self.selected_row.get();
        let has_searched = self.has_searched.get();
        let loading = self.loading.get();
        let total_matched = self.total_matched.get();
        let matched_files = self.matched_files.get();
        let query = self.query.clone();
        let panel_open = self.open.clone();

        let mut card = column()
            .id("global-search-card")
            .w(640.)
            .h(520.)
            .rounded(10.)
            .bg(token("console.raised"))
            .border_1()
            .border_color(token("console.border"))
            .overflow_hidden()
            .on_click(move || {
                panel_open.set(false);
            });

        let mut header = row()
            .shrink_0()
            .px(12.)
            .py(8.)
            .gap(8.)
            .items_center()
            .text_size(14.)
            .child(app_icon(IconName::Search, 14.))
            .child(
                text_input("global-search-query", query.clone())
                    .grow()
                    .min_w(0.)
                    .text_size(13.)
                    .text_color(token("console.text")),
            );
        if has_searched && !rows.is_empty() {
            header = header.child(
                text(format!(
                    "{} match{} · {} file{}",
                    total_matched,
                    if total_matched == 1 { "" } else { "es" },
                    matched_files,
                    if matched_files == 1 { "" } else { "s" }
                ))
                .shrink_0()
                .text_size(11.)
                .text_color(token("console.text_tertiary")),
            );
        }
        for (ix, (label, tooltip, active)) in [
            ("Aa", "Match case", self.case_sensitive.get()),
            ("ab", "Match whole word", self.whole_word.get()),
            (".*", "Use regular expression", self.regex.get()),
        ]
        .into_iter()
        .enumerate()
        {
            let toggle = self.clone();
            header = header.child(
                row()
                    .id(format!("gsp-toggle-{ix}"))
                    .px(5.)
                    .h(20.)
                    .rounded(4.)
                    .items_center()
                    .justify_center()
                    .text_size(11.)
                    .tooltip(tooltip)
                    .when(active, |v| v.bg(token("console.overlay_strong")))
                    .hover(|v| v.bg(token("console.overlay")))
                    .on_click(move || {
                        toggle.toggle_option(ix);
                    })
                    .text_color(if active {
                        token("console.text")
                    } else {
                        token("console.text_tertiary")
                    })
                    .child(text(label)),
            );
        }
        card = card.child(header);

        if !has_searched && !loading {
            card = card.child(
                column()
                    .grow()
                    .items_center()
                    .justify_center()
                    .gap(8.)
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(app_icon(IconName::Search, 22.))
                    .child(text("Type to search in files")),
            );
        } else if loading && rows.is_empty() {
            card = card.child(
                row()
                    .grow()
                    .items_center()
                    .justify_center()
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(text("Searching…")),
            );
        } else if has_searched && rows.is_empty() {
            card = card.child(
                row()
                    .grow()
                    .items_center()
                    .justify_center()
                    .text_size(12.)
                    .text_color(token("console.text_tertiary"))
                    .child(text("No matches")),
            );
        } else if !rows.is_empty() {
            let mut list = column().grow().min_w(0.).py(4.);
            for (row_ix, entry) in rows.iter().enumerate() {
                match entry {
                    SearchRow::Heading { group_ix } => {
                        let Some(group) = groups.get(*group_ix) else {
                            continue;
                        };
                        let dir = group
                            .rel_path
                            .strip_suffix(group.file_name.as_str())
                            .unwrap_or("")
                            .trim_end_matches('/')
                            .to_string();
                        list = list.child(
                            row()
                                .id(format!("gsp-heading-{row_ix}"))
                                .w_full()
                                .shrink_0()
                                .h(SEARCH_ROW_HEIGHT)
                                .items_center()
                                .gap(6.)
                                .px(10.)
                                .bg(tinted(rgb(0x808080), 0.5))
                                .child(app_icon(file_icon_for(&group.rel_path), 13.))
                                .child(
                                    text(group.file_name.clone())
                                        .shrink_0()
                                        .text_size(12.)
                                        .font_weight(600)
                                        .text_color(token("console.text")),
                                )
                                .child(
                                    text(dir)
                                        .grow()
                                        .min_w(0.)
                                        .text_size(11.)
                                        .text_color(token("console.text_tertiary"))
                                        .truncate(),
                                )
                                .child(
                                    text(group.matches.len().to_string())
                                        .shrink_0()
                                        .px(6.)
                                        .rounded(8.)
                                        .bg(token("console.border"))
                                        .text_size(10.)
                                        .text_color(token("console.text_secondary")),
                                ),
                        );
                    }
                    SearchRow::Match { group_ix, match_ix } => {
                        let Some(m) = groups
                            .get(*group_ix)
                            .and_then(|group| group.matches.get(*match_ix))
                        else {
                            continue;
                        };
                        let selected = selected_row == Some(row_ix);
                        let this = self.clone_for_row();
                        list = list.child(
                            row()
                                .id(format!("gsp-match-{row_ix}"))
                                .w_full()
                                .shrink_0()
                                .h(SEARCH_ROW_HEIGHT)
                                .items_center()
                                .gap(8.)
                                .pl(11.)
                                .pr(14.)
                                .when(selected, |v| v.bg(tinted(accent_rgb(), 0.08)))
                                .hover(|v| v.bg(token("console.raised")))
                                .on_click(move || this.confirm_row_ix(row_ix))
                                .child(
                                    text(m.line_number.to_string())
                                        .shrink_0()
                                        .w(32.)
                                        .text_size(11.)
                                        .text_color(token("console.text_tertiary")),
                                )
                                .child(
                                    row()
                                        .grow()
                                        .min_w(0.)
                                        .overflow_hidden()
                                        .text_size(12.)
                                        .child(render_highlighted_line(m)),
                                ),
                        );
                    }
                }
            }
            card = card.child(list);
        }

        card = card.child(
            row()
                .shrink_0()
                .px(12.)
                .py(6.)
                .gap(14.)
                .items_center()
                .text_size(11.)
                .text_color(token("console.text_tertiary"))
                .child(text("↑↓ navigate"))
                .child(text("↵ open"))
                .child(text("esc close")),
        );

        div()
            .id("global-search-panel")
            .absolute()
            .left(0.)
            .top(0.)
            .w_full()
            .h_full()
            .bg(tinted(rgb(0x000000), 0.5))
            .pt(96.)
            .items_start()
            .justify_center()
            .child(card)
    }

    fn clone_for_row(&self) -> Self {
        Self {
            open: self.open.clone(),
            query: self.query.clone(),
            groups: self.groups.clone(),
            rows: self.rows.clone(),
            selected_row: self.selected_row.clone(),
            total_matched: self.total_matched.clone(),
            matched_files: self.matched_files.clone(),
            has_searched: self.has_searched.clone(),
            loading: self.loading.clone(),
            case_sensitive: self.case_sensitive.clone(),
            whole_word: self.whole_word.clone(),
            regex: self.regex.clone(),
            on_open_match: self.on_open_match.clone(),
            search_handler: self.search_handler.clone(),
        }
    }
}

fn accent_rgb() -> Color {
    rgb(0x5b8def)
}

/// Render one match's line content with the byte-range `matchRanges` bolded.
fn render_highlighted_line(m: &console_core::GrepMatch) -> View {
    let content = &m.line_content;
    if m.match_ranges.is_empty() {
        let clean = content.replace(['\n', '\r'], " ");
        return row()
            .text_size(12.)
            .text_color(token("console.text_secondary"))
            .truncate()
            .child(text(clean));
    }
    // Replace linebreaks with spaces 1:1 so byte offsets in match_ranges
    // remain exact.
    let clean_content = content.replace(['\n', '\r'], " ");
    let mut spans = Vec::new();
    let mut cursor = 0usize;
    for range in &m.match_ranges {
        let start = (range.start as usize).min(clean_content.len());
        let end = (range.end as usize).min(clean_content.len());
        if start < cursor || start > end {
            continue;
        }
        if start > cursor
            && let Some(text) = clean_content.get(cursor..start)
        {
            spans.push(text_span(text.to_string()).text_color(token("console.text_secondary")));
        }
        if let Some(text) = clean_content.get(start..end) {
            spans.push(
                text_span(text.to_string())
                    .text_color(token("console.text"))
                    .font_weight(700),
            );
        }
        cursor = end;
    }
    if cursor < clean_content.len()
        && let Some(text) = clean_content.get(cursor..)
    {
        spans.push(text_span(text.to_string()).text_color(token("console.text_secondary")));
    }
    row()
        .items_center()
        .overflow_hidden()
        .text_size(12.)
        .child(rich_text().children(spans))
}
