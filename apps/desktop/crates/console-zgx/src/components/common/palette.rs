use super::*;

/// An interactive breadcrumb pill displayed above the search input or results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteBreadcrumb {
    pub label: String,
    pub path: Option<String>,
    pub icon: Option<IconName>,
}

impl PaletteBreadcrumb {
    pub fn new(label: impl Into<String>, path: Option<String>) -> Self {
        Self {
            label: label.into(),
            path,
            icon: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// How a palette row draws its leading icon. The GPUI `Image` and provider
/// variants map to the shared icon helpers.
#[derive(Clone)]
pub enum PaletteIcon {
    /// Monochrome app icon (commands, folders, generic actions).
    App(IconName),
    /// File-type icon resolved from a filename or path.
    FileType(String),
    /// Provider brand mark, keyed by provider id.
    Provider(String),
}

/// One palette row: a stable id, display label, and the action to run on Enter.
#[derive(Clone)]
pub struct PaletteEntry {
    pub id: String,
    pub label: String,
    pub icon: Option<PaletteIcon>,
    /// When true the modal stays open after this entry is confirmed.
    pub keep_open: bool,
    /// Optional path shown as a trailing chevron. Clicking the chevron drills
    /// into that path without confirming the row.
    pub drill_path: Option<String>,
    /// Heading the row is listed under.
    pub section: Option<String>,
    /// Muted text on the row's right edge, such as a last-modified time.
    pub detail: Option<String>,
    /// Keyboard shortcut shown on the row's right edge.
    pub shortcut: Option<String>,
    /// Muted text right after the label, such as a file's directory.
    pub subtitle: Option<String>,
    /// Hidden search keywords matched against the query but never painted.
    pub keywords: Vec<String>,
    pub handler: Action,
}

/// Signal state compares old and new on every set; handlers compare by `Rc`
/// pointer, since closures have no value equality.
impl PartialEq for PaletteEntry {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.label == other.label
            && self.keep_open == other.keep_open
            && self.drill_path == other.drill_path
            && self.section == other.section
            && self.detail == other.detail
            && self.shortcut == other.shortcut
            && self.subtitle == other.subtitle
            && self.keywords == other.keywords
            && Rc::ptr_eq(&self.handler, &other.handler)
    }
}

impl PaletteEntry {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        handler: impl Fn() + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            keep_open: false,
            drill_path: None,
            section: None,
            detail: None,
            shortcut: None,
            subtitle: None,
            keywords: Vec::new(),
            handler: Rc::new(handler),
        }
    }

    pub fn keywords<I: IntoIterator<Item = S>, S: Into<String>>(mut self, keywords: I) -> Self {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(PaletteIcon::App(icon));
        self
    }

    pub fn file_icon(mut self, path: impl Into<String>) -> Self {
        self.icon = Some(PaletteIcon::FileType(path.into()));
        self
    }

    pub fn provider_icon(mut self, provider: impl Into<String>) -> Self {
        self.icon = Some(PaletteIcon::Provider(provider.into()));
        self
    }

    pub fn keep_open(mut self, keep_open: bool) -> Self {
        self.keep_open = keep_open;
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }
}

/// In-order-letter or substring match rank. `None` means no match.
fn match_rank(text: &str, query: &str) -> Option<u32> {
    let text = text.to_lowercase();
    if text.starts_with(query) {
        return Some(0);
    }
    if let Some(pos) = text.find(query) {
        return Some(1 + pos as u32);
    }
    let mut letters = text.chars();
    if query.chars().all(|q| letters.any(|c| c == q)) {
        return Some(10_000);
    }
    None
}

enum PaletteRow {
    Heading(String),
    Item { entry: usize, visible: usize },
}

struct PaletteLayout {
    rows: Vec<PaletteRow>,
    visible: Vec<usize>,
    row_of_visible: Vec<usize>,
    sections: Vec<String>,
}

/// Group entries into section headings and compute the filtered, ranked order.
fn compute_palette_layout(
    entries: &[PaletteEntry],
    query: &str,
    filterable: bool,
    tab: Option<&String>,
) -> PaletteLayout {
    let mut sections: Vec<String> = Vec::new();
    for entry in entries {
        if let Some(section) = &entry.section
            && !sections.contains(section)
        {
            sections.push(section.clone());
        }
    }

    let query = query.trim().to_lowercase();
    let filtering = filterable && !query.is_empty();
    let mut candidates: Vec<(usize, u32)> = Vec::new();
    for (ix, entry) in entries.iter().enumerate() {
        if tab.is_some_and(|tab| entry.section.as_ref() != Some(tab)) {
            continue;
        }
        let rank = if filtering {
            match match_rank(&entry.label, &query)
                .or_else(|| {
                    entry
                        .subtitle
                        .as_ref()
                        .and_then(|subtitle| match_rank(subtitle, &query))
                        .map(|rank| rank + 20_000)
                })
                .or_else(|| {
                    entry
                        .keywords
                        .iter()
                        .filter_map(|kw| match_rank(kw, &query))
                        .min()
                        .map(|rank| rank + 40_000)
                }) {
                Some(rank) => rank,
                None => continue,
            }
        } else {
            0
        };
        candidates.push((ix, rank));
    }
    if filtering {
        candidates.sort_by_key(|&(_, rank)| rank);
    }

    let mut layout = PaletteLayout {
        rows: Vec::new(),
        visible: Vec::new(),
        row_of_visible: Vec::new(),
        sections: Vec::new(),
    };
    for &(ix, _) in candidates
        .iter()
        .filter(|&&(ix, _)| entries[ix].section.is_none())
    {
        let visible = layout.visible.len();
        layout.row_of_visible.push(layout.rows.len());
        layout.visible.push(ix);
        layout.rows.push(PaletteRow::Item { entry: ix, visible });
    }
    for section in &sections {
        let mut heading_pending = true;
        for &(ix, _) in candidates
            .iter()
            .filter(|&&(ix, _)| entries[ix].section.as_ref() == Some(section))
        {
            if heading_pending {
                layout.rows.push(PaletteRow::Heading(section.clone()));
                heading_pending = false;
            }
            let visible = layout.visible.len();
            layout.row_of_visible.push(layout.rows.len());
            layout.visible.push(ix);
            layout.rows.push(PaletteRow::Item { entry: ix, visible });
        }
    }
    layout.sections = sections;
    layout
}

fn palette_leading_icon(entry: &PaletteEntry) -> View {
    match &entry.icon {
        Some(PaletteIcon::App(name)) => row()
            .text_color(token("console.text_secondary"))
            .child(app_icon(*name, 16.)),
        Some(PaletteIcon::FileType(path)) => row().child(app_icon(file_icon_for(path), 16.)),
        Some(PaletteIcon::Provider(provider)) => {
            row().child(crate::icons::provider_app_icon(provider, 16.))
        }
        None => div().w(16.).h(16.),
    }
}

/// One entry row: icon, label, optional subtitle, then the trailing detail,
/// shortcut, drill chevron and — on the selected row — the Enter hint.
fn palette_entry_row(
    entry: &PaletteEntry,
    index: usize,
    selected: bool,
    on_drill: Option<StringAction>,
    on_confirm: Action,
) -> View {
    let has_subtitle = entry.subtitle.is_some();
    let mut entry_row = row()
        .id(format!("palette-row-{index}"))
        .w_full()
        .shrink_0()
        .h(32.)
        .px(10.)
        .rounded(7.)
        .items_center()
        .gap(10.)
        .text_color(token("console.text"));
    if selected {
        entry_row = entry_row.bg(token("console.overlay_strong"));
    } else {
        entry_row = entry_row.hover(|style| style.bg(token("console.overlay")));
    }
    entry_row = entry_row
        .on_click(move || on_confirm())
        .child(
            row()
                .shrink_0()
                .w(18.)
                .h(18.)
                .items_center()
                .justify_center()
                .child(palette_leading_icon(entry)),
        )
        .child(
            text(entry.label.clone())
                .min_w(0.)
                .truncate()
                .text_size(13.)
                .text_color(token("console.text"))
                .when(!has_subtitle, |label| label.grow())
                .when(has_subtitle, |label| label.shrink_0().max_w(280.)),
        );
    if let Some(subtitle) = &entry.subtitle {
        entry_row = entry_row.child(
            text(subtitle.clone())
                .grow()
                .min_w(0.)
                .truncate()
                .text_size(12.)
                .text_color(token("console.text_ghost")),
        );
    }
    if let Some(detail) = &entry.detail {
        entry_row = entry_row.child(
            text(detail.clone())
                .shrink_0()
                .text_size(12.)
                .text_color(token("console.text_ghost")),
        );
    }
    if let Some(shortcut) = &entry.shortcut {
        entry_row = entry_row.child(
            text(shortcut.clone())
                .shrink_0()
                .text_size(12.)
                .text_color(token("console.text_ghost")),
        );
    }
    if let Some(drill_path) = entry.drill_path.clone() {
        let on_drill = on_drill.clone();
        entry_row = entry_row.child(
            row()
                .id(format!("palette-drill-{index}"))
                .shrink_0()
                .w(24.)
                .h(24.)
                .items_center()
                .justify_center()
                .rounded(6.)
                .hover(|style| style.bg(token("console.raised")))
                .on_click(move || {
                    if let Some(on_drill) = &on_drill {
                        on_drill(drill_path.clone());
                    }
                })
                .text_color(token("console.text_tertiary"))
                .child(app_icon(IconName::ChevronRight, 14.)),
        );
    }
    if selected {
        entry_row = entry_row.child(
            row()
                .shrink_0()
                .text_color(token("console.text_tertiary"))
                .child(app_icon(IconName::Return, 14.)),
        );
    }
    entry_row
}

/// The shared command palette modal shell. Renders nothing while closed. The
/// owning wrapper supplies entries via [`CommandPaletteModal::set_entries`]
/// and, for search-driven modes, a query handler via
/// [`CommandPaletteModal::set_query_handler`]. Keyboard bindings are handled
/// by the shell (zgx has no action dispatch), so the modal exposes
/// [`CommandPaletteModal::move_selection`], `confirm`, and `cancel`.
#[derive(Clone)]
pub struct CommandPaletteModal {
    open: Signal<bool>,
    query: Signal<String>,
    entries: Signal<Vec<PaletteEntry>>,
    selected: Signal<usize>,
    placeholder: Signal<String>,
    filterable: Signal<bool>,
    tab: Signal<Option<String>>,
    show_tabs: Signal<bool>,
    breadcrumbs: Signal<Vec<PaletteBreadcrumb>>,
    select_action: Signal<bool>,
    section_placeholders: Signal<HashMap<String, String>>,
    query_handler: Signal<Option<Rc<dyn Fn(String)>>>,
    browse_callback: Signal<Option<StringAction>>,
    on_closed: Option<Action>,
}

impl CommandPaletteModal {
    pub fn new(cx: &mut Context) -> Self {
        Self {
            open: cx.state(false),
            query: cx.state(String::new()),
            entries: cx.state(Vec::new()),
            selected: cx.state(0),
            placeholder: cx.state(String::new()),
            filterable: cx.state(true),
            tab: cx.state(None),
            show_tabs: cx.state(true),
            breadcrumbs: cx.state(Vec::new()),
            select_action: cx.state(false),
            section_placeholders: cx.state(HashMap::new()),
            query_handler: cx.state(None),
            browse_callback: cx.state(None),
            on_closed: None,
        }
    }

    pub fn reset_state(&self) {
        self.query.set(String::new());
        self.selected.set(0);
        self.tab.set(None);
        self.breadcrumbs.set(Vec::new());
        self.select_action.set(false);
        self.filterable.set(true);
        self.entries.mutate(|slot| {
            *slot = Vec::new();
            true
        });
    }

    pub fn set_navigation_crumbs(&self, crumbs: Vec<PaletteBreadcrumb>) {
        self.breadcrumbs.set(crumbs);
    }

    /// Whether the next Enter runs the selected entry's alternate action.
    pub fn set_select_action_callback(&self, enabled: bool) {
        self.select_action.set(enabled);
    }

    pub fn set_show_tabs(&self, show_tabs: bool) {
        self.show_tabs.set(show_tabs);
    }

    pub fn set_section_placeholders(&self, placeholders: HashMap<String, String>) {
        self.section_placeholders.set(placeholders);
    }

    pub fn clear_query(&self) {
        self.query.set(String::new());
    }

    pub fn set_entries(&self, entries: Vec<PaletteEntry>) {
        self.entries.mutate(|slot| {
            *slot = entries;
            true
        });
        self.selected.set(0);
    }

    pub fn set_placeholder(&self, placeholder: impl Into<String>) {
        self.placeholder.set(placeholder.into());
    }

    pub fn set_filterable(&self, filterable: bool) {
        self.filterable.set(filterable);
    }

    pub fn set_query_handler(&self, handler: impl Fn(String) + 'static) {
        self.query_handler.mutate(|slot| {
            *slot = Some(Rc::new(handler));
            true
        });
    }

    pub fn set_browse_callback(&self, callback: StringAction) {
        self.browse_callback.mutate(|slot| {
            *slot = Some(callback);
            true
        });
    }

    pub fn show(&self) {
        self.open.set(true);
    }

    pub fn hide(&self) {
        self.open.set(false);
    }

    pub fn toggle(&self) {
        self.open.set(!self.open.get());
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Move the highlight by `delta` visible rows, wrapping at both ends.
    pub fn move_selection(&self, delta: isize) {
        let layout = compute_palette_layout(
            &self.entries.get(),
            &self.query.get(),
            self.filterable.get(),
            self.tab.get().as_ref(),
        );
        let count = layout.visible.len();
        if count == 0 {
            return;
        }
        let current = self.selected.get().min(count - 1) as isize;
        let next = (current + delta).rem_euclid(count as isize) as usize;
        self.selected.set(next);
    }

    /// Run the selected entry. Navigation rows (`keep_open`) stay open.
    pub fn confirm(&self) {
        let layout = compute_palette_layout(
            &self.entries.get(),
            &self.query.get(),
            self.filterable.get(),
            self.tab.get().as_ref(),
        );
        let index = self.selected.get();
        let Some(entry_ix) = layout.visible.get(index).copied() else {
            return;
        };
        let entry = self.entries.get()[entry_ix].clone();
        (entry.handler)();
        if !entry.keep_open {
            self.hide();
        }
    }

    /// Escape closes the palette.
    pub fn cancel(&self) {
        self.hide();
    }

    /// A self-contained confirm callback for row click handlers.
    fn confirm_action(&self) -> Action {
        let modal = self.clone();
        Rc::new(move || modal.confirm())
    }

    /// Cycle the section tab bar.
    pub fn next_tab(&self) {
        let sections = compute_palette_layout(
            &self.entries.get(),
            &self.query.get(),
            self.filterable.get(),
            None,
        )
        .sections;
        let current = self.tab.get();
        let position = current
            .as_ref()
            .and_then(|tab| sections.iter().position(|s| s == tab))
            .map(|p| p as isize)
            .unwrap_or(-1);
        self.tab.set(
            sections
                .get((position + 1).rem_euclid(sections.len() as isize + 1) as usize)
                .cloned(),
        );
    }

    /// The modal's view: a dimmed overlay with one card — a search field,
    /// optional section tabs and a scrolling list of rows.
    pub fn view(&self) -> View {
        let open = self.open.clone();
        let query = self.query.clone();
        let entries = self.entries.clone();
        let selected = self.selected.clone();
        let filterable = self.filterable.clone();
        let tab = self.tab.clone();
        let show_tabs = self.show_tabs.clone();
        let placeholder = self.placeholder.clone();
        let breadcrumbs = self.breadcrumbs.clone();
        let select_action = self.select_action.clone();
        let section_placeholders = self.section_placeholders.clone();
        let query_handler = self.query_handler.clone();
        let browse_callback = self.browse_callback.clone();
        let modal_open = open.clone();
        let this = self.clone();

        modal("palette", open).child(component(move |cx| {
            // Fire the query handler on every change; palettes that fetch
            // remotely debounce in their own handler.
            let handler = query_handler.clone();
            let fired = cx.state(0u64);
            let watched = query.clone();
            cx.retain(cx.runtime().effect(move || {
                let text = watched.get();
                let _ = fired.get();
                if let Some(handler) = handler.get() {
                    handler(text);
                }
            }));
            let entries = entries.get();
            let layout = compute_palette_layout(
                &entries,
                &query.get(),
                filterable.get(),
                tab.get().as_ref(),
            );
            let selected_ix = selected.get();
            let confirm_action = this.confirm_action();
            let mut card = column()
                .id("palette-card")
                .w(560.)
                .max_h(480.)
                .rounded(10.)
                .border(1.)
                .border_color(token("console.border"))
                .bg(token("console.raised"))
                .overflow_hidden()
                .p(6.)
                .gap(4.)
                .on_click(move || {
                    modal_open.set(false);
                });

            for crumb in breadcrumbs.get() {
                let mut crumb_row = row()
                    .id(format!("palette-crumb-{}", crumb.label))
                    .px(8.)
                    .py(4.)
                    .rounded(6.)
                    .items_center()
                    .gap(6.)
                    .text_size(11.5)
                    .text_color(token("console.text_secondary"))
                    .hover(|style| style.bg(token("console.overlay")))
                    .child(text(crumb.label.clone()));
                if let Some(icon) = crumb.icon {
                    crumb_row = crumb_row.child(app_icon(icon, 12.));
                }
                card = card.child(crumb_row);
            }

            card = card.child(
                text_input("palette-query", query.clone())
                    .w_full()
                    .h(34.)
                    .px(10.)
                    .rounded(7.)
                    .bg(token("console.overlay"))
                    .text_size(13.)
                    .text_color(token("console.text"))
                    .placeholder_when(move || placeholder.get()),
            );

            let sections = layout.sections.clone();
            if show_tabs.get() && sections.len() >= 2 {
                let tabs: Vec<Option<String>> = std::iter::once(None)
                    .chain(sections.iter().cloned().map(Some))
                    .collect();
                card = card.child(row().gap(4.).children(tabs.into_iter().map(|tab_value| {
                    let is_active = tab.get().as_ref() == tab_value.as_ref();
                    let label = tab_value.clone().unwrap_or_else(|| "All".into());
                    row()
                        .id(format!("palette-tab-{label}"))
                        .px(8.)
                        .py(4.)
                        .rounded(6.)
                        .text_size(11.5)
                        .text_color(if is_active {
                            token("console.text")
                        } else {
                            token("console.text_tertiary")
                        })
                        .bg(if is_active {
                            token("console.overlay_strong").into()
                        } else {
                            Themed::Value(Color(0, 0, 0, 0))
                        })
                        .child(text(label))
                })));
            }

            if layout.visible.is_empty() {
                let placeholder_for_section = section_placeholders
                    .get()
                    .get(tab.get().as_deref().unwrap_or(""))
                    .cloned()
                    .unwrap_or_else(|| "No matching entries".to_string());
                card = card.child(
                    row()
                        .h(34.)
                        .px(8.)
                        .items_center()
                        .text_size(12.)
                        .text_color(token("console.text_tertiary"))
                        .child(text(placeholder_for_section)),
                );
            }
            for (row_ix, palette_row) in layout.rows.into_iter().enumerate() {
                match palette_row {
                    PaletteRow::Heading(section) => {
                        card = card.child(
                            row()
                                .px(10.)
                                .py(4.)
                                .text_size(10.5)
                                .font_weight(600)
                                .text_color(token("console.text_tertiary"))
                                .child(text(section)),
                        );
                    }
                    PaletteRow::Item { entry, visible } => {
                        let entry = entries[entry].clone();
                        let drill = browse_callback.get();
                        let is_selected = visible == selected_ix;
                        card = card.child(palette_entry_row(
                            &entry,
                            row_ix,
                            is_selected,
                            drill,
                            confirm_action.clone(),
                        ));
                    }
                }
            }
            let _ = select_action;
            card
        }))
    }
}

/// The palette wrapper the shell opens with ⌘K: one modal plus the caller's
/// static command list. The GPUI `CommandPalette` owned its entries in an
/// entity; zgx callers keep the list and call [`CommandPalette::set_entries`]
/// before [`CommandPalette::toggle`].
#[derive(Clone)]
pub struct CommandPalette {
    pub modal: CommandPaletteModal,
}

impl CommandPalette {
    pub fn new(cx: &mut Context) -> Self {
        Self {
            modal: CommandPaletteModal::new(cx),
        }
    }

    pub fn toggle(&self) {
        self.modal.toggle();
    }

    pub fn is_open(&self) -> bool {
        self.modal.is_open()
    }

    pub fn view(&self) -> View {
        self.modal.view()
    }
}
