use super::*;

/// ⌘⇧O project file browser palette: like [`QuickOpenPalette`] but rows carry
/// a drill-in chevron and a breadcrumb bar, so folders can be walked without
/// typing a full path. Search runs through the same callback seam.
pub struct ProjectBrowsePalette {
    modal: CommandPaletteModal,
    on_open_file: Option<StringAction>,
    /// Folder rows' confirm action re-queries with the folder path.
    browse_handler: Signal<Option<Rc<dyn Fn(String)>>>,
}

impl ProjectBrowsePalette {
    pub fn new(cx: &mut Context) -> Self {
        let browse_handler = cx.state::<Option<StringAction>>(None);
        let modal = CommandPaletteModal::new(cx);
        modal.set_browse_callback({
            let browse_handler = browse_handler.clone();
            Rc::new(move |path| {
                if let Some(browse) = browse_handler.get() {
                    browse(path);
                }
            })
        });
        Self {
            modal,
            on_open_file: None,
            browse_handler,
        }
    }

    pub fn set_on_open_file(&mut self, callback: StringAction) {
        self.on_open_file = Some(callback);
    }

    /// Register the folder-drill handler: receives the folder path to list.
    pub fn set_browse(&self, browse: impl Fn(String) + 'static) {
        self.browse_handler.mutate(|slot| {
            *slot = Some(Rc::new(browse));
            true
        });
    }

    /// Open scoped to `root`, starting at `cwd` (within the root).
    pub fn open(&self, root: Option<String>, cwd: Option<String>) {
        let _ = root;
        self.modal.reset_state();
        self.modal.set_placeholder("Browse files…");
        self.modal.set_filterable(false);
        if let Some(cwd) = cwd {
            self.modal
                .set_navigation_crumbs(vec![PaletteBreadcrumb::new(cwd, None)]);
        }
        self.modal.set_entries(Vec::new());
        self.modal.show();
    }

    pub fn hide(&self) {
        self.modal.hide();
    }

    pub fn is_open(&self) -> bool {
        self.modal.is_open()
    }

    /// Push one directory listing. File rows confirm-open; folder rows drill.
    pub fn set_entries(&self, entries: Vec<PaletteEntry>) {
        self.modal.set_entries(entries);
    }

    /// Build a file row (confirm opens) for the caller's listings.
    pub fn file_entry(
        &self,
        path: String,
        label: String,
        subtitle: Option<String>,
    ) -> PaletteEntry {
        let on_open_file = self.on_open_file.clone();
        let modal = self.modal.clone();
        let mut entry = PaletteEntry::new(path.clone(), label.clone(), move || {
            if let Some(on_open_file) = &on_open_file {
                on_open_file(path.clone());
            }
            modal.hide();
        });
        if let Some(subtitle) = subtitle {
            entry = entry.subtitle(subtitle);
        }
        entry.file_icon(label)
    }

    /// Build a folder row (chevron drills, confirm also drills).
    pub fn folder_entry(&self, path: String, label: String) -> PaletteEntry {
        let browse = self.browse_handler.clone();
        let drill = path.clone();
        let mut entry = PaletteEntry::new(path.clone(), label.clone(), move || {
            if let Some(browse) = browse.get() {
                browse(drill.clone());
            }
        })
        .icon(IconName::Folder);
        entry.drill_path = Some(path);
        entry
    }

    pub fn view(&self) -> View {
        self.modal.view()
    }
}
