use console_core::{SelectedModel, SessionHeaderExt, UpdateSessionDto};
use console_ui::utils::FilePreviewKind;
use console_ui::workspace::EmptyChatState;
use console_ui::{
    AutomationsPill, ComposerView, ModelDropdownMenu, PickerTab, PullRequestChip,
    QuestionInteractionCard, ShellEntry, ShellsPill, SubagentsPill, SuggestionItem,
    SuggestionsPill, Theme, WorkspaceFooter, centered_stripe, composer_pills, error_banner,
    notice_banner, queued_prompts_stack,
};
use gpui::{
    App, AppContext, Context, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};
use std::rc::Rc;

use crate::state::PaneChatSnapshot;
use crate::state::{ConsoleDesktopApp, ImageFileState};

/// Totals for a file list: one entry per unique path (a path touched twice is
/// still one file), with the churn summed. The pill and the review tab read the
/// same list, so this is the only place the numbers are derived.
fn changes_summary_of(
    files: &[console_core::types::GitFileEntry],
) -> console_ui::chat::change_chips::ChangesSummary {
    let mut paths: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut additions = 0u32;
    let mut deletions = 0u32;
    for file in files {
        paths.insert(file.path.as_str());
        additions += file.additions.unwrap_or(0);
        deletions += file.deletions.unwrap_or(0);
    }
    console_ui::chat::change_chips::ChangesSummary {
        files: paths.len(),
        additions,
        deletions,
    }
}

impl ConsoleDesktopApp {
    pub(crate) fn render_workspace_content(
        &mut self,
        pane_id: &str,
        active_tab: Option<&console_core::WorkspaceTabConfig>,
        on_new_chat: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // No chat tab open in this pane — show the centered empty state
        // (no transcript, no composer, no footer) instead of chat chrome.
        if active_tab.is_none() {
            return EmptyChatState::new(on_new_chat).into_any_element();
        }

        // Settings tab: render the embedded settings view for the active pane.
        if let Some(console_core::WorkspaceTabConfig::Settings {
            active_tab: subtab, ..
        }) = active_tab
        {
            let tab = subtab
                .as_deref()
                .and_then(console_ui::settings::SettingsTab::from_id)
                .unwrap_or(console_ui::settings::SettingsTab::Providers);
            let view = self.get_or_create_settings_view(tab, window, cx);
            return div().size_full().child(view).into_any_element();
        }

        // Terminal tab: render the live terminal surface for its id.
        // No cwd fallback: rehydrated tabs without a known folder must
        // not respawn with the process cwd or "." (it may not exist on the
        // current server). Surface a placeholder instead.
        if let Some(console_core::WorkspaceTabConfig::Terminal { terminal_id, .. }) = active_tab {
            if !self.terminals.contains_key(terminal_id) {
                let Some(cwd) = self.pane_folder(pane_id) else {
                    let theme = Theme::current(cx);
                    return div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(theme.text_ghost)
                        .text_size(px(12.0))
                        .child("Select a project to open a terminal")
                        .into_any_element();
                };
                self.get_or_create_terminal_view(terminal_id, cwd, window, cx);
            }
            let theme = Theme::current(cx);
            return match self.terminals.get(terminal_id) {
                Some(view) => div().size_full().child(view.clone()).into_any_element(),
                None => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.text_ghost)
                    .text_size(px(12.0))
                    .child("Terminal session ended")
                    .into_any_element(),
            };
        }

        // Browser tab: render the native browser surface for its id.
        // Rehydrated tabs (persisted across launches) have no live view
        // yet: recreate it and re-navigate to the stored url.
        if let Some(console_core::WorkspaceTabConfig::Browser {
            browser_id, url, ..
        }) = active_tab
        {
            let view = self.get_or_create_browser_view(
                browser_id,
                if url.is_empty() {
                    None
                } else {
                    Some(url.clone())
                },
                window,
                cx,
            );
            view.update(cx, |v, cx| {
                v.sync_native_state(true, cx);
            });
            return div().size_full().child(view).into_any_element();
        }
        // Artifact tab: render the artifact full page in a chromeless browser
        // view (no toolbar), keyed by the tab's stable id. The URL is resolved
        // once at open time and cached; a rehydrated tab resolves it on
        // demand.
        if let Some(console_core::WorkspaceTabConfig::Artifact {
            path, session_id, ..
        }) = active_tab
        {
            let tab_id = active_tab.map(|t| t.id()).unwrap_or_default();
            if let Some(view) = self.browser_views.get(&tab_id).cloned() {
                view.update(cx, |v, cx| {
                    v.sync_native_state(true, cx);
                });
                return div().size_full().child(view).into_any_element();
            }
            if let Some(url) = self.artifact_urls.get(&tab_id).cloned() {
                let view = self.get_or_create_browser_view(&tab_id, Some(url), window, cx);
                view.update(cx, |v, cx| {
                    v.sync_native_state(true, cx);
                });
                return div().size_full().child(view).into_any_element();
            }
            let is_dark = console_ui::theme::Theme::current(cx).is_dark;
            let path = path.clone();
            let session_id = session_id.clone();
            cx.spawn(async move |app, cx| {
                let url = console_ui::chat::resolve_html_url_for_session(
                    &path,
                    session_id.as_deref(),
                    is_dark,
                    false,
                )
                .await;
                if let Some(url) = url {
                    let _ = app.update(cx, |this, cx| {
                        if this.browser_views.contains_key(&tab_id) {
                            return;
                        }
                        this.artifact_urls.insert(tab_id.clone(), url);
                        cx.notify();
                    });
                }
            })
            .detach();
            return div().size_full().into_any_element();
        }
        // File tab: render full-page MarkdownViewer, FileViewer, ImagePreview, or BlockedFilePanel
        if let Some(console_core::WorkspaceTabConfig::File { path, .. }) = active_tab {
            return self.render_file_tab(pane_id, path, window, cx);
        }

        // Diff tab: render full-page DiffViewer
        if let Some(console_core::WorkspaceTabConfig::Diff { path, .. }) = active_tab {
            return self.render_diff_tab(pane_id, path, window, cx);
        }

        // Changes review tab: every changed file in the working tree or the
        // tab's commit, stacked with per-file mark-as-reviewed state.
        if let Some(console_core::WorkspaceTabConfig::ChangesReview {
            session_id,
            commit,
            server_id,
            ..
        }) = active_tab
        {
            return self.render_changes_review_tab(
                session_id.clone(),
                server_id.clone(),
                commit.clone(),
                active_tab.map(|tab| tab.id()).unwrap_or_default(),
                pane_id,
                window,
                cx,
            );
        }

        if let Some(console_core::WorkspaceTabConfig::Device { .. }) = active_tab {
            let device = self.device_view(window, cx);
            device.update(cx, |view, cx| view.sync_native_state(true, cx));
            return div().size_full().child(device).into_any_element();
        }

        if let Some(console_core::WorkspaceTabConfig::Computer { .. }) = active_tab {
            let computer = self.computer_view(window, cx);
            computer.update(cx, |view, cx| view.sync_native_state(true, cx));
            return div().size_full().child(computer).into_any_element();
        }

        if let Some(console_core::WorkspaceTabConfig::AgentBrowser {
            session_id,
            server_id,
            ..
        }) = active_tab
        {
            self.refresh_stale_agent_browser_tabs(session_id, cx);
            let view = self.agent_browser_view(session_id, server_id.as_deref(), cx);
            return div().size_full().child(view).into_any_element();
        }

        if let Some(console_core::WorkspaceTabConfig::PullRequest {
            server_id,
            owner,
            repo,
            number,
            ..
        }) = active_tab
        {
            let tab_id = active_tab.map(|tab| tab.id()).unwrap_or_default();
            let client = self.client_for_server(server_id);
            let app_entity = cx.entity().downgrade();
            let view = match self.pull_request_views.get(&tab_id) {
                Some(view) => view.clone(),
                None => {
                    let view = cx.new(|cx| {
                        console_ui::PullRequestsView::new_for_detail(
                            client,
                            server_id.clone(),
                            owner.clone(),
                            repo.clone(),
                            *number,
                            window,
                            cx,
                        )
                    });
                    self.pull_request_views.insert(tab_id, view.clone());
                    view
                }
            };
            let fresh_client = self.client_for_server(server_id);
            view.update(cx, |view, cx| {
                view.set_on_open_session(std::rc::Rc::new(move |session_id, _window, cx| {
                    if let Some(app) = app_entity.upgrade() {
                        app.update(cx, |this, cx| this.select_and_open_session(session_id, cx));
                    }
                }));
                view.set_detail_client(fresh_client, cx);
            });
            return div().size_full().child(view).into_any_element();
        }

        if let Some(console_core::WorkspaceTabConfig::FileTree { .. }) = active_tab {
            let tab_id = active_tab.map(|tab| tab.id()).unwrap_or_default();
            return self.render_file_tree_tab(tab_id, cx);
        }

        // Chat tab: transcript, pills, banners, composer and footer.
        self.render_chat_tab(pane_id, window, cx)
    }

    /// File tab: full-page MarkdownViewer, FileViewer, ImagePreview, or
    /// BlockedFilePanel, per the file's kind. Split out of
    /// `render_workspace_content`; each arm renders one preview shape.
    fn render_file_tab(
        &mut self,
        pane_id: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // A file tab in the chat's subtab split renders in a pane that never
        // hosted a chat: give it its own composer and comment storage, or it
        // would silently borrow the main pane's.
        self.ensure_workspace_pane_state(pane_id, window, cx);
        let path = path.to_owned();

        let theme = Theme::current(cx);
        let kind = self.file_preview_kind(&path);

        // A text/markdown file that could not be read shows why, with a
        // retry, instead of the loading placeholder it would otherwise sit
        // on forever.
        if matches!(kind, FilePreviewKind::Markdown | FilePreviewKind::Text)
            && !self.open_file_contents.contains_key(&path)
            && let Some(message) = self.open_file_errors.get(&path).cloned()
        {
            let retry_path = path.clone();
            let entity = cx.entity().downgrade();
            return console_ui::BlockedFilePanel::new("Couldn't open file", message)
                .icon(console_ui::IconName::TriangleAlert)
                .on_retry(move |_w, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.open_file_errors.remove(&retry_path);
                            this.fetch_file_tab_content(retry_path.clone(), cx);
                            cx.notify();
                        });
                    }
                })
                .into_any_element();
        }

        match kind {
            FilePreviewKind::RasterImage => {
                let state = self.ensure_image_file_state(&path, cx);
                self.render_image_file(
                    path,
                    state,
                    false,
                    "Loading image...",
                    "Failed to load image",
                    &theme,
                    cx,
                )
            }
            FilePreviewKind::Blocked => {
                // A binary file never becomes an image: a Loaded answer here
                // means the type sniffer could not classify it, so it renders
                // as the blocked panel the other arms never see.
                let state = match self.ensure_image_file_state(&path, cx) {
                    ImageFileState::Loaded { .. } => ImageFileState::Blocked {
                        title: "Binary file".to_string(),
                        message: format!(
                            "\"{path}\" isn't a text file, so there's nothing to preview here."
                        ),
                    },
                    state => state,
                };
                self.render_image_file(
                    path,
                    state,
                    false,
                    "Checking file...",
                    "Preview unavailable",
                    &theme,
                    cx,
                )
            }
            FilePreviewKind::Svg => {
                let mode = self
                    .svg_preview_mode
                    .get(&path)
                    .copied()
                    .unwrap_or(console_ui::SvgViewMode::Preview);
                match mode {
                    console_ui::SvgViewMode::Preview => {
                        let state = self.ensure_image_file_state(&path, cx);
                        self.render_image_file(
                            path,
                            state,
                            true,
                            "Loading SVG preview...",
                            "Failed to render SVG",
                            &theme,
                            cx,
                        )
                    }
                    console_ui::SvgViewMode::Source => {
                        let Some(content) = self.ensure_text_file_state(&path, cx) else {
                            return Self::file_loading_content_panel(&theme);
                        };
                        let file_viewer =
                            self.file_editor_viewer(pane_id, &path, &content, &theme, window, cx);
                        let header = console_ui::svg_source_header(
                            theme,
                            Some(Rc::new(Self::svg_mode_toggled(path, cx))),
                        );
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .child(header)
                            .child(div().flex_1().min_h_0().size_full().child(file_viewer))
                            .into_any_element()
                    }
                }
            }
            FilePreviewKind::Markdown => {
                let mode = self
                    .svg_preview_mode
                    .get(&path)
                    .copied()
                    .unwrap_or(console_ui::SvgViewMode::Preview);
                let header = console_ui::view_header(
                    theme,
                    "Markdown",
                    mode,
                    Some(Rc::new(Self::svg_mode_toggled(path.clone(), cx))),
                );

                if mode == console_ui::SvgViewMode::Source {
                    let Some(content) = self.ensure_text_file_state(&path, cx) else {
                        return Self::file_loading_content_panel(&theme);
                    };
                    let file_viewer =
                        self.file_editor_viewer(pane_id, &path, &content, &theme, window, cx);
                    return div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .child(header)
                        .child(div().flex_1().min_h_0().size_full().child(file_viewer))
                        .into_any_element();
                }

                if !self.open_file_contents.contains_key(&path) {
                    self.fetch_file_tab_content(path.clone(), cx);
                }
                let content = self
                    .open_file_contents
                    .get(&path)
                    .cloned()
                    .unwrap_or_else(|| "Loading file content...".to_string());

                let view = self.get_or_build_markdown_view(&path, &content);
                let selection = self.viewer_markdown_selection(&path);
                let block_count = view.borrow().block_count();
                let list_state = self.viewer_list_state(&format!("md:{}", path), block_count, 60.0);
                let scrollbar_state = self.viewer_scrollbar_state(&format!("md:{}", path));
                // Clicked links route like the transcript's: file paths open
                // as workspace tabs, web URLs open in the embedded browser.
                // Without a handler links fall through to the OS URL opener,
                // which rejects bare file paths (macOS error -50).
                let pane = pane_id.to_owned();
                let entity: gpui::WeakEntity<ConsoleDesktopApp> = cx.entity().downgrade();
                let link_handler: console_ui::markdown::render::LinkHandler =
                    std::rc::Rc::new(move |url: &str, window, cx| {
                        if let Some(app) = entity.upgrade() {
                            if console_shared::markdown::file_links::is_web_url(url) {
                                app.update(cx, |this, cx| {
                                    this.open_chat_url_in_browser(url.to_owned(), window, cx);
                                });
                            } else if console_shared::markdown::file_links::is_file_link(url) {
                                app.update(cx, |this, cx| {
                                    this.open_file_link(url.to_owned(), &pane.clone(), cx);
                                });
                            }
                        }
                    });
                let viewer = console_ui::MarkdownViewer::new(path, view, list_state)
                    .selection(selection)
                    .scrollbar_state(scrollbar_state)
                    .link_handler(link_handler);
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(div().flex_1().min_h_0().size_full().child(viewer))
                    .into_any_element()
            }
            FilePreviewKind::Video
            | FilePreviewKind::Audio
            | FilePreviewKind::Pdf
            | FilePreviewKind::Details => {
                let Some(details) = self.ensure_media_file_state(&path, cx) else {
                    if self.open_file_errors.contains_key(&path) {
                        let message = self
                            .open_file_errors
                            .get(&path)
                            .cloned()
                            .unwrap_or_default();
                        let retry_path = path.clone();
                        let entity = cx.entity().downgrade();
                        return console_ui::BlockedFilePanel::new("Couldn't open file", message)
                            .icon(console_ui::IconName::TriangleAlert)
                            .on_retry(move |_w, cx| {
                                if let Some(app) = entity.upgrade() {
                                    app.update(cx, |this, cx| {
                                        this.open_file_errors.remove(&retry_path);
                                        this.fetch_file_tab_content(retry_path.clone(), cx);
                                        cx.notify();
                                    });
                                }
                            })
                            .into_any_element();
                    }
                    return Self::file_loading_panel("Loading file…", &theme);
                };

                let file_name = std::path::Path::new(&path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&path)
                    .to_string();

                // Details files get a metadata card — no webview needed.
                let Some(player_kind) = details.player_kind() else {
                    let size_label = details
                        .size_bytes
                        .map(console_ui::format_bytes)
                        .unwrap_or_else(|| "Unknown".to_string());
                    return div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme.canvas)
                        .child(
                            div()
                                .w(px(360.0))
                                .p(px(24.0))
                                .rounded(px(10.0))
                                .bg(theme.surface)
                                .border_1()
                                .border_color(theme.border)
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(10.0))
                                .child(console_ui::file_type_icon(&path, 40.0))
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme.text)
                                        .child(file_name),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(16.0))
                                        .text_size(px(12.0))
                                        .text_color(theme.text_secondary)
                                        .child(details.mime_label)
                                        .child(size_label),
                                ),
                        )
                        .into_any_element();
                };

                // Video/audio/PDF: reuse or create the webview surface. The
                // view builds its page from the media URL, which needs the
                // auth token — fetched async, so the entity is created by a
                // task and this render shows the loading panel until it lands.
                if !self.file_media_views.contains_key(&path) {
                    self.spawn_media_view(&path, file_name, player_kind, window, cx);
                    return Self::file_loading_panel("Loading media…", &theme);
                }
                let view = self.file_media_views.get(&path).cloned().unwrap();
                view.update(cx, |v, cx| v.sync_native_state(true, cx));
                div().size_full().child(view).into_any_element()
            }
            FilePreviewKind::Text => {
                let Some(content) = self.ensure_text_file_state(&path, cx) else {
                    return Self::file_loading_content_panel(&theme);
                };

                let viewer = self.file_editor_viewer(pane_id, &path, &content, &theme, window, cx);
                // No composer here: with one chat per desk the chat pane is
                // always beside the file, and that is where prompts — and the
                // staged comments collected from every pane — are sent from.
                div().size_full().child(viewer).into_any_element()
            }
        }
    }
    /// Create the `FileMediaView` for a video/audio/PDF file tab. The media
    /// URL embeds the device auth token (webviews cannot send the bearer
    /// header on subresource requests), so it is resolved asynchronously and
    /// the entity is inserted once it lands; renders show a loading panel
    /// until then.
    fn spawn_media_view(
        &mut self,
        path: &str,
        title: String,
        kind: console_ui::MediaFileKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let client = self.client_for_desk();
        let file_path = path.to_owned();
        let window_handle = window.window_handle();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let token = client.transport().auth_token().await;
            let url = client.fs.media_url(&file_path, token.as_deref()).await;
            // An unaddressed client builds a host-less URL the player cannot load.
            let url = url.starts_with("http").then_some(url);
            let _ = cx.update(|cx| {
                let _ = window_handle.update(cx, |_, window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            // A tab closed while the URL resolved must not
                            // resurrect its surface.
                            if !this.file_media_views.contains_key(&file_path)
                                && this.file_path_is_open(&file_path)
                            {
                                let Some(url) = url else {
                                    this.set_error(
                                        "Couldn't reach the server that owns this file."
                                            .to_string(),
                                        cx,
                                    );
                                    return;
                                };
                                let view = cx.new(|cx| {
                                    console_ui::FileMediaView::new(
                                        file_path.clone(),
                                        title.clone(),
                                        kind,
                                        url.clone(),
                                        window,
                                        cx,
                                    )
                                });
                                this.file_media_views.insert(file_path.clone(), view);
                                cx.notify();
                            }
                        });
                    }
                });
            });
        })
        .detach();
    }

    /// Fetch-on-demand the decoded image for `path`, answering the current
    /// state (Loading until the fetch lands).
    fn ensure_image_file_state(&mut self, path: &str, cx: &mut Context<Self>) -> ImageFileState {
        if !self.open_image_contents.contains_key(path) {
            self.fetch_file_tab_content(path.to_owned(), cx);
        }
        self.open_image_contents
            .get(path)
            .cloned()
            .unwrap_or(ImageFileState::Loading)
    }

    /// Fetch-on-demand the probed media metadata for `path`; None while the
    /// fetch is in flight (or failed outside the read-error path).
    fn ensure_media_file_state(
        &mut self,
        path: &str,
        cx: &mut Context<Self>,
    ) -> Option<crate::state::FileMediaDetails> {
        if !self.open_media_contents.contains_key(path) && !self.open_file_errors.contains_key(path)
        {
            self.fetch_file_tab_content(path.to_owned(), cx);
        }
        self.open_media_contents.get(path).cloned()
    }

    /// Fetch-on-demand the decoded text for `path`; None while the fetch is
    /// in flight (or failed outside the read-error path the caller handles).
    fn ensure_text_file_state(&mut self, path: &str, cx: &mut Context<Self>) -> Option<String> {
        if !self.open_file_contents.contains_key(path) {
            self.fetch_file_tab_content(path.to_owned(), cx);
        }
        self.open_file_contents.get(path).cloned()
    }

    /// One image-file preview covering every [`ImageFileState`]: the loading
    /// spinner, the zoomable ImagePreview (SVG-decorated when `is_svg`), the
    /// retry panel, and the blocked panel. The kind-specific bits — labels
    /// and titles — arrive as parameters.
    fn render_image_file(
        &mut self,
        path: String,
        state: ImageFileState,
        is_svg: bool,
        loading_label: &str,
        failed_title: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match state {
            ImageFileState::Loading => Self::file_loading_panel(loading_label, theme),
            ImageFileState::Loaded {
                image,
                w,
                h,
                size_bytes,
                mime,
            } => {
                let meta = console_ui::ImageMeta {
                    width: w,
                    height: h,
                    size_bytes: Some(size_bytes),
                    mime_type: Some(mime),
                };
                let zoom_img = image.clone();
                let toggle_path = path.clone();
                let mut preview = console_ui::ImagePreview::new(path, image).meta(meta);
                if is_svg {
                    preview = preview
                        .is_svg(true)
                        .svg_mode(console_ui::SvgViewMode::Preview)
                        .on_toggle_svg_mode(Self::svg_mode_toggled(toggle_path, cx));
                }
                let entity = cx.entity().downgrade();
                preview
                    .on_zoom(move |_w, cx| {
                        let img = zoom_img.clone();
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.open_image_viewer(img, cx);
                            });
                        }
                    })
                    .into_any_element()
            }
            ImageFileState::Failed { message } => {
                Self::file_retry_panel(failed_title, message, path, cx)
            }
            ImageFileState::Blocked { title, message } => {
                console_ui::BlockedFilePanel::new(title, message)
                    .icon(console_ui::IconName::File)
                    .into_any_element()
            }
        }
    }

    /// The spinner row every file-preview loading state shares.
    fn file_loading_panel(label: &str, theme: &Theme) -> gpui::AnyElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .text_color(theme.text_tertiary)
            .text_size(px(13.0))
            .child(console_ui::primitives::motion::spin_slow(
                console_ui::IconName::LoaderCircle,
                16.0,
                theme.text_tertiary,
            ))
            .child(label.to_owned())
            .into_any_element()
    }

    /// The "still fetching" panel shown while a text/markdown fetch is in
    /// flight: the same centered spinner row as the image states.
    fn file_loading_content_panel(theme: &Theme) -> gpui::AnyElement {
        Self::file_loading_panel("Loading file…", theme)
    }

    /// The "failed" panel whose retry refetches the tab content.
    fn file_retry_panel(
        title: &str,
        message: String,
        path: String,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let entity = cx.entity().downgrade();
        console_ui::BlockedFilePanel::new(title, message)
            .icon(console_ui::IconName::TriangleAlert)
            .on_retry(move |_w, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.fetch_file_tab_content(path.clone(), cx);
                    });
                }
            })
            .into_any_element()
    }

    /// The store-then-notify closure every SVG preview-mode toggle shares
    /// (preview header, source header, markdown header). Callers wrap it in
    /// `Rc` where the builder wants a trait object.
    fn svg_mode_toggled(
        path: String,
        cx: &Context<Self>,
    ) -> impl Fn(console_ui::SvgViewMode, &mut Window, &mut App) + 'static {
        let entity = cx.entity().downgrade();
        move |new_mode, _w, cx| {
            if let Some(app) = entity.upgrade() {
                app.update(cx, |this, cx| {
                    this.svg_preview_mode.insert(path.clone(), new_mode);
                    cx.notify();
                });
            }
        }
    }

    /// The editor-backed FileViewer the SVG-source, Markdown-source, and
    /// text tabs share.
    fn file_editor_viewer(
        &mut self,
        pane_id: &str,
        path: &str,
        content: &str,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> console_ui::FileViewer {
        let editor_view = self.get_or_build_editor_view(path, content, theme, cx);
        let comment_cards = self.file_comment_cards(pane_id, path, window, cx);
        console_ui::FileViewer::new(editor_view)
            .path(self.comment_display_path(pane_id, path))
            .comments(comment_cards)
    }

    /// Diff tab: full-page DiffViewer.
    fn render_diff_tab(
        &mut self,
        pane_id: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // Same as the file tab: the subtab split needs its own pane state.
        self.ensure_workspace_pane_state(pane_id, window, cx);
        let path = path.to_owned();

        // A tab restored from disk has no diff loaded; fetch it once.
        if !self.open_diff_contents.contains_key(&path) {
            self.open_diff_contents
                .insert(path.clone(), console_core::DiffResult::default());
            self.load_diff_for_tab(pane_id, path.clone(), cx);
        }

        let diff_result = self
            .open_diff_contents
            .get(&path)
            .cloned()
            .unwrap_or_default();
        let theme = Theme::current(cx);
        let diff_view = self.get_or_build_diff_view(&path, &diff_result, &theme, cx);
        self.sync_diff_comments(pane_id, &path, &diff_view, None, window, cx);
        // No composer here either — same as the file tab: the chat pane
        // beside this split is where prompts are sent from.
        div()
            .size_full()
            .child(
                console_ui::DiffViewer::new(diff_view)
                    .path(self.comment_display_path(pane_id, &path)),
            )
            .into_any_element()
    }

    /// Files tab: the project's file tree; selecting a file opens it as a tab.
    fn render_file_tree_tab(&mut self, tab_id: String, cx: &mut Context<Self>) -> gpui::AnyElement {
        // A tab restored from disk has no tree yet; load it once. The fetch
        // fills every open Files tab's entry.
        if !self.file_tree_data.contains_key(&tab_id) {
            self.file_tree_data
                .insert(tab_id.clone(), self.file_tree_nodes.clone());
            self.refresh_file_tree(cx);
        }
        let tree = self
            .file_tree_data
            .get(&tab_id)
            .cloned()
            .unwrap_or_else(|| self.file_tree_nodes.clone());
        let expanded = self
            .file_tree_expanded
            .get(&tab_id)
            .cloned()
            .unwrap_or_default();
        // One-shot: scroll to the revealed row on the next painted frame.
        // Kept until the row exists: the tree may still be loading.
        let reveal_path = self.file_tree_reveal_path.clone().filter(|path| {
            console_ui::FileTreeView::row_index_for_path(&tree, path, &expanded, "").is_some()
        });
        if reveal_path.is_some() {
            self.file_tree_reveal_path = None;
        }
        let entity = cx.entity().downgrade();
        let entity_for_select = entity.clone();
        let on_toggle_folder: Rc<dyn Fn(String, &mut Window, &mut App)> = {
            let entity = entity.clone();
            let tab_id = tab_id.clone();
            Rc::new(move |path, _w, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.toggle_file_tree_folder(&tab_id, path, cx);
                    });
                }
            })
        };
        let entity_browser = entity.clone();
        let on_open_browser: Rc<dyn Fn(String, &mut Window, &mut App)> =
            Rc::new(move |path, _w, cx| {
                if let Some(app) = entity_browser.upgrade() {
                    app.update(cx, |this, cx| {
                        let target_pane = this.target_subtab_pane_id();
                        this.open_html_in_browser_tab(&target_pane, path, cx);
                    });
                }
            });
        let on_select_file: Rc<dyn Fn(String, &mut Window, &mut App)> =
            Rc::new(move |path, _w, cx| {
                if let Some(app) = entity_for_select.upgrade() {
                    app.update(cx, |this, cx| this.open_file_tab(path, cx));
                }
            });
        let entity_download = entity.clone();
        let on_download: Rc<dyn Fn(String, &mut Window, &mut App)> =
            Rc::new(move |path, _w, cx| {
                if let Some(app) = entity_download.upgrade() {
                    app.update(cx, |this, cx| this.download_file_tree_file(path, cx));
                }
            });
        let entity_delete = entity;
        let on_delete: Rc<dyn Fn(String, bool, &mut Window, &mut App)> =
            Rc::new(move |path, is_dir, _w, cx| {
                if let Some(app) = entity_delete.upgrade() {
                    app.update(cx, |this, cx| this.delete_file_tree_entry(path, is_dir, cx));
                }
            });
        let scroll_handle = self.file_tree_scrolls.entry(tab_id).or_default().clone();
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div().flex_1().min_h_0().child(
                    console_ui::FileTreeView::new(
                        tree,
                        expanded,
                        self.file_tree_selected_path.clone(),
                        String::new(),
                        on_toggle_folder,
                        self.git_badges.clone(),
                        on_select_file,
                    )
                    .on_open_browser(Some(on_open_browser))
                    .on_download(Some(on_download))
                    .on_delete(Some(on_delete))
                    .loading(self.file_tree_loading)
                    .reveal_path(reveal_path)
                    .track_scroll(scroll_handle),
                ),
            )
            .into_any_element()
    }

    /// Changes review tab: every file the working tree or the chosen commit
    /// changed, stacked with per-file mark-as-reviewed state.
    fn render_changes_review_tab(
        &mut self,
        session_id: String,
        server_id: Option<String>,
        commit: Option<String>,
        tab_id: String,
        pane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        self.ensure_workspace_pane_state(pane_id, window, cx);
        // A tab restored from an older layout carries no server, so recover it
        // from the chat — the same lookup the tab was created with.
        let server_id = server_id.or_else(|| self.changes_review_server_id(&session_id));

        // The pane's transcript knows which checkout the chat it shows is on.
        // Resolving by session id alone searches every server's session list,
        // which is how a per-file diff used to load from the wrong checkout.
        let repo_path = self
            .transcript_for_pane(pane_id)
            .read(cx)
            .session_cwd()
            .or_else(|| self.session_cwd(&session_id, None, pane_id))
            .unwrap_or_default();

        // The checkout is identified by its server and its path: two servers can
        // serve the same path (a clone on each), and their history must not mix.
        let checkout_key = self.changes_review_checkout_key(server_id.as_deref(), &repo_path);

        // Rows are held per selection, so switching commit fetches that
        // commit's file list once and keeps it, while the working tree's rows
        // stay cached for switching back.
        let rows_key = ConsoleDesktopApp::changes_review_rows_key(&tab_id, commit.as_deref());
        if commit.is_some() {
            // A commit is fixed: fetch it once, then leave it alone.
            if !self.changes_review_data.contains_key(&rows_key) {
                self.changes_review_data
                    .insert(rows_key.clone(), Rc::from([]));
                self.changes_review_rows_loading.insert(rows_key.clone());
                self.fetch_changes_review_data(
                    &tab_id,
                    server_id.as_deref(),
                    repo_path.clone(),
                    commit.clone(),
                    cx,
                );
            }
        } else {
            // The working tree changes under the reader, so it is watched
            // rather than snapshotted: the same single fetch, then the stream.
            self.watch_changes_review_status(server_id.as_deref(), repo_path.clone(), cx);
            let files = self.changes_review_files(server_id.as_deref(), &repo_path, None);
            self.changes_review_data.insert(
                rows_key.clone(),
                Rc::from(console_core::types::git_change_rows(
                    &files,
                    Some(&repo_path),
                )),
            );
        }
        // History and its live head: shared by every tab reading this checkout.
        // The watcher is claimed on every render, not just the first: there is
        // one stream slot, so rendering another checkout's tab drops this one's,
        // and only a render can bring it back. Re-claiming costs nothing when
        // this checkout already holds the slot.
        // The query is part of the history key: a search is a different list
        // from the unfiltered history, with its own cursor. The live stream only
        // maintains the unfiltered head, so a search is fetched, not watched.
        let query = self.changes_review_query.clone();
        let history_key = Self::changes_review_history_key(&checkout_key, &query);
        if !repo_path.is_empty() {
            if query.is_empty() {
                if !self.changes_review_commits.contains_key(&history_key) {
                    self.fetch_changes_review_commits(
                        server_id.as_deref(),
                        repo_path.clone(),
                        String::new(),
                        cx,
                    );
                }
                self.ensure_changes_review_commit_watch(
                    server_id.as_deref(),
                    repo_path.clone(),
                    cx,
                );
            } else if !self.changes_review_commits.contains_key(&history_key) {
                self.fetch_changes_review_commits(
                    server_id.as_deref(),
                    repo_path.clone(),
                    query,
                    cx,
                );
            }
        }

        let base_rows = self
            .changes_review_data
            .get(&rows_key)
            .cloned()
            .unwrap_or_else(|| Rc::from([]));
        let changes_error = self.changes_review_errors.get(&checkout_key).cloned();
        let rows_loading = if commit.is_some() {
            self.changes_review_rows_loading.contains(&rows_key)
        } else {
            !repo_path.is_empty()
                && changes_error.is_none()
                && !self.changes_review_status.contains_key(&checkout_key)
        };
        let expanded = self
            .changes_review_expanded
            .get(&tab_id)
            .cloned()
            .unwrap_or_default();
        // An expanded row whose patch is no longer cached asks again. That is how
        // a refreshed file list reaches rows that are already open, instead of
        // leaving the patch they were opened against on screen until the tab is
        // closed. On the first render of a tab this is what loads the patches
        // restored from the saved layout, too.
        for path in expanded.iter() {
            let key =
                ConsoleDesktopApp::changes_review_diff_lookup(&tab_id, commit.as_deref(), path);
            if !self.changes_review_diffs.contains_key(&key)
                && !self.changes_review_diff_errors.contains(&key)
                && !self.changes_review_diff_loading.contains(&key)
            {
                self.fetch_changes_review_diff(
                    &tab_id,
                    server_id.as_deref(),
                    repo_path.clone(),
                    commit.clone(),
                    path.clone(),
                    cx,
                );
            }
        }
        let expanded_for_sigs = expanded.clone();
        let commits = self
            .changes_review_commits
            .get(&history_key)
            .cloned()
            .unwrap_or_else(|| Rc::from([]));

        let entity = cx.entity().downgrade();
        let tab_id_for_collapse = tab_id.clone();
        let pane_id_for_review = pane_id.to_string();
        let on_toggle_collapsed: Rc<dyn Fn(String, &mut Window, &mut gpui::App)> = {
            let entity = entity.clone();
            let tab_id = tab_id_for_collapse;
            let repo_path = repo_path.clone();
            let commit = commit.clone();
            let server_id = server_id.clone();
            Rc::new(
                move |path: String, _window: &mut Window, cx: &mut gpui::App| {
                    let Some(app) = entity.upgrade() else {
                        return;
                    };
                    app.update(cx, |this, cx| {
                        // Expanding is the first moment the patch is known to be
                        // wanted, so that is when it is fetched.
                        let expanding = !this
                            .changes_review_expanded
                            .get(&tab_id)
                            .is_some_and(|set| set.contains(&path));
                        if expanding && !repo_path.is_empty() {
                            this.fetch_changes_review_diff(
                                &tab_id,
                                server_id.as_deref(),
                                repo_path.clone(),
                                commit.clone(),
                                path.clone(),
                                cx,
                            );
                        }
                        this.toggle_changes_review_expanded(&tab_id, &path, cx);
                    });
                },
            )
        };
        let on_comment_target: console_ui::viewer::review_tab::ReviewCommentTargetHandler = {
            let comment_tx = self.file_comment_tx.clone();
            Rc::new(move |path: String, target: editor_ui::DiffCommentTarget| {
                let request = crate::state::types::FileCommentRequest {
                    path,
                    start_line: target.start_line,
                    end_line: target.end_line,
                    old_side: target.side == editor_ui::DiffSide::Old,
                };
                let _ = comment_tx.send(request);
            })
        };
        let sync_comments: console_ui::viewer::review_tab::ReviewSyncCommentsHandler = {
            let entity = entity.clone();
            let pane_id = pane_id_for_review;
            Rc::new(
                move |path: String,
                      view: &gpui::Entity<editor_ui::DiffView>,
                      commentable_lines: &std::collections::HashSet<(bool, u32)>,
                      window: &mut Window,
                      cx: &mut gpui::App| {
                    let Some(app) = entity.upgrade() else {
                        return 0;
                    };
                    app.update(cx, |this, cx| {
                        this.sync_diff_comments(
                            &pane_id,
                            &path,
                            view,
                            Some(commentable_lines),
                            window,
                            cx,
                        )
                    })
                },
            )
        };
        // Picking a commit updates this tab in place: the commit is a filter the
        // tab holds, not something that opens another tab.
        let on_pick_commit: console_ui::viewer::review_tab::ReviewPickCommitHandler = {
            let entity = entity.clone();
            let session_id = session_id;
            Rc::new(
                move |sha: Option<String>, _window: &mut Window, cx: &mut gpui::App| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.set_changes_review_commit(session_id.clone(), sha, cx);
                        });
                    }
                },
            )
        };
        // Scrolling to the end of the loaded history asks for the next page.
        let on_load_more: console_ui::viewer::review_tab::ReviewLoadMoreHandler = {
            let entity = entity;
            let repo_path = repo_path.clone();
            let server_id = server_id.clone();
            let checkout_key = checkout_key.clone();
            Rc::new(move |cx: &mut gpui::App| {
                if let Some(app) = entity.upgrade() {
                    let repo_path = repo_path.clone();
                    let server_id = server_id.clone();
                    let checkout_key = checkout_key.clone();
                    app.update(cx, |this, cx| {
                        // The query comes from state, not from the scroll that
                        // asked: the list on screen belongs to whatever query
                        // was applied when its rows were fetched.
                        let query = this.changes_review_query.clone();
                        // Read the end-of-history flag now rather than
                        // capturing it. The last page is what discovers the
                        // end, so a captured "true" would ask forever.
                        let more = this
                            .changes_review_more
                            .get(&Self::changes_review_history_key(&checkout_key, &query))
                            .map(|(_, more)| *more)
                            .unwrap_or(false);
                        if !more {
                            return;
                        }
                        this.fetch_more_changes_review_commits(
                            server_id.as_deref(),
                            repo_path.clone(),
                            query,
                            cx,
                        );
                    });
                }
            })
        };

        // Rows carry the file list only; a patch is attached once expanded and
        // fetched, and an in-flight row stays patchless so it renders its
        // skeleton (an expanded row with no patch) under its header.
        let rows: Rc<[console_core::types::ChangesRow]> = if self.changes_review_diffs.is_empty()
            && self.changes_review_diff_errors.is_empty()
            && self.changes_review_diff_loading.is_empty()
        {
            base_rows
        } else {
            base_rows
                .iter()
                .map(|row| {
                    let mut row = row.clone();
                    let key = ConsoleDesktopApp::changes_review_diff_lookup(
                        &tab_id,
                        commit.as_deref(),
                        &row.path,
                    );
                    row.parsed_diff = self.changes_review_diffs.get(&key).cloned();
                    row.diff_failed = self.changes_review_diff_errors.contains(&key);
                    row
                })
                .collect::<Vec<_>>()
                .into()
        };

        let count = rows.len();
        let row_sigs: Vec<u64> = {
            use std::hash::{Hash, Hasher};
            let target_session = self.comment_target_session_key(pane_id);
            let comments = self
                .workspace_pane_states
                .get(pane_id)
                .map(|p| p.file_comments.as_slice())
                .unwrap_or(&[]);
            rows.iter()
                .map(|row| {
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    expanded_for_sigs.contains(&row.path).hash(&mut hasher);
                    for c in comments.iter().filter(|c| c.path == row.path) {
                        c.id.hash(&mut hasher);
                        (c.state as u8).hash(&mut hasher);
                        c.is_staged_for(&target_session).hash(&mut hasher);
                        c.text.hash(&mut hasher);
                        c.start_line.hash(&mut hasher);
                        c.end_line.hash(&mut hasher);
                        c.old_side.hash(&mut hasher);
                        (!c.input.read(cx).content().trim().is_empty()).hash(&mut hasher);
                    }
                    hasher.finish()
                })
                .collect()
        };
        // Keyed by selection as well: the commit is a filter on one tab, so the
        // cached rows and list state must not be reused across a switch.
        let selection_suffix = commit.as_deref().unwrap_or("worktree");
        let list_key = format!("changes-review:{tab_id}:{selection_suffix}");
        let list_state = self.viewer_list_states.entry(list_key).or_insert_with(|| {
            gpui::ListState::new(count, gpui::ListAlignment::Top, gpui::px(120.0))
        });
        let prev_sigs_state = window.use_keyed_state(
            gpui::ElementId::Name(
                format!("changes-review-sigs:{tab_id}:{selection_suffix}").into(),
            ),
            cx,
            |_, _| Vec::<u64>::new(),
        );
        if list_state.item_count() != count {
            list_state.reset(count);
        } else {
            let prev_sigs = prev_sigs_state.read(cx);
            if prev_sigs.len() == row_sigs.len() {
                for (ix, (prev, next)) in prev_sigs.iter().zip(row_sigs.iter()).enumerate() {
                    if prev != next {
                        list_state.splice(ix..ix + 1, 1);
                    }
                }
            }
        }
        if *prev_sigs_state.read(cx) != row_sigs {
            prev_sigs_state.update(cx, |slot, _| *slot = row_sigs);
        }
        let list_state = list_state.clone();

        let selected_commit = commit
            .as_ref()
            .and_then(|sha| commits.iter().find(|c| &c.sha == sha));
        let commit_label = match &commit {
            None => "Working tree".to_string(),
            Some(sha) => selected_commit
                .map(|c| c.subject.clone())
                .unwrap_or_else(|| sha.chars().take(7).collect()),
        };
        // When it was committed, next to the chip. The working tree has no
        // single time, so it gets none rather than a misleading "now".
        let commit_time = selected_commit.map(|c| {
            format!(
                "{} · {}",
                console_ui::utils::format_commit_time_ago(&c.date),
                c.author
            )
        });
        let search_input = self.changes_review_search.clone();
        let menu = self.changes_review_menu.clone();
        // The picker's rows are virtualised, so the scroll position has to
        // outlive the per-frame rebuild. The row list is also what reports
        // scroll position, so the paging listener is installed on it here —
        // once per checkout, the first time its list is created.
        let commit_list_new = !self.changes_review_commit_list.contains_key(&checkout_key);
        let commit_list_state = self
            .changes_review_commit_list
            .entry(checkout_key)
            .or_insert_with(|| gpui::ListState::new(0, gpui::ListAlignment::Top, px(0.0)))
            .clone();

        // Loading follows the list actually on screen: a search is being
        // fetched if its key is absent. Whether there is more to page in is not
        // read here at all — the scroll handler asks that when it fires.
        //
        // No checkout means no fetch was ever started — a chat that has not
        // reported a cwd yet — so the spinner would never end. Claiming to be
        // loading something we never asked for is what left the picker stuck.
        let loading =
            !repo_path.is_empty() && !self.changes_review_commits.contains_key(&history_key);

        let tab = console_ui::ReviewTab::new(
            rows,
            commit,
            commit_label,
            commit_time,
            commits,
            search_input,
            menu,
            loading,
            expanded,
            on_toggle_collapsed,
            on_comment_target,
            sync_comments,
            on_pick_commit,
        )
        .list_state(list_state)
        .commit_list_state(commit_list_state)
        .empty_message(changes_error)
        .rows_loading(rows_loading);
        // The scroll listener is installed on the row list itself, and only
        // when that list is new: it cannot be replaced from a render, and
        // re-registering every frame would drop the handler that is mid-scroll.
        if commit_list_new {
            tab.load_more(on_load_more);
        }
        tab.into_any_element()
    }

    /// The chat tab: transcript, status pills, banners, and the docked
    /// composer + workspace footer. All state derivation lives in
    /// `state::workspace_snapshot` (`ConsoleDesktopApp::pane_chat_snapshot`);
    /// this maps the snapshot to elements and wires the element callbacks.
    fn render_chat_tab(
        &mut self,
        pane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        self.ensure_workspace_pane_state(pane_id, window, cx);
        let pane_transcript = self.transcript_for_pane(pane_id);

        let theme = Theme::current(cx);
        let entity = cx.entity().downgrade();
        let pills_scroll = self.pills_scroll_for_pane(pane_id);
        // One pass over app state for everything the chat chrome needs.
        let snapshot = self.pane_chat_snapshot(pane_id);
        // Popovers for pills that just vanished cannot close themselves.
        self.gc_pane_pill_menus(pane_id, &snapshot, window, cx);
        // Chip rows older than the TTL recheck here: the bus is the fast
        // path, this is the floor under a missed event.
        if let Some(session_id) = snapshot.session_id.as_deref() {
            self.refresh_stale_session_pull_requests(session_id, cx);
            self.refresh_stale_agent_browser_tabs(session_id, cx);
        }

        let pane_session_id = snapshot.session_id.clone();
        let selected_sid = pane_session_id.clone();
        // The pill only opens the review, so it steps aside while that review
        // is already on screen.
        let changes_on_screen = pane_session_id.as_deref().is_some_and(|session_id| {
            console_ui::workspace::ops::changes_review_visible(&self.workspace_root, session_id)
        });
        // The pill describes whatever this chat's Changes view is showing —
        // the working tree, or the commit that was picked — not what the agent
        // recorded against the session. One selection, one set of numbers: the
        // same file list the review tab reads, so the two cannot disagree.
        let changes_selection = pane_session_id
            .as_deref()
            .and_then(|session_id| self.changes_review_selected_commit(session_id));
        let changes_summary = (!changes_on_screen)
            .then(|| {
                pane_session_id.as_ref().map(|session_id| {
                    let server_id = self.changes_review_server_id(session_id);
                    let repo_path = pane_transcript
                        .read(cx)
                        .session_cwd()
                        .or_else(|| self.session_cwd(session_id, None, pane_id))
                        .unwrap_or_default();
                    (server_id, repo_path)
                })
            })
            .flatten()
            .filter(|(_, repo_path)| !repo_path.is_empty())
            .map(|(server_id, repo_path)| {
                // A commit's list is fixed, so it is fetched once and cached.
                // The working tree is watched instead, below.
                if let Some(sha) = changes_selection.clone() {
                    self.ensure_changes_review_commit_files(
                        server_id.as_deref(),
                        repo_path.clone(),
                        sha,
                        cx,
                    );
                } else {
                    self.watch_changes_review_status(server_id.as_deref(), repo_path.clone(), cx);
                }
                let files = self.changes_review_files(
                    server_id.as_deref(),
                    &repo_path,
                    changes_selection.as_deref(),
                );
                changes_summary_of(&files)
            })
            // Nothing countable in what is selected: no pill at all, rather
            // than an empty ring with no numbers beside it.
            .filter(|summary| summary.is_drawable());
        let on_open_changes: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>> =
            pane_session_id.as_ref().map(|session_id| {
                let entity = entity.clone();
                let session_id = session_id.clone();
                let handler: Rc<dyn Fn(&mut Window, &mut App) + 'static> =
                    Rc::new(move |_window, cx| {
                        if let Some(app) = entity.upgrade() {
                            app.update(cx, |this, cx| {
                                this.open_changes_review_tab(session_id.clone(), cx);
                            });
                        }
                    });
                handler
            });

        let subagents_pill = (!snapshot.subagents.is_empty()).then(|| {
            let pane_session_id = pane_session_id.clone();
            let entity = entity.clone();
            let on_stop: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> =
                Rc::new(move |subagent_id, _window, cx| {
                    if let (Some(app), Some(sid)) = (entity.upgrade(), pane_session_id.clone()) {
                        app.update(cx, |this, cx| this.stop_subagent(sid, &subagent_id, cx));
                    }
                });
            SubagentsPill {
                running: snapshot.subagents_running,
                menu: self.pane_subagents_menu(pane_id),
                items: snapshot.subagents.clone(),
                on_stop,
            }
        });
        let shells_pill = (!snapshot.shells.is_empty()).then(|| {
            let pane_session_id = pane_session_id.clone();
            let entity = entity.clone();
            let on_stop: Rc<dyn Fn(String, &mut Window, &mut App) + 'static> =
                Rc::new(move |work_id, _window, cx| {
                    if let (Some(app), Some(sid)) = (entity.upgrade(), pane_session_id.clone()) {
                        app.update(cx, |this, cx| this.stop_shell(sid, work_id, cx));
                    }
                });
            ShellsPill {
                menu: self.pane_shells_menu(pane_id),
                shells: snapshot
                    .shells
                    .iter()
                    .map(|work| ShellEntry {
                        id: work.id.clone(),
                        command: work.shell_command(),
                    })
                    .collect(),
                on_stop,
            }
        });
        // Saved prompts and generated follow-ups share one chip row. Chips
        // yield to queued prompts, which the user has already committed.
        let chip_items = {
            let mut seen = std::collections::HashSet::new();
            let saved = pane_session_id
                .as_deref()
                .map(|sid| self.saved_prompts_for_session(sid))
                .unwrap_or_default()
                .into_iter()
                .map(|prompt| SuggestionItem {
                    label: prompt.name,
                    prompt: prompt.content,
                });
            saved
                .chain(snapshot.suggestions.iter().map(|text| SuggestionItem {
                    label: text.clone(),
                    prompt: text.clone(),
                }))
                .filter(|item| seen.insert(item.prompt.clone()))
                .collect::<Vec<_>>()
        };
        // Chips vanish while the model is streaming, matching mobile.
        let suggestions_pill = (!chip_items.is_empty()
            && snapshot.queued_prompts.is_empty()
            && !self.is_active_session_running_for_pane(&pane_id))
        .then(|| {
            let entity_pick = entity.clone();
            let pane_for_pick = pane_id.to_owned();
            SuggestionsPill {
                items: chip_items.clone(),
                on_pick: Rc::new(move |prompt, _window, cx| {
                    if let Some(app) = entity_pick.upgrade() {
                        let pid = pane_for_pick.clone();
                        app.update(cx, |this, cx| {
                            this.send_suggestion_for_pane(&pid, prompt, cx);
                        });
                    }
                }),
                on_edit: {
                    let entity_edit = entity.clone();
                    let pane_for_edit = pane_id.to_owned();
                    Rc::new(move |prompt, window, cx| {
                        if let Some(app) = entity_edit.upgrade() {
                            let pid = pane_for_edit.clone();
                            app.update(cx, |this, cx| {
                                this.edit_suggestion_for_pane(&pid, prompt, window, cx);
                            });
                        }
                    })
                },
            }
        });
        let automations_pill = (!snapshot.automations.is_empty() || !snapshot.webhooks.is_empty())
            .then(|| {
                let entity_pause = entity.clone();
                let entity_resume = entity.clone();
                let entity_del_auto = entity.clone();
                let entity_del_hook = entity.clone();
                AutomationsPill {
                    menu: self.pane_automations_menu(pane_id),
                    automations: snapshot.automations.clone(),
                    webhooks: snapshot.webhooks.clone(),
                    on_pause: Rc::new(move |id, _window, cx| {
                        if let Some(app) = entity_pause.upgrade() {
                            app.update(cx, |this, cx| this.pause_automation(id, cx));
                        }
                    }),
                    on_resume: Rc::new(move |id, _window, cx| {
                        if let Some(app) = entity_resume.upgrade() {
                            app.update(cx, |this, cx| this.resume_automation(id, cx));
                        }
                    }),
                    on_delete_automation: Rc::new(move |id, _window, cx| {
                        if let Some(app) = entity_del_auto.upgrade() {
                            app.update(cx, |this, cx| this.delete_automation(id, cx));
                        }
                    }),
                    on_delete_webhook: Rc::new(move |id, _window, cx| {
                        if let Some(app) = entity_del_hook.upgrade() {
                            app.update(cx, |this, cx| this.delete_webhook(id, cx));
                        }
                    }),
                }
            });
        let root = &self.workspace_root;
        let pull_request_chips: Vec<PullRequestChip> = snapshot
            .pull_requests
            .iter()
            .filter(|pr| {
                !console_ui::workspace::ops::pull_request_visible(
                    root, &pr.owner, &pr.repo, pr.number,
                )
            })
            .map(|pr| {
                let entity_pr = entity.clone();
                let session_id = pane_session_id.clone().unwrap_or_default();
                let owner = pr.owner.clone();
                let repo = pr.repo.clone();
                let number = pr.number;
                PullRequestChip {
                    owner: owner.clone(),
                    repo: repo.clone(),
                    number,
                    state: pr.state.clone(),
                    title: pr.title.clone(),
                    is_draft: pr.is_draft,
                    on_click: Some(Rc::new(move |_window, cx| {
                        if let Some(app) = entity_pr.upgrade() {
                            app.update(cx, |this, cx| {
                                this.open_linked_pull_request(
                                    &session_id,
                                    owner.clone(),
                                    repo.clone(),
                                    number,
                                    cx,
                                );
                            });
                        }
                    })),
                }
            })
            .collect();
        // Built first: it can open the card that makes the pill redundant.
        let browser_preview = pane_session_id
            .as_deref()
            .and_then(|session_id| self.agent_browser_preview(session_id, cx));
        let watch_live_pill = pane_session_id.as_ref().and_then(|session_id| {
            if self.agent_browser_on_screen(session_id, cx) {
                return None;
            }
            let tabs = self.agent_browser_tabs.get(session_id)?;
            if tabs.is_empty() {
                return None;
            }
            let entity = entity.clone();
            let session_id = session_id.clone();
            Some(Rc::new(move |_window: &mut Window, cx: &mut App| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.watch_agent_browser(&session_id, cx);
                    });
                }
            })
                as Rc<dyn Fn(&mut Window, &mut App) + 'static>)
        });
        let pills_key = format!("composer-pills-{pane_id}");
        let composer_pills_row = composer_pills(
            &pills_key,
            watch_live_pill,
            subagents_pill,
            shells_pill,
            automations_pill,
            &pull_request_chips,
            changes_summary.zip(on_open_changes),
            suggestions_pill,
            &pills_scroll,
            theme,
            window,
            cx,
        );

        // Built before the composer's `.when` closure so the closure only
        // captures the finished element, not `&mut self`.
        let pane_composer_element = self.pane_composer_view(pane_id, window, cx);
        let move_stripe = selected_sid
            .as_deref()
            .and_then(|session_id| self.chat_move_stripe(session_id, cx));
        // A chat that moved takes no prompts. Text already typed stays in view,
        // so it can still be copied.
        let locked = move_stripe.is_some()
            && self
                .composer_for_pane(pane_id)
                .read(cx)
                .content()
                .trim()
                .is_empty();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(theme.chat_canvas)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    // Clicking an image in a message opens the app's
                    // image preview modal with its data URI. The handler is wired
                    // once during app initialization, not mutated from this
                    // render path.
                    .child(pane_transcript)
                    // Before the pills, so their popovers open over it.
                    .when_some(browser_preview, |el, preview| {
                        el.child(gpui::deferred(preview))
                    })
                    // Status pills float over the transcript's bottom edge rather
                    // than occupying a band of their own; the transcript keeps a
                    // matching bottom inset so the last row can scroll clear.
                    // Deferred so they paint on gpui-fast's overlay surface, above an
                    // expanded inline webview instead of under it.
                    .when_some(composer_pills_row, |el, pills| {
                        el.child(gpui::deferred(pills))
                    }),
            )
            .when_some(
                snapshot
                    .error
                    .as_ref()
                    .map(|error| (error.message.clone(), error.persistent)),
                |el, error| {
                    let (error, error_persistent) = error;
                    let entity = entity.clone();
                    let error_pane_id = pane_id.to_owned();
                    el.child(error_banner(
                        error,
                        theme,
                        self.error_selection.clone(),
                        Some(Rc::new(move |cx| {
                            if let Some(app) = entity.upgrade() {
                                app.update(cx, |this, cx| {
                                    this.clear_error_for_pane(&error_pane_id, cx)
                                });
                            }
                        })),
                        // Retry/Discard only make sense on a persistent error
                        // (the failed box or worktree launch), not on every
                        // transient one.
                        if error_persistent {
                            Self::provisioned_launch_actions(
                                pane_session_id.clone(),
                                snapshot.launch_kind.as_deref() == Some("box"),
                                cx,
                            )
                        } else {
                            Vec::new()
                        },
                        cx,
                    ))
                },
            )
            .when(
                snapshot.launch_state.as_deref() == Some("provisioning"),
                |el| {
                    // The server is provisioning this brand-new chat's folder;
                    // the prompt auto-runs the moment it exists.
                    let label = if snapshot.launch_kind.as_deref() == Some("box") {
                        "Creating box…"
                    } else {
                        "Creating worktree…"
                    };
                    el.child(centered_stripe(
                        div()
                            .w_full()
                            .max_w(px(768.0))
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(6.0))
                            .bg(theme.composer)
                            .border_1()
                            .border_color(theme.border)
                            .text_size(px(11.5))
                            .text_color(theme.text_secondary)
                            .child(label),
                        6.0,
                    ))
                },
            )
            .when_some(snapshot.notice.clone(), |el, notice| {
                el.child(notice_banner(notice, theme))
            })
            .when(!snapshot.queued_prompts.is_empty(), |el| {
                let theme = Theme::current(cx);
                el.child(queued_prompts_stack(
                    snapshot.queued_prompts.clone(),
                    Some(Self::queued_prompt_action(
                        pane_id.to_owned(),
                        ConsoleDesktopApp::edit_queued_prompt_for_pane,
                        cx,
                    )),
                    Some(Self::queued_prompt_action(
                        pane_id.to_owned(),
                        ConsoleDesktopApp::delete_queued_prompt_for_pane,
                        cx,
                    )),
                    Some(Self::queued_prompt_action(
                        pane_id.to_owned(),
                        ConsoleDesktopApp::steer_queued_prompt_for_pane,
                        cx,
                    )),
                    theme,
                ))
            })
            .when_some(snapshot.pending_question.clone(), |el, question| {
                let card = self.build_question_card(pane_id, question, selected_sid.clone(), cx);
                el.child(centered_stripe(card, 8.0))
            })
            .children(move_stripe)
            .when(selected_sid.is_some() && !locked, |el| {
                el.child({
                    let footer = self.build_workspace_footer(pane_id, &snapshot, cx);
                    div()
                        .relative()
                        .w_full()
                        .bg(theme.chat_canvas)
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(pane_composer_element)
                        .child(footer)
                })
            })
            .into_any_element()
    }
    /// The docked workspace footer: project/branch pickers, usage meter, and
    /// its eight callbacks. Owns every read it needs, so `render_chat_tab`
    /// stays element assembly.
    fn build_workspace_footer(
        &mut self,
        pane_id: &str,
        snapshot: &PaneChatSnapshot,
        cx: &mut Context<Self>,
    ) -> WorkspaceFooter {
        let entity = cx.entity().downgrade();
        let pane_workspace_key = self.pane_real_project_id(pane_id);
        let pane_branches = self.pane_branches(pane_id);
        let pane_branch_loaded = self.pane_branch_loaded(pane_id);
        let pane_is_git_repository = self.pane_is_git_repository(pane_id);
        let pane_branch_pending = self.pane_branch_pending(pane_id);
        let pane_project_menu = self.pane_project_menu(pane_id);
        let pane_branch_menu = self.pane_branch_menu(pane_id);
        let pane_usage_menu = self.pane_usage_menu(pane_id);
        let project_pane_id = pane_id.to_owned();
        let clear_project_pane_id = pane_id.to_owned();
        let branch_pane_id = pane_id.to_owned();
        let new_worktree_pane_id = pane_id.to_owned();

        WorkspaceFooter::new(
            self.projects_of_pane_server(pane_id),
            pane_workspace_key,
            pane_branches,
            pane_branch_loaded,
            pane_is_git_repository,
            pane_branch_pending,
            pane_project_menu,
            pane_branch_menu,
            pane_usage_menu,
            snapshot.usage_report.clone(),
            snapshot.usage_loading,
            snapshot.context_snapshot.clone(),
            {
                let entity = entity.clone();
                move |id: String, _w, cx| {
                    if let Some(app) = entity.upgrade() {
                        let pane_id = project_pane_id.clone();
                        app.update(cx, |this, cx| this.select_project_for_pane(pane_id, id, cx));
                    }
                }
            },
            {
                let entity = entity.clone();
                move |window, cx| {
                    if let Some(app) = entity.upgrade() {
                        // Open the ⌘O directory browser palette — it
                        // works against remote backends, where the
                        // native dialog can't see the host filesystem.
                        app.update(cx, |this, cx| this.open_project_browse(window, cx));
                    }
                }
            },
            {
                let entity = entity.clone();
                move |_w, cx| {
                    if let Some(app) = entity.upgrade() {
                        let pane_id = clear_project_pane_id.clone();
                        app.update(cx, |this, cx| this.clear_project_for_pane(pane_id, cx));
                    }
                }
            },
            {
                let entity = entity.clone();
                move |repo: console_core::GithubRepo, _w, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| this.open_repo_task(repo, cx));
                    }
                }
            },
            {
                let entity = entity.clone();
                move |_w, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| this.refresh_github_repos(cx));
                    }
                }
            },
            {
                let entity = entity.clone();
                move |window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            // Not open_settings: it toggles, and
                            // closing settings the user already had
                            // open would be a surprise from a menu
                            // row.
                            this.open_settings_tab(
                                console_ui::settings::SettingsTab::Providers,
                                window,
                                cx,
                            );
                        });
                    }
                }
            },
            {
                let entity = entity.clone();
                move |name: String, _w, cx| {
                    if let Some(app) = entity.upgrade() {
                        let pane_id = branch_pane_id.clone();
                        app.update(cx, |this, cx| {
                            this.checkout_branch_for_pane(pane_id, name, cx)
                        });
                    }
                }
            },
            {
                let entity = entity;
                move |_w, cx| {
                    if let Some(app) = entity.upgrade() {
                        let pane_id = new_worktree_pane_id.clone();
                        app.update(cx, |this, cx| this.new_worktree_for_pane(pane_id, cx));
                    }
                }
            },
        )
        .project_locked(snapshot.session_has_messages)
        .github_section(
            self.github_repos.clone(),
            self.github_repos_loading,
            self.github_repos_error.clone(),
        )
        .repo_cloning(self.repo_task_cloning.clone())
    }

    /// The agent's pending question card, wired to the session that owns it
    /// (not whichever pane holds focus when an option is clicked).
    fn build_question_card(
        &mut self,
        pane_id: &str,
        question: console_core::types::agent::AskQuestionRequest,
        session_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> QuestionInteractionCard {
        let entity = cx.entity().downgrade();
        let question_input = self.question_input_for_pane(pane_id);
        let selected = self.question_selected_for_pane(pane_id);
        let is_multi = question.is_multi_select.unwrap_or(false);
        let is_approve_deny = !is_multi
            && question.options.as_ref().map(|o| o.len()).unwrap_or(0) == 2
            && question
                .options
                .as_ref()
                .unwrap()
                .iter()
                .any(|o| o.eq_ignore_ascii_case("approve") || o.eq_ignore_ascii_case("allow"))
            && question
                .options
                .as_ref()
                .unwrap()
                .iter()
                .any(|o| o.eq_ignore_ascii_case("deny") || o.eq_ignore_ascii_case("decline"));
        let placeholder = if is_approve_deny {
            "Optional: reason or feedback to stay in plan mode..."
        } else {
            "Type your answer..."
        };
        question_input.update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        let skippable = question.skippable != Some(false);
        let answer_sid = session_id.clone();
        let skip_sid = session_id.clone();
        let entity_for_answer = entity.clone();
        let entity_for_skip = entity.clone();
        let question_card =
            QuestionInteractionCard::new(question, true, false, move |answer, _window, cx| {
                let Some(sid) = answer_sid.clone() else {
                    return;
                };
                if let Some(app) = entity_for_answer.upgrade() {
                    app.update(cx, |this, cx| {
                        this.answer_pending_question_for_session(sid, answer, cx);
                    });
                }
            })
            .custom_input(question_input)
            .selected(selected);
        let question_card = if skippable {
            question_card.on_skip(move |_window, cx| {
                let Some(sid) = skip_sid.clone() else {
                    return;
                };
                if let Some(app) = entity_for_skip.upgrade() {
                    app.update(cx, |this, cx| {
                        this.skip_pending_question_for_session(sid, cx);
                    });
                }
            })
        } else {
            question_card
        };
        question_card.on_select(move |option, _window, cx| {
            let Some(sid) = session_id.clone() else {
                return;
            };
            if let Some(app) = entity.upgrade() {
                app.update(cx, |this, cx| {
                    if is_multi {
                        let mut sel = this.question_selected_for_session(&sid);
                        if !sel.insert(option.clone()) {
                            sel.remove(&option);
                        }
                        this.set_question_selected_for_session(&sid, sel);
                    } else {
                        let mut sel = std::collections::HashSet::new();
                        sel.insert(option);
                        this.set_question_selected_for_session(&sid, sel);
                    }
                    cx.notify();
                });
            }
        })
    }

    /// The Retry/Discard pair a persistent (failed box or worktree launch)
    /// banner carries; empty for transient errors.
    fn provisioned_launch_actions(
        session_id: Option<String>,
        box_launch: bool,
        cx: &Context<Self>,
    ) -> Vec<console_ui::common::BannerAction> {
        let session_id = session_id.unwrap_or_default();
        let entity = cx.entity().downgrade();
        let retry_entity = entity.clone();
        let retry_session = session_id.clone();
        let discard_entity = entity;
        let discard_session = session_id;
        vec![
            console_ui::common::BannerAction {
                label: "Retry".into(),
                on_click: Rc::new(move |cx: &mut App| {
                    if let Some(app) = retry_entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.retry_provisioned_launch(retry_session.clone(), box_launch, cx);
                        });
                    }
                }),
            },
            console_ui::common::BannerAction {
                label: "Discard".into(),
                on_click: Rc::new(move |cx: &mut App| {
                    if let Some(app) = discard_entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.discard_provisioned_launch(discard_session.clone(), cx);
                        });
                    }
                }),
            },
        ]
    }

    /// The upgrade-entity ceremony every queued-prompt callback shares; the
    /// three actions differ only in which state method they call.
    fn queued_prompt_action(
        pane_id: String,
        action: fn(&mut ConsoleDesktopApp, String, String, &mut Context<ConsoleDesktopApp>),
        cx: &Context<Self>,
    ) -> Rc<dyn Fn(String, &mut Window, &mut App) + 'static> {
        let entity = cx.entity().downgrade();
        Rc::new(move |prompt_id, _window, cx| {
            if let Some(app) = entity.upgrade() {
                let pid = pane_id.clone();
                app.update(cx, |this, cx| action(this, pid, prompt_id, cx));
            }
        })
    }

    fn pane_composer_view(
        &mut self,
        pane_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let pane_composer = self.composer_for_pane(pane_id);
        let pane_selected_model = self.effective_model_for_pane(pane_id);
        let pane_picker_tab = self.pane_picker_tab(pane_id);
        let pane_approval_mode = self.pane_approval_mode(pane_id);
        let pane_thinking_level = self.pane_thinking_level(pane_id);
        let pane_supported_thinking_levels = self.supported_thinking_levels_for_pane(pane_id);
        let pane_model_menu = self.pane_model_menu(pane_id);
        let pane_thinking_menu = self.pane_thinking_menu(pane_id);
        let pane_model_search = self.pane_model_search(pane_id);
        let pane_model_search_query = pane_model_search.read(cx).content().to_owned();
        let pane_session_id = self.active_session_for_pane(pane_id);
        let autocomplete =
            self.composer_autocomplete_for_pane(pane_id, pane_session_id.as_deref(), window, cx);
        let comments = self.composer_comments_for_pane(pane_id, cx);
        let annotations = self.composer_annotations_for_pane(pane_id, cx);
        let attachments = self.attachments_for_pane(pane_id);
        self.composer_for_pane(pane_id).update(cx, |input, _| {
            input.set_image_attachments(attachments.clone())
        });

        let entity = cx.entity().downgrade();
        let client = self.client_for_pane(pane_id);
        let catalog_server = self.catalog_server_for_pane(pane_id);
        let catalog = self.catalog(catalog_server.as_deref());
        let providers = catalog.offered.clone();
        let favorites = catalog.favorites.clone();
        let models_by_provider = catalog.models.clone();

        let model_dropdown = ModelDropdownMenu::new(
            providers,
            pane_selected_model.clone(),
            pane_picker_tab,
            favorites,
            models_by_provider,
            pane_model_search.clone(),
            pane_model_search_query,
            pane_model_menu.clone(),
            {
                let entity = entity.clone();
                let model_handle = pane_model_menu.clone();
                let pane_id = pane_id.to_string();
                move |prov: String, m_id: String, window, cx| {
                    model_handle.close(window, cx);
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            let model = SelectedModel {
                                provider: prov.clone(),
                                model_id: m_id.clone(),
                            };
                            this.set_pane_model(&pane_id, Some(model));
                            this.update_session_settings_for_pane(
                                pane_id.clone(),
                                UpdateSessionDto {
                                    title: None,
                                    cwd: None,
                                    project_id: None,
                                    model_id: Some(m_id.clone()),
                                    provider: Some(prov.clone()),
                                    approval_mode: None,
                                    thinking_level: None,
                                    pinned: None,
                                },
                                cx,
                            );
                            cx.notify();
                            this.focus_composer_for(&pane_id, window, cx);
                        });
                    }
                }
            },
            {
                let entity = entity.clone();
                let search = pane_model_search;
                let pane_id = pane_id.to_string();
                move |tab: PickerTab, _window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            if let PickerTab::Provider(ref name) = tab
                                && let Some(server_id) = this.catalog_server_for_pane(&pane_id)
                            {
                                this.load_models_for_provider(&server_id, name, cx);
                            }
                            this.set_pane_picker_tab(&pane_id, tab);
                            search.update(cx, |input, cx| input.clear(cx));
                            cx.notify();
                        });
                    }
                }
            },
            {
                let entity = entity.clone();
                let pane_id = pane_id.to_string();
                move |prov: String, mid: String, _window, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            let server_id = this.catalog_server_for_pane(&pane_id);
                            this.toggle_model_favorite(server_id, prov, mid, cx);
                        });
                    }
                }
            },
        );

        let composer = ComposerView::new(
            pane_composer,
            {
                let entity = entity.clone();
                let pane_id = pane_id.to_string();
                move |_w, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            let prompt = this
                                .composer_for_pane(&pane_id)
                                .read(cx)
                                .content()
                                .to_string();
                            let prompt = this.prompt_with_staged_comments(&pane_id, &prompt, cx);
                            if prompt.trim().is_empty() {
                                return;
                            }
                            let composer = this.composer_for_pane(&pane_id);
                            if composer.read(cx).has_pending_uploads() {
                                this.set_error(
                                    "Hold on — a file is still uploading. Send again once its chip finishes.",
                                    cx,
                                );
                                return;
                            }
                            let attachments = this.attachments_for_pane(&pane_id).to_vec();
                            let annotations = this.annotations_for_pane(&pane_id).to_vec();
                            let context_files = composer.read(cx).ready_mention_paths();
                            if this.is_active_session_running_for_pane(&pane_id) {
                                this.queue_prompt_for_pane(
                                    pane_id.clone(),
                                    prompt,
                                    attachments,
                                    annotations,
                                    context_files,
                                    cx,
                                );
                                return;
                            }
                            this.active_pane_id = Some(pane_id.clone());
                            this.selected_session_id = this.active_session_for_pane(&pane_id);
                            this.submit_prompt_with_context(
                                prompt,
                                attachments,
                                annotations,
                                context_files,
                                cx,
                            );
                        });
                    }
                }
            },
            {
                let client = client;
                let entity = entity.clone();
                let pane_id = pane_id.to_string();
                move |_w, cx| {
                    let client = client.clone();
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.active_pane_id = Some(pane_id.clone());
                            this.selected_session_id = this.active_session_for_pane(&pane_id);
                            if let Some(sid) = &this.selected_session_id {
                                let sid_clone = sid.clone();
                                this.set_session_running(&sid_clone, None);
                                let entity_for_error = entity.clone();
                                cx.spawn(async move |_entity, cx| {
                                    if let Err(error) = client.runs.abort(&sid_clone).await {
                                        let message =
                                            format!("Unable to stop the agent run: {error}");
                                        cx.update(|cx| {
                                            if let Some(app) = entity_for_error.upgrade() {
                                                app.update(cx, |this, cx| {
                                                    this.set_error_for_session(
                                                        &sid_clone, message, cx,
                                                    )
                                                });
                                            }
                                        });
                                    }
                                })
                                .detach();
                            }
                            cx.notify();
                        });
                    }
                }
            },
            {
                let entity = entity.clone();
                let pane_id = pane_id.to_string();
                move |_w, cx| {
                    if let Some(app) = entity.upgrade() {
                        app.update(cx, |this, cx| {
                            this.pick_files(&pane_id, cx);
                        });
                    }
                }
            },
        )
        .running(self.is_active_session_running_for_pane(pane_id))
        .has_queued_prompt(self.has_queued_prompt_for_pane(pane_id))
        .on_queue({
            let entity = entity.clone();
            let pane_id = pane_id.to_string();
            move |_w, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        let prompt = this
                            .composer_for_pane(&pane_id)
                            .read(cx)
                            .content()
                            .to_string();
                        let prompt = this.prompt_with_staged_comments(&pane_id, &prompt, cx);
                        if prompt.trim().is_empty() {
                            return;
                        }
                        let composer = this.composer_for_pane(&pane_id);
                        if composer.read(cx).has_pending_uploads() {
                            this.set_error(
                                "Hold on — a file is still uploading. Send again once its chip finishes.",
                                cx,
                            );
                            return;
                        }
                        let attachments = this.attachments_for_pane(&pane_id).to_vec();
                        let annotations = this.annotations_for_pane(&pane_id).to_vec();
                        let context_files = composer.read(cx).ready_mention_paths();
                        this.queue_prompt_for_pane(
                            pane_id.clone(),
                            prompt,
                            attachments,
                            annotations,
                            context_files,
                            cx,
                        );
                    });
                }
            }
        })
        .selected_model(pane_selected_model)
        .approval_mode(pane_approval_mode)
        .thinking_level(pane_thinking_level)
        .supported_thinking_levels(pane_supported_thinking_levels)
        .thinking_menu(pane_thinking_menu)
        .on_choose_thinking({
            let entity = entity.clone();
            let pane_id = pane_id.to_string();
            move |level, window, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.pane_thinking_menu(&pane_id).close(window, cx);
                        this.choose_thinking_level_for_pane(&pane_id, level, cx);
                        this.focus_composer_for(&pane_id, window, cx);
                    });
                }
            }
        })
        .model_dropdown(model_dropdown, pane_model_menu)
        .autocomplete(autocomplete)
        .on_autocomplete_next({
            let entity = entity.clone();
            let pane_id = pane_id.to_string();
            move |_window, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.move_autocomplete_for_pane(&pane_id, true, cx);
                    });
                }
            }
        })
        .on_autocomplete_previous({
            let entity = entity.clone();
            let pane_id = pane_id.to_string();
            move |_window, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.move_autocomplete_for_pane(&pane_id, false, cx);
                    });
                }
            }
        })
        .on_autocomplete_confirm({
            let entity = entity.clone();
            let pane_id = pane_id.to_string();
            move |_window, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.accept_highlighted_autocomplete_for_pane(&pane_id, cx);
                    });
                }
            }
        })
        .on_autocomplete_dismiss({
            let entity = entity.clone();
            let pane_id = pane_id.to_string();
            move |_window, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.dismiss_autocomplete_for_pane(&pane_id, cx);
                    });
                }
            }
        })
        .attachments(attachments.clone())
        .comments(comments)
        .annotations(annotations)
        .mic_enabled(self.stt_enabled(cx))
        .mic_recording(self.stt_recorder.is_some())
        .mic_transcribing(self.stt_transcribing)
        .mic_elapsed_secs(self.stt_recording_secs)
        .mic_levels(self.stt_waveform.clone())
        .mic_error(self.stt_mic_error.clone())
        .on_mic_click({
            let entity = entity.clone();
            let pane_id = pane_id.to_string();
            move |_w, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.toggle_stt_recording(pane_id.clone(), cx);
                    });
                }
            }
        })
        .on_mic_cancel({
            let entity = entity.clone();
            move |_w, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.cancel_speech_recording(cx);
                    });
                }
            }
        })
        .on_mic_error_dismiss({
            let entity = entity.clone();
            move |_w, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.clear_mic_error(cx);
                    });
                }
            }
        })
        .on_remove_attachment({
            let entity = entity.clone();
            let pane_id = pane_id.to_string();
            move |index, _w, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.remove_attachment(&pane_id, index, cx);
                    });
                }
            }
        })
        .on_remove_annotation({
            let entity = entity.clone();
            let pane_id = pane_id.to_string();
            move |index, _w, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.remove_annotation(&pane_id, index, cx);
                    });
                }
            }
        })
        .on_preview_attachment({
            let entity = entity.clone();
            let pane_id = pane_id.to_string();
            move |index, _w, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.preview_attachment(&pane_id, index, cx);
                    });
                }
            }
        })
        .on_drop_files({
            let entity = entity;
            let pane_id = pane_id.to_string();
            move |paths, window, cx| {
                if let Some(app) = entity.upgrade() {
                    app.update(cx, |this, cx| {
                        this.stage_dropped_files(&pane_id, paths, window, cx);
                    });
                }
            }
        });

        composer.into_any_element()
    }

    /// Bring the pane's active chat to the front after a file-tab send so the
    /// streamed answer is visible. A brand-new session is opened by the run
    /// path itself.
    pub(crate) fn reveal_chat_for_pane(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let Some(session_id) = self.active_session_for_pane(pane_id) else {
            return;
        };
        let title = self
            .sessions_iter()
            .find(|session| session.id == session_id)
            .map(|session| session.display_title().to_string())
            .unwrap_or_else(|| "Chat".to_string());
        self.open_chat_tab_in_pane(pane_id, session_id, title, cx);
        cx.notify();
    }
}
