use super::*;

/// Finder-style folder chooser for a path on the SERVER's filesystem,
/// presented as its own window. Interaction mirrors Finder's browser: single
/// click highlights a row, double click opens, ".." goes to the parent.
///
/// The GPUI version fetched through `ConsoleClient` inside the component. In
/// the zgx port the caller performs the browse and hands the result back via
/// [`FileBrowser::set_listing`], so this struct stays presentational.
pub struct FileBrowser {
    /// Directory currently listed. None before the first response lands, at
    /// which point it is the server's home directory.
    current_path: Signal<Option<String>>,
    /// Parent of `current_path`, rendered as the ".." row.
    parent_path: Signal<Option<String>>,
    /// Folders only — files are dropped.
    entries: Signal<Vec<(String, String)>>,
    /// Row highlighted by a single click.
    selected: Signal<Option<String>>,
    loading: Signal<bool>,
    on_choose: StringAction,
    on_cancel: Action,
    on_open: Option<StringAction>,
}

impl FileBrowser {
    pub fn new(cx: &mut Context, on_choose: StringAction, on_cancel: Action) -> Self {
        Self {
            current_path: cx.state(None),
            parent_path: cx.state(None),
            entries: cx.state(Vec::new()),
            selected: cx.state(None),
            loading: cx.state(false),
            on_choose,
            on_cancel,
            on_open: None,
        }
    }

    /// The browse response the caller fetched for `path`.
    pub fn set_listing(
        &self,
        current_path: Option<String>,
        parent_path: Option<String>,
        entries: Vec<(String, String)>,
    ) {
        self.current_path.set(current_path);
        self.parent_path.set(parent_path);
        self.entries.set(entries);
        // The highlight refers to a row that no longer exists.
        self.selected.set(None);
        self.loading.set(false);
    }

    pub fn set_loading(&self, loading: bool) {
        self.loading.set(loading);
    }

    /// The folder a confirm should use: the highlighted row, or the directory
    /// being listed when nothing is highlighted.
    pub fn chosen(&self) -> Option<String> {
        self.selected.get().or_else(|| self.current_path.get())
    }

    pub fn current_path(&self) -> Option<String> {
        self.current_path.get()
    }

    /// Register the navigation callback the window shell wires to row
    /// double-clicks and the ".." row.
    pub fn on_open(mut self, on_open: StringAction) -> Self {
        self.on_open = Some(on_open);
        self
    }

    pub fn view(&self) -> View {
        let current = self.current_path.clone();
        let on_choose = self.on_choose.clone();
        let on_cancel = self.on_cancel.clone();

        let cancel_button = row()
            .id("file-browser-cancel")
            .px(12.)
            .py(6.)
            .rounded(6.)
            .border(1.)
            .border_color(token("console.border"))
            .bg(token("console.surface"))
            .text_size(12.)
            .font_weight(500)
            .text_color(token("console.text"))
            .on_click(move || on_cancel())
            .child(text("Cancel"));

        let choose = on_choose.clone();
        let chosen = self.chosen_signal();
        let choose_button = row()
            .id("file-browser-choose")
            .px(12.)
            .py(6.)
            .rounded(6.)
            .bg(gauge())
            .text_size(12.)
            .font_weight(500)
            .text_color(on_inverse())
            .on_click(move || {
                if let Some(chosen) = chosen.get() {
                    choose(chosen);
                }
            })
            .child(text("Use this folder"));

        let list = self.build_list();

        column()
            .w_full()
            .h_full()
            .bg(token("console.raised"))
            .child(
                column()
                    .shrink_0()
                    .px(20.)
                    .pt(44.)
                    .pb(14.)
                    .gap(2.)
                    .child(
                        text("Choose a folder")
                            .text_size(15.)
                            .font_weight(600)
                            .text_color(token("console.text")),
                    )
                    .child(
                        text("Folders on the server, not on this machine. Double-click to open.")
                            .text_size(12.)
                            .text_color(token("console.text_tertiary")),
                    )
                    .child(divider()),
            )
            .child(
                column()
                    .grow()
                    .min_h(0.)
                    .p(20.)
                    .gap(12.)
                    .child(
                        row()
                            .px(8.)
                            .py(6.)
                            .rounded(5.)
                            .bg(token("console.overlay"))
                            .border(1.)
                            .border_color(token("console.border"))
                            .text_size(11.5)
                            .text_color(token("console.text_secondary"))
                            .child(text_signal(move || {
                                let path = current.get();
                                path.unwrap_or_else(|| "Loading…".to_string())
                            })),
                    )
                    .child(list),
            )
            .child(divider())
            .child(
                row()
                    .shrink_0()
                    .px(20.)
                    .py(12.)
                    .gap(8.)
                    .justify_end()
                    .child(cancel_button)
                    .child(choose_button),
            )
    }

    fn chosen_signal(&self) -> Signal<Option<String>> {
        self.selected.clone()
    }

    fn build_list(&self) -> View {
        let parent = self.parent_path.clone();
        let selected = self.selected.clone();
        let entries = self.entries.clone();
        let loading = self.loading.clone();
        let on_open = self.on_open.clone();
        let on_choose = self.on_choose.clone();

        let mut list = column()
            .id("file-browser-list")
            .grow()
            .min_h(0.)
            .max_h(300.)
            .border(1.)
            .border_color(token("console.border"))
            .bg(token("console.surface"))
            .rounded(6.)
            .overflow_y_visible();

        if let Some(parent_path) = parent.get() {
            list = list.child(browser_row(
                "..",
                "Parent folder",
                false,
                false,
                Some(parent_path),
                selected.clone(),
                on_open.clone(),
            ));
        }
        for (name, path) in entries.get() {
            let is_selected = selected.get().as_deref() == Some(path.as_str());
            let row_path = path.clone();
            list = list.child(browser_row(
                &name,
                &path,
                is_selected,
                true,
                Some(row_path),
                selected.clone(),
                on_open.clone(),
            ));
        }
        if entries.get().is_empty() && parent.get().is_none() {
            list = list.child(
                row()
                    .px(8.)
                    .py(10.)
                    .text_size(11.5)
                    .text_color(token("console.text_ghost"))
                    .child(text_signal(move || {
                        if loading.get() {
                            "Loading…".to_string()
                        } else {
                            "No subfolders here.".to_string()
                        }
                    })),
            );
        }
        // The choose handler is captured so the confirm button's closure and
        // this list share one lifecycle.
        let _ = on_choose;
        list
    }
}

/// One row: folder name over its full path, highlighted when selected.
fn browser_row(
    name: &str,
    path: &str,
    selected: bool,
    navigable: bool,
    open_path: Option<String>,
    selected_signal: Signal<Option<String>>,
    on_open: Option<StringAction>,
) -> View {
    let name = name.to_string();
    let path = path.to_string();
    let mut row = column()
        .id(format!("file-browser-row-{path}"))
        .px(8.)
        .py(5.)
        .gap(1.)
        .cursor(Cursor::Pointer)
        .text_color(if selected {
            token("console.text")
        } else {
            token("console.text_secondary")
        });
    if selected {
        row = row.bg(token("console.overlay"));
    } else {
        row = row.hover(|style| style.bg(token("console.overlay")));
    }
    // ".." and folders both navigate; a normal folder's first click selects
    // it and the shell's `on_open` runs on double-click in the caller's wiring.
    let open = open_path;
    row = row
        .on_click({
            let open = open.clone();
            let on_open = on_open.clone();
            let selected_signal = selected_signal.clone();
            move || {
                if !navigable {
                    if let (Some(path), Some(on_open)) = (open.clone(), &on_open) {
                        on_open(path.clone());
                    }
                    return;
                }
                if let Some(path) = open.clone() {
                    selected_signal.set(Some(path));
                }
            }
        })
        .child(
            text(name)
                .text_size(12.5)
                .font_weight(500)
                .text_color(if selected {
                    gauge()
                } else {
                    token("console.text").into()
                }),
        )
        .child(
            text(path)
                .text_size(10.5)
                .text_color(token("console.text_ghost")),
        );
    row
}
