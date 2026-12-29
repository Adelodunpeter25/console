//! Finder-style folder chooser for a path on the SERVER's filesystem.
//!
//! Deliberately NOT a native OS panel. The backend is often a remote host (a
//! tunnel to a Linux box), and a macOS panel browses the Mac — so every path it
//! offers is one the server cannot use. This lists the backend's real
//! directories through `/api/fs/browse`, which runs server-side.
//!
//! Deliberately folders only: this picks a directory, so files are dropped
//! from the listing rather than shown disabled.
//!
//! Presented as its OWN window rather than an in-window overlay, for two
//! reasons that both cost us time before:
//!   - an overlay built inline during render is rebuilt every frame, so its
//!     open state never sticks and it simply never appears;
//!   - the New Project dialog is itself a separate window, and an overlay
//!     belonging to one window can surface behind another. A plain window
//!     opens in front by construction.
//!
//! **single click** highlights a row, **double click** (or its chevron) opens
//! it. Dot folders stay out of the list until the filter starts with a dot.

use console_core::{ConsoleClient, FsTreeEntry};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, Render, StatefulInteractiveElement,
    Styled, Subscription, Window, div, px,
};
use std::rc::Rc;

use crate::input::{ComposerEvent, ComposerInput};
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

pub struct FileBrowser {
    client: ConsoleClient,
    /// Directory currently listed. None before the first response lands, at
    /// which point it is the server's home directory.
    current_path: Option<String>,
    parent_path: Option<String>,
    /// Folders only — files are dropped in `open`.
    entries: Vec<FsTreeEntry>,
    selected: Option<String>,
    history: Vec<String>,
    loading: bool,
    /// The listing that failed, so "Try again" asks for the same folder.
    failed: Option<(Option<String>, String)>,
    filter_input: Entity<ComposerInput>,
    folder_input: Entity<ComposerInput>,
    naming: bool,
    create_error: Option<String>,
    on_choose: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
    on_cancel: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl FileBrowser {
    pub fn new(
        client: ConsoleClient,
        on_choose: Rc<dyn Fn(String, &mut Window, &mut App) + 'static>,
        on_cancel: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter_input = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Filter folders")
        });
        let folder_input = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .placeholder("Folder name, then Enter")
        });
        let subscriptions = vec![
            cx.subscribe(&filter_input, |this, _, event: &ComposerEvent, cx| {
                if matches!(event, ComposerEvent::Edited) {
                    this.selected = None;
                    cx.notify();
                }
            }),
            cx.subscribe(&folder_input, |this, _, event: &ComposerEvent, cx| {
                if matches!(event, ComposerEvent::Submit(..)) {
                    this.create_folder(cx);
                }
            }),
        ];
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        Self {
            client,
            current_path: None,
            parent_path: None,
            entries: Vec::new(),
            selected: None,
            history: Vec::new(),
            loading: false,
            failed: None,
            filter_input,
            folder_input,
            naming: false,
            create_error: None,
            on_choose,
            on_cancel,
            focus_handle,
            _subscriptions: subscriptions,
        }
    }

    /// List `path`, or the server's home directory when `None`.
    pub fn open(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        self.load(path, true, cx);
    }

    fn load(&mut self, path: Option<String>, remember: bool, cx: &mut Context<Self>) {
        self.loading = true;
        self.failed = None;
        self.naming = false;
        self.create_error = None;
        cx.notify();

        let client = self.client.clone();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let result = client.fs.browse(path.as_deref()).await;
            let Some(browser) = entity.upgrade() else {
                return;
            };
            cx.update(|cx| {
                browser.update(cx, |this, cx| {
                    this.loading = false;
                    match result {
                        Ok(listing) => {
                            if remember
                                && let Some(previous) = this.current_path.take()
                                && previous != listing.current_path
                            {
                                this.history.push(previous);
                            }
                            this.current_path = Some(listing.current_path);
                            this.parent_path = listing.parent_path;
                            this.entries = listing
                                .entries
                                .into_iter()
                                .filter(|entry| entry.is_dir)
                                .collect();
                            this.selected = None;
                            this.filter_input.update(cx, |input, cx| input.clear(cx));
                        }
                        Err(error) => this.failed = Some((path, error.to_string())),
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if let Some(previous) = self.history.pop() {
            self.load(Some(previous), false, cx);
        }
    }

    fn create_folder(&mut self, cx: &mut Context<Self>) {
        let name = self.folder_input.read(cx).content().trim().to_string();
        let Some(current) = self.current_path.clone() else {
            return;
        };
        if name.is_empty() {
            return;
        }
        if name.contains('/') || name == "." || name == ".." {
            self.create_error = Some("Enter a folder name without slashes.".into());
            cx.notify();
            return;
        }
        let path = format!("{}/{name}", current.trim_end_matches('/'));
        if self.entries.iter().any(|entry| entry.path == path) {
            self.create_error = Some(format!("\u{201c}{name}\u{201d} already exists."));
            cx.notify();
            return;
        }

        let client = self.client.clone();
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let result = client.fs.create_dir(&path).await;
            let Some(browser) = entity.upgrade() else {
                return;
            };
            cx.update(|cx| {
                browser.update(cx, |this, cx| match result {
                    Ok(()) => this.load(Some(path), true, cx),
                    Err(error) => {
                        this.create_error = Some(error.to_string());
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

    /// The folder a confirm should use: the highlighted row, or the directory
    /// being listed. None while there is no listing to choose from.
    pub fn chosen(&self) -> Option<String> {
        if self.loading || self.failed.is_some() {
            return None;
        }
        self.selected.clone().or_else(|| self.current_path.clone())
    }

    pub fn current_path(&self) -> Option<&str> {
        self.current_path.as_deref()
    }
}

impl Focusable for FileBrowser {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for FileBrowser {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let chosen = self.chosen();
        let select_label = match chosen.as_deref() {
            Some(path) => format!("Select \u{201c}{}\u{201d}", folder_name(path)),
            None => "Select folder".to_string(),
        };
        let on_cancel = self.on_cancel.clone();
        let cancel = on_cancel.clone();
        let choose = self.on_choose.clone();

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.menu)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    if this.naming {
                        this.naming = false;
                        cx.notify();
                    } else {
                        on_cancel(window, cx);
                    }
                }
            }))
            .child(
                div()
                    .flex_none()
                    .px(px(20.0))
                    .pt(px(44.0))
                    .pb(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child("Choose a folder"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.text_tertiary)
                            .child("Folders on the server"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    // Must be allowed to be shorter than its content, or the
                    // list never overflows and nothing scrolls.
                    .min_h_0()
                    .px(px(20.0))
                    .pb(px(14.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(self.path_bar(&theme, cx))
                    .child(
                        input_box(&theme)
                            .gap(px(8.0))
                            .child(app_icon(IconName::Search, 14.0, theme.text_tertiary))
                            .child(div().flex_1().child(self.filter_input.clone())),
                    )
                    .child(self.list(&theme, cx))
                    .children(self.create_error.clone().map(|message| {
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.text_secondary)
                            .child(message)
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(20.0))
                    .py(px(12.0))
                    .border_t_1()
                    .border_color(theme.border)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        button("file-browser-new", &theme)
                            .child(app_icon(IconName::FolderNew, 14.0, theme.text))
                            .child("New folder")
                            .on_click(cx.listener(|this, _e, window, cx| {
                                if this.chosen().is_none() {
                                    return;
                                }
                                this.naming = true;
                                this.create_error = None;
                                this.folder_input.update(cx, |input, cx| input.clear(cx));
                                window.focus(&this.folder_input.read(cx).focus(), cx);
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        button("file-browser-cancel", &theme)
                            .child("Cancel")
                            .on_click(move |_e, window, cx| cancel(window, cx)),
                    )
                    .child(
                        button("file-browser-choose", &theme)
                            .bg(theme.accent)
                            .border_color(theme.accent)
                            .text_color(theme.on_inverse)
                            .opacity(if chosen.is_some() { 1.0 } else { 0.5 })
                            .child(select_label)
                            .on_click(move |_e, window, cx| {
                                if let Some(path) = chosen.clone() {
                                    choose(path, window, cx);
                                }
                            }),
                    ),
            )
    }
}

impl FileBrowser {
    fn path_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let mut bar = input_box(theme)
            .gap(px(4.0))
            .overflow_hidden()
            .child(
                icon_button("file-browser-back", IconName::ArrowLeft, theme)
                    .opacity(if self.history.is_empty() { 0.4 } else { 1.0 })
                    .on_click(cx.listener(|this, _e, _w, cx| this.back(cx))),
            )
            .child(
                icon_button("file-browser-up", IconName::ArrowUp, theme)
                    .opacity(if self.parent_path.is_none() { 0.4 } else { 1.0 })
                    .on_click(cx.listener(|this, _e, _w, cx| {
                        if let Some(parent) = this.parent_path.clone() {
                            this.load(Some(parent), true, cx);
                        }
                    })),
            );

        let Some(current) = self.current_path.clone() else {
            return bar;
        };
        let mut crumbs = vec![("/".to_string(), "/".to_string())];
        let mut path = String::new();
        for part in current.split('/').filter(|part| !part.is_empty()) {
            path = format!("{path}/{part}");
            crumbs.push((part.to_string(), path.clone()));
        }
        // Deep paths keep their tail: that is the part that says where you are.
        let skip = crumbs.len().saturating_sub(4);
        let last = crumbs.len() - 1;
        for (index, (label, target)) in crumbs.into_iter().enumerate().skip(skip) {
            if index > skip {
                bar = bar.child(app_icon(IconName::ChevronRight, 12.0, theme.text_ghost));
            }
            bar = bar.child(
                div()
                    .id(("file-browser-crumb", index))
                    .px(px(4.0))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .text_size(px(12.0))
                    .text_color(if index == last {
                        theme.text
                    } else {
                        theme.text_tertiary
                    })
                    .hover(|s| s.bg(theme.overlay))
                    .child(label)
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.load(Some(target.clone()), true, cx)
                    })),
            );
        }
        bar
    }

    fn list(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let frame = div()
            .id("file-browser-list")
            .flex()
            .flex_col()
            .flex_1()
            // A flex item defaults to `min-height: auto`, so it refuses to shrink
            // below its content and never overflows.
            .min_h_0()
            .p(px(4.0))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .rounded(px(10.0));

        if let Some((path, message)) = self.failed.clone() {
            return frame
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(app_icon(
                    IconName::TriangleAlert,
                    22.0,
                    theme.text_secondary,
                ))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(theme.text)
                        .child("Couldn\u{2019}t open this folder"),
                )
                .child(
                    div()
                        .px(px(16.0))
                        .text_size(px(11.5))
                        .text_color(theme.text_tertiary)
                        .child(message),
                )
                .child(
                    button("file-browser-retry", theme)
                        .child("Try again")
                        .on_click(
                            cx.listener(move |this, _e, _w, cx| this.load(path.clone(), true, cx)),
                        ),
                )
                .into_any_element();
        }

        let filter = self.filter_input.read(cx).content().trim().to_lowercase();
        let visible: Vec<&FsTreeEntry> = self
            .entries
            .iter()
            .filter(|entry| filter.starts_with('.') || !entry.name.starts_with('.'))
            .filter(|entry| entry.name.to_lowercase().contains(&filter))
            .collect();

        let mut list = frame.overflow_y_scroll();
        if self.naming {
            list = list.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .h(px(34.0))
                    .px(px(10.0))
                    .rounded(px(7.0))
                    .bg(theme.overlay)
                    .child(app_icon(IconName::FolderNew, 16.0, theme.accent))
                    .child(div().flex_1().child(self.folder_input.clone())),
            );
        }
        if self.loading || visible.is_empty() {
            let note = if self.loading {
                "Loading\u{2026}"
            } else if filter.is_empty() {
                "No folders here."
            } else {
                "No folders match."
            };
            return list
                .child(
                    div()
                        .p(px(10.0))
                        .text_size(px(11.5))
                        .text_color(theme.text_ghost)
                        .child(note),
                )
                .into_any_element();
        }
        for (index, entry) in visible.into_iter().enumerate() {
            list = list.child(self.row(index, entry, theme, cx));
        }
        list.into_any_element()
    }

    fn row(
        &self,
        index: usize,
        entry: &FsTreeEntry,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = self.selected.as_deref() == Some(entry.path.as_str());
        let path = entry.path.clone();
        let open_path = entry.path.clone();
        let row = div()
            .id(("file-browser-row", index))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.0))
            .h(px(34.0))
            .px(px(10.0))
            .rounded(px(7.0))
            .cursor_pointer()
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _w, cx| {
                if event.click_count() >= 2 {
                    this.load(Some(path.clone()), true, cx);
                } else {
                    this.selected = Some(path.clone());
                    cx.notify();
                }
            }))
            .child(app_icon(
                IconName::Folder,
                16.0,
                if selected {
                    theme.accent
                } else {
                    theme.text_tertiary
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(theme.text)
                    .child(entry.name.clone()),
            )
            .child(
                icon_button(("file-browser-enter", index), IconName::ChevronRight, theme).on_click(
                    cx.listener(move |this, _e, _w, cx| {
                        cx.stop_propagation();
                        this.load(Some(open_path.clone()), true, cx);
                    }),
                ),
            );
        if selected {
            row.bg(theme.overlay)
        } else {
            row.hover(|s| s.bg(theme.overlay))
        }
    }
}

fn folder_name(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or("/")
}

fn input_box(theme: &Theme) -> gpui::Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .h(px(36.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
}

fn button(id: &'static str, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.0))
        .h(px(32.0))
        .px(px(14.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.raised)
        .cursor_pointer()
        .text_size(px(12.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(theme.text)
        // Keeps the press from starting a window drag.
        .on_mouse_down(MouseButton::Left, |_e, _w, cx| cx.stop_propagation())
}

fn icon_button(
    id: impl Into<gpui::ElementId>,
    icon: IconName,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(22.0))
        .rounded(px(5.0))
        .cursor_pointer()
        .hover(|s| s.bg(theme.overlay))
        .child(app_icon(icon, 14.0, theme.text_tertiary))
}
