use super::ConsoleDesktopApp;
use console_core::{SessionHeaderExt, SessionListItem, WorkspaceTabConfig};
use gpui::Context;

impl ConsoleDesktopApp {
    pub(crate) fn update_session_title_in_panes(
        &mut self,
        session_id: &str,
        title: &str,
        _cx: &mut Context<Self>,
    ) {
        console_ui::workspace::ops::rename_tabs(
            &mut self.workspace_root,
            |tab| matches!(tab, WorkspaceTabConfig::Chat { session_id: tab_id, .. } if tab_id == session_id),
            title.to_string(),
        );
        for root in self.project_workspace_roots.values_mut() {
            console_ui::workspace::ops::rename_tabs(
                root,
                |tab| matches!(tab, WorkspaceTabConfig::Chat { session_id: tab_id, .. } if tab_id == session_id),
                title.to_string(),
            );
        }
    }

    /// Sync open chat tab titles from a fresh session list so the tab bar and
    /// titlebar never stay stuck on "Generating title…" when a title arrives
    /// via list refresh instead of the live run stream.
    pub(crate) fn sync_session_titles_in_panes(&mut self, sessions: &[SessionListItem]) -> bool {
        let titles: std::collections::HashMap<&str, &str> = sessions
            .iter()
            .map(|s| (s.id.as_str(), s.display_title()))
            .collect();
        let mut changed = false;
        let mut sync_root = |root: &mut console_core::WorkspaceNode| {
            for leaf in root.leaves_mut() {
                for tab in &mut leaf.tabs {
                    if let WorkspaceTabConfig::Chat {
                        session_id, title, ..
                    } = tab
                        && let Some(&fresh) = titles.get(session_id.as_str())
                        && title != fresh
                    {
                        *title = fresh.to_string();
                        changed = true;
                    }
                }
            }
        };
        sync_root(&mut self.workspace_root);
        for root in self.project_workspace_roots.values_mut() {
            sync_root(root);
        }
        changed
    }
}
