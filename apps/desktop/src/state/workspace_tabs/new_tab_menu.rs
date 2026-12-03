//! The workspace tab bar's `+` dropdown: one handle per pane. Every row
//! except New Chat opens in the right-hand split beside the chat, the same
//! place new browser tabs go.

use std::rc::Rc;

use console_ui::{ContextMenuHandle, IconName, MenuItem};
use gpui::{App, Context, WeakEntity, Window};

use crate::state::app::ConsoleDesktopApp;

fn kbd(mac: &'static str, other: &'static str) -> Option<&'static str> {
    Some(if cfg!(target_os = "macos") {
        mac
    } else {
        other
    })
}

impl ConsoleDesktopApp {
    /// Make sure every pane has a menu handle; the tab bar only has `&App`.
    pub(crate) fn ensure_new_tab_menus(&mut self, cx: &mut Context<Self>) {
        let pane_ids: Vec<String> = self
            .workspace_root
            .leaves()
            .iter()
            .map(|leaf| leaf.id.clone())
            .collect();
        for id in &pane_ids {
            if !self.new_tab_menus.contains_key(id) {
                self.new_tab_menus
                    .insert(id.clone(), ContextMenuHandle::new(cx));
            }
        }
        self.new_tab_menus.retain(|id, _| pane_ids.contains(id));
    }
}

pub(crate) fn new_tab_menu_items(
    entity: WeakEntity<ConsoleDesktopApp>,
    pane_id: String,
) -> Rc<dyn Fn(&mut App) -> Vec<MenuItem>> {
    Rc::new(move |cx| {
        // Computer and Devices belong to a chat's server, so with no chat in
        // the workspace there is nothing for them to attach to.
        let has_chat = entity
            .upgrade()
            .is_some_and(|app| app.read(cx).workspace_chat().is_some());
        let row = |label: &'static str,
                   icon: IconName,
                   shortcut: Option<&'static str>,
                   run: Rc<
            dyn Fn(&mut ConsoleDesktopApp, &mut Window, &mut Context<ConsoleDesktopApp>),
        >| {
            let entity = entity.clone();
            let pane_id = pane_id.clone();
            let item = MenuItem::new(label, move |window, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.active_pane_id = Some(pane_id.clone());
                        run(this, window, cx);
                    });
                }
            })
            .icon(icon.path());
            match shortcut {
                Some(s) => item.shortcut(s),
                None => item,
            }
        };

        // Shortest label first; ties follow the workspace's tab grouping.
        let mut items = vec![
            row(
                "Chat",
                IconName::ChatRoundLine,
                kbd("⌘N", "Ctrl+N"),
                Rc::new(|this, window, cx| this.open_floating_composer(window, cx)),
            ),
            row(
                "Files",
                IconName::FolderOpen,
                None,
                Rc::new(|this, _, cx| this.open_file_tree_tab(cx)),
            ),
        ];
        #[cfg(target_os = "macos")]
        items.push(
            row(
                "Devices",
                IconName::Smartphone,
                None,
                Rc::new(|this, _, cx| this.open_device_tab(cx)),
            )
            .disabled(!has_chat),
        );
        items.push(row(
            "Changes",
            IconName::FileDiff,
            None,
            Rc::new(|this, _, cx| this.open_changes_for_active_pane(cx)),
        ));
        // Browser tabs are deferred on Windows.
        #[cfg(not(target_os = "windows"))]
        items.push(row(
            "Browser",
            IconName::Global,
            kbd("⇧⌘B", "Ctrl+Shift+B"),
            Rc::new(|this, window, cx| this.open_browser_tab(window, cx)),
        ));
        items.push(row(
            "Terminal",
            IconName::Terminal,
            kbd("⇧⌘T", "Ctrl+Shift+T"),
            Rc::new(|this, window, cx| this.open_terminal_tab(window, cx)),
        ));
        #[cfg(target_os = "macos")]
        items.push(
            row(
                "Computer",
                IconName::Computer,
                None,
                Rc::new(|this, _, cx| this.open_computer_tab(cx)),
            )
            .disabled(!has_chat),
        );
        items
    })
}

impl ConsoleDesktopApp {
    /// Open the changes review for this workspace's chat in the right-hand
    /// split, whichever pane has focus.
    pub fn open_changes_for_active_pane(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self.workspace_chat().map(|(_, session)| session.to_owned()) else {
            return;
        };
        self.open_changes_review_tab(session_id, console_core::types::ChangesScope::AllTurns, cx);
    }
}
