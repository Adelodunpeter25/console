use super::*;

/// Debounce for typed queries (first open fires immediately).
pub const SEARCH_DEBOUNCE_MS: u64 = 100;
/// Hard cap on rows painted — server already caps ~20, this guards growth.
const MAX_RESULTS: usize = 40;

/// ⌘P quick file open palette, built on [`CommandPaletteModal`].
///
/// The GPUI version owned a `ConsoleClient` and debounced the search itself;
/// zgx has no effect scheduler here, so the query handler is a callback seam —
/// the caller registers [`QuickOpenPalette::set_search`] and pushes results
/// back with [`QuickOpenPalette::set_results`] (usually from a debounced
/// async task).
pub struct QuickOpenPalette {
    modal: CommandPaletteModal,
    on_open_file: Option<StringAction>,
}

impl QuickOpenPalette {
    pub fn new(cx: &mut Context) -> Self {
        Self {
            modal: CommandPaletteModal::new(cx),
            on_open_file: None,
        }
    }

    /// Set the callback invoked with a confirmed file's absolute path.
    pub fn set_on_open_file(&mut self, callback: StringAction) {
        self.on_open_file = Some(callback);
    }

    /// Register the query handler the caller debounces against.
    pub fn set_search(&self, search: impl Fn(String) + 'static) {
        self.modal.set_query_handler(search);
    }

    /// Push server search results into the open palette.
    pub fn set_results(&self, items: Vec<console_core::FileSearchResult>) {
        if self.modal.is_open() {
            self.modal.set_entries(self.entries_from_results(items));
        }
    }

    /// Convert server search results into palette rows. The label is the path
    /// relative to the project root; icons come from the file-type map
    /// (folders use the monochrome folder glyph). Confirming opens the file.
    fn entries_from_results(
        &self,
        items: Vec<console_core::FileSearchResult>,
    ) -> Vec<PaletteEntry> {
        let on_open_file = self.on_open_file.clone();
        let modal = self.modal.clone();
        items
            .into_iter()
            .take(MAX_RESULTS)
            .map(|item| {
                let path = item.absolute_path.clone();
                let label = item.relative_path.clone();
                let name = label.rsplit('/').next().unwrap_or(&label).to_string();
                let is_dir = item.is_dir;
                let on_open_file = on_open_file.clone();
                let modal = modal.clone();
                let mut entry = PaletteEntry::new(path.clone(), name, move || {
                    if let Some(on_open_file) = &on_open_file {
                        on_open_file(path.clone());
                    }
                    modal.hide();
                });
                // The folder only: the label already names the file.
                let dir = label
                    .rsplit_once('/')
                    .map(|(dir, _)| dir.to_string())
                    .unwrap_or_default();
                if !dir.is_empty() {
                    entry = entry.subtitle(dir);
                }
                if is_dir {
                    entry = entry.icon(IconName::Folder);
                } else {
                    entry = entry.file_icon(label);
                }
                entry
            })
            .collect()
    }

    /// Open the palette scoped to `root`, listing some of its files until the
    /// user types. `None` shows an empty state instead of searching the cwd.
    pub fn open(&self, root: Option<String>) {
        self.modal.reset_state();
        if root.is_none() {
            self.modal
                .set_placeholder("No project selected — press ⌘O to add one");
            self.modal.set_filterable(false);
            self.modal.set_entries(Vec::new());
        } else {
            self.modal.set_placeholder("Search files…");
            // Server-side search already answers the query; local filtering
            // would hide rows whose labels don't substring-match the query.
            self.modal.set_filterable(false);
            self.modal.set_entries(Vec::new());
        }
        self.modal.show();
    }

    pub fn hide(&self) {
        self.modal.hide();
    }

    pub fn is_open(&self) -> bool {
        self.modal.is_open()
    }

    pub fn view(&self) -> View {
        self.modal.view()
    }
}
