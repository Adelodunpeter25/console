#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalAction {
    NewChat,
    NewTerminal,
    AddProject,
    QuickOpen,
    ToggleSidebar,
    OpenFiles,
    OpenChanges,
    OpenSettings,
    NextWorkspace,
    PreviousWorkspace,
    CloseTab,
    SplitPane,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub shortcut: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct GlobalActionState {
    pub palette_open: bool,
    pub last_action: Option<GlobalAction>,
}

impl GlobalActionState {
    pub fn command_palette(&self) -> Vec<PaletteEntry> {
        let modifier = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        };
        vec![
            PaletteEntry {
                id: "new-chat",
                label: "New Chat",
                shortcut: modifier,
            },
            PaletteEntry {
                id: "new-terminal",
                label: "New Terminal",
                shortcut: modifier,
            },
            PaletteEntry {
                id: "add-project",
                label: "Add Project",
                shortcut: modifier,
            },
            PaletteEntry {
                id: "quick-open",
                label: "Go to File",
                shortcut: modifier,
            },
            PaletteEntry {
                id: "toggle-left-sidebar",
                label: "Toggle Sidebar",
                shortcut: modifier,
            },
            PaletteEntry {
                id: "open-files",
                label: "Open Files",
                shortcut: "",
            },
            PaletteEntry {
                id: "open-changes",
                label: "Open Changes",
                shortcut: "",
            },
            PaletteEntry {
                id: "open-settings",
                label: "Open Settings",
                shortcut: modifier,
            },
        ]
    }

    pub fn activate(&mut self, action: GlobalAction) {
        self.last_action = Some(action);
        if action == GlobalAction::NewChat {
            self.palette_open = true;
        }
    }

    pub fn close_palette(&mut self) {
        self.palette_open = false;
    }
}
