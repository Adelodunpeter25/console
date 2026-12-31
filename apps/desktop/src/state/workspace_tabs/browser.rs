use console_core::WorkspaceTabConfig;
use console_ui::browser::{BrowserView, default_browser_title};
use console_ui::workspace::ops as workspace_ops;
use gpui::{AppContext, Context, Entity, Focusable as _, Window};

use crate::state::app::ConsoleDesktopApp;

impl ConsoleDesktopApp {
    /// Open a new Browser tab in the active pane. No URL yet: the view shows
    /// its start page until the user submits an address or a port-open /
    /// chat-link navigates it via `open_browser_smart`.
    pub fn open_browser_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_browser_tab_with_url(None, true, window, cx);
    }

    /// Retrieve an existing `BrowserView` entity for `browser_id` or instantiate a
    /// new one, observing its URL and page title updates to synchronize back to the
    /// workspace tab strip.
    pub fn get_or_create_browser_view(
        &mut self,
        browser_id: &str,
        initial_url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<BrowserView> {
        if let Some(view) = self.browser_views.get(browser_id) {
            return view.clone();
        }

        // Decide chromeless before creating the view: reading the app entity
        // inside `cx.new` double-leases it (the app is mid-render here) and
        // panics.
        let is_artifact = self.browser_tab_is_artifact(browser_id);
        let view = cx.new(|cx| {
            let mut view = BrowserView::new(window, cx);
            if is_artifact {
                view.set_chromeless(true);
            }
            if let Some(url) = initial_url.clone()
                && !url.is_empty()
            {
                view.navigate_to_url(url, cx);
            }
            view
        });
        let handler_bid = browser_id.to_string();
        let app_entity = cx.entity().downgrade();
        view.update(cx, |v, _cx| {
            v.set_annotation_handler(move |annotation, cx| {
                // When the chip lands on a chat composer, the handler moves
                // keyboard focus there — the page must not take it back, so
                // the view skips its refocus.
                app_entity
                    .update(cx, |this, cx| {
                        this.stage_browser_annotation(&handler_bid, annotation, cx)
                    })
                    .unwrap_or(false)
            });
        });

        let refused_bid = browser_id.to_string();
        let refused_app = cx.entity().downgrade();
        view.update(cx, |v, _cx| {
            v.set_local_refused_handler(move |port, cx| {
                let _ = refused_app.update(cx, |this, cx| {
                    this.forward_refused_local_port(&refused_bid, port, cx)
                });
            });
        });

        let focus_bid = browser_id.to_string();
        let focus_app = cx.entity().downgrade();
        view.update(cx, |v, _cx| {
            v.set_user_focus_handler(move |cx| {
                let _ = focus_app.update(cx, |this, cx| this.focus_pane_of_browser(&focus_bid, cx));
            });
        });

        let bid = browser_id.to_string();
        let sub = cx.observe(&view, move |this, view, cx| {
            // The annotation popover floats above the native webview in GPUI,
            // so an open popover (or address context menu) must hide the
            // webview via the occlusion sync, and closing it must restore
            // the live surface. The view notifies on every such change.
            this.sync_workspace_webviews(cx);
            let (new_title, new_url) = {
                let bv = view.read(cx);
                let title = bv.tab_label().unwrap_or_else(|| "New Tab".to_string());
                let url = bv.current_url().unwrap_or("").to_string();
                (title, url)
            };
            // WebKit reports the host (e.g. `127.0.0.1:3201`) as the page
            // title when an HTML page has no <title>. For artifact tabs that
            // would replace the artifact's name with the local serve URL.
            let page_title = (new_title != default_browser_title(&new_url)).then(|| new_title.clone());
            let mut changed = false;
            for leaf in this.workspace_root.leaves_mut() {
                for tab in &mut leaf.tabs {
                    let tab_key = tab.id();
                    match tab {
                        WorkspaceTabConfig::Browser {
                            browser_id: id,
                            title,
                            url,
                            ..
                        } if id == &bid => {
                            if *title != new_title || *url != new_url {
                                *title = new_title.clone();
                                *url = new_url.clone();
                                changed = true;
                            }
                        }
                        // Artifact tabs have no url field: sync a real page
                        // title, but never the host:port fallback WebKit uses
                        // when the page has no <title>.
                        WorkspaceTabConfig::Artifact { title, .. }
                            if tab_key == bid && page_title.as_deref().is_some_and(|t| *title != t) =>
                        {
                            *title = page_title.clone().unwrap();
                            changed = true;
                        }
                        _ => {}
                    }
                }
            }
            for root in this.project_workspace_roots.values_mut() {
                for leaf in root.leaves_mut() {
                    for tab in &mut leaf.tabs {
                        let tab_key = tab.id();
                        match tab {
                            WorkspaceTabConfig::Browser {
                                browser_id: id,
                                title,
                                url,
                                ..
                            } if id == &bid => {
                                if *title != new_title || *url != new_url {
                                    *title = new_title.clone();
                                    *url = new_url.clone();
                                    changed = true;
                                }
                            }
                            WorkspaceTabConfig::Artifact { title, .. }
                                if tab_key == bid
                                    && page_title.as_deref().is_some_and(|t| *title != t) =>
                            {
                                *title = page_title.clone().unwrap();
                                changed = true;
                            }
                            _ => {}
                        }
                    }
                }
            }
            if changed {
                this.persist_workspaces();
                cx.notify();
            }
        });
        self._subscriptions.push(sub);

        self.browser_views
            .insert(browser_id.to_string(), view.clone());
        view
    }

    /// True when the browser view keyed `key` belongs to an Artifact tab
    /// (opened full page from an artifact card), which renders without the
    /// address-bar toolbar.
    fn browser_tab_is_artifact(&self, key: &str) -> bool {
        let matches_id = |tab: &WorkspaceTabConfig| tab.id() == key;
        let artifact = |tab: &WorkspaceTabConfig| {
            matches_id(tab) && matches!(tab, WorkspaceTabConfig::Artifact { .. })
        };
        self.workspace_root
            .leaves()
            .iter()
            .flat_map(|leaf| leaf.tabs.iter())
            .any(artifact)
            || self
                .project_workspace_roots
                .values()
                .flat_map(|root| root.leaves())
                .flat_map(|leaf| leaf.tabs.iter())
                .any(artifact)
    }

    /// Synchronize the visibility and occlusion state of all workspace browser webviews.
    /// Only browser tabs active in currently visible panes stay visible; inactive ones are hidden.
    pub fn sync_workspace_webviews(&self, cx: &mut Context<Self>) {
        let mut active_browser_ids: std::collections::HashSet<String> = self
            .visible_leaves()
            .into_iter()
            .filter_map(|leaf| {
                let active_id = leaf.active_tab_id.as_deref()?;
                leaf.tabs.iter().find(|t| t.id() == active_id)
            })
            .filter_map(|tab| match tab {
                WorkspaceTabConfig::Browser { browser_id, .. } => Some(browser_id.clone()),
                // Artifact tabs key their view by the tab's stable id.
                WorkspaceTabConfig::Artifact { .. } => Some(tab.id()),
                _ => None,
            })
            .collect();

        // Settings take over the window; native webviews paint above GPUI, so
        // they must be hidden rather than left at their old bounds.
        if self.settings_open || self.pull_requests_open {
            active_browser_ids.clear();
        }

        for (browser_id, view) in &self.browser_views {
            let is_active = active_browser_ids.contains(browser_id);
            view.update(cx, |v, cx| {
                v.sync_native_state(is_active, cx);
            });
        }

        // Media file tabs: the surface is visible only while its file tab is
        // the active tab of a visible pane.
        let active_media_paths: std::collections::HashSet<String> = self
            .visible_leaves()
            .into_iter()
            .filter_map(|leaf| {
                let active_id = leaf.active_tab_id.as_deref()?;
                leaf.tabs.iter().find(|t| t.id() == active_id)
            })
            .filter_map(|tab| match tab {
                WorkspaceTabConfig::File { path, .. } => Some(path.clone()),
                _ => None,
            })
            .filter(|path| self.file_preview_kind(path).is_media())
            .collect();
        for (path, view) in &self.file_media_views {
            let is_active = !self.pull_requests_open && active_media_paths.contains(path);
            view.update(cx, |v, cx| {
                v.sync_native_state(is_active, cx);
            });
        }
        self.sync_device_webview(cx);
        self.sync_computer_webview(cx);
    }

    /// A click into a page focuses the pane that holds its tab. Artifact
    /// views are keyed by their tab id directly; browser views by a
    /// `browser:<id>` tab id.
    fn focus_pane_of_browser(&mut self, browser_id: &str, cx: &mut Context<Self>) {
        let candidates = [browser_id.to_string(), format!("browser:{browser_id}")];
        let pane_id = self
            .visible_leaves()
            .into_iter()
            .find(|leaf| {
                leaf.active_tab_id
                    .as_deref()
                    .is_some_and(|id| candidates.iter().any(|c| c == id))
            })
            .map(|leaf| leaf.id.clone());
        if let Some(pane_id) = pane_id
            && self.active_pane_id.as_deref() != Some(pane_id.as_str())
        {
            self.focus_workspace_pane(&pane_id, cx);
        }
    }

    /// Open a Browser tab in the active pane, optionally seeded with a URL.
    /// Title defaults to host + port and updates from the page title when the
    /// view reports one.
    pub fn open_browser_tab_with_url(
        &mut self,
        url: Option<String>,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Browser tabs are deferred on Windows. A URL still opens in the
        // system browser so forwarded ports and chat links stay useful.
        if cfg!(target_os = "windows") {
            if let Some(url) = url {
                cx.open_url(&url);
            }
            return;
        }

        let pane_id = self.target_subtab_pane_id();
        self.open_browser_tab_in_pane(&pane_id, url, focus, window, cx);
    }

    /// Open a Browser tab in a specific pane.
    pub fn open_browser_tab_in_pane(
        &mut self,
        pane_id: &str,
        url: Option<String>,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane_id = pane_id.to_string();
        let (browser_id, tab) = self.new_browser_tab(url.clone(), None, None, &pane_id);
        if focus {
            workspace_ops::open_tab(&mut self.workspace_root, &pane_id, tab);
        } else {
            // Background open (agent-initiated): add the tab but leave the
            // user's current tab and pane focus alone.
            workspace_ops::open_tab_in_background(&mut self.workspace_root, &pane_id, tab);
        }
        self.active_pane_id = Some(pane_id);
        let view = self.finish_browser_tab_open(&browser_id, url, !focus, window, cx);
        if focus {
            // Focus the browser so keyboard input works immediately (address bar via ⌘L, etc.)
            window.focus(&view.read(cx).focus_handle(cx), cx);
        }
    }

    /// Build the id and tab config for the next browser tab in `pane_id`.
    /// `project_key` wins when given (agent tabs know their workspace); user
    /// tabs fall back to the pane's project selection.
    pub(crate) fn new_browser_tab(
        &self,
        url: Option<String>,
        owner_session: Option<String>,
        project_key: Option<String>,
        pane_id: &str,
    ) -> (String, WorkspaceTabConfig) {
        let browser_id = format!(
            "browser-{}-{}",
            chrono::Utc::now().timestamp_millis(),
            self.browser_views.len(),
        );
        let title = url
            .as_deref()
            .map(default_browser_title)
            .unwrap_or_else(|| "New Tab".into());
        let tab = WorkspaceTabConfig::Browser {
            browser_id: browser_id.clone(),
            url: url.unwrap_or_default(),
            title,
            session_id: owner_session,
            project_id: project_key.or_else(|| self.pane_workspace_key(pane_id)),
            last_active_at_ms: Some(chrono::Utc::now().timestamp_millis()),
        };
        (browser_id, tab)
    }

    /// Post-open bookkeeping once a browser tab is in a workspace tree:
    /// create/fetch the webview, ensure the host for background tabs, sync
    /// visibility, persist, and notify. Returns the view for focusing/results.
    fn finish_browser_tab_open(
        &mut self,
        browser_id: &str,
        url: Option<String>,
        background: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<BrowserView> {
        let view = self.get_or_create_browser_view(browser_id, url, window, cx);
        if background {
            // A background tab is never rendered, so create its native browser
            // now (hidden) so the page loads without the user clicking it. A
            // focused tab is rendered next frame, which creates it as usual.
            view.update(cx, |view, cx| view.ensure_host(window, cx));
        }
        self.sync_workspace_webviews(cx);
        self.persist_workspaces();
        cx.notify();
        view
    }

    /// Open a chat transcript web link inside the embedded browser (same path
    /// as forwarded-port previews). File links stay on workspace tabs.
    pub fn open_chat_url_in_browser(
        &mut self,
        url: String,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.open_port_in_browser(url, window, cx);
    }
}
