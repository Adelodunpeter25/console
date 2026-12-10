//! Devices tab: opening it in the active pane.

use console_core::WorkspaceTabConfig;
use console_ui::workspace::ops as workspace_ops;
use gpui::{AppContext, Context};

use crate::state::app::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// Open (or focus, if already open) the Devices tab in the right-hand split.
    pub fn open_device_tab(&mut self, cx: &mut Context<Self>) {
        // A Devices tab belongs to a chat's server; with no chat there is none.
        if self.workspace_chat().is_none() {
            return;
        }
        let pane_id = self.target_subtab_pane_id();
        let tab = WorkspaceTabConfig::Device {
            title: "Devices".to_string(),
            project_id: self.pane_workspace_key(&pane_id),
            last_active_at_ms: Some(chrono::Utc::now().timestamp_millis()),
        };
        workspace_ops::open_tab(&mut self.workspace_root, &pane_id, tab);
        self.active_pane_id = Some(pane_id);
        self.persist_workspaces();
        self.save_current_session_layout(cx);
        self.sync_workspace_webviews(cx);
        cx.notify();
    }

    /// Show the native device surface only while a Devices tab is the active
    /// tab of some pane and settings are closed.
    pub(crate) fn sync_device_webview(&self, cx: &mut Context<Self>) {
        let visible = !self.settings_open
            && !self.pull_requests_open
            && self.visible_leaves().iter().any(|leaf| {
                matches!(
                    leaf.active_tab_id
                        .as_deref()
                        .and_then(|id| leaf.tabs.iter().find(|t| t.id() == id)),
                    Some(WorkspaceTabConfig::Device { .. })
                )
            });
        let shown = self.desk_server_id();
        for (server, view) in &self.device_views {
            let on_screen = visible && shown.as_deref() == Some(server.as_str());
            view.update(cx, |view, cx| view.sync_native_state(on_screen, cx));
        }
    }

    pub fn device_view(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> gpui::Entity<console_ui::DeviceViewer> {
        let server = self.desk_server_id().unwrap_or_default();
        if let Some(view) = self.device_views.get(&server) {
            view.clone()
        } else {
            let client = self.client_for_server(&server);
            let entity = cx.entity().downgrade();
            let view = cx.new(|cx| {
                console_ui::DeviceViewer::new(client, window, cx).on_screenshot(
                    move |bytes, name, _window, cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.stage_device_screenshot(bytes, name, cx);
                            });
                        }
                    },
                )
            });
            self.device_views.insert(server, view.clone());
            view
        }
    }
}
