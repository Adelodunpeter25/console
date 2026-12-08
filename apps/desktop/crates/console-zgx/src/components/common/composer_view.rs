use super::*;

/// A staged file comment shown as a chip above the composer's text field.
#[derive(Clone)]
pub struct ComposerComment {
    pub id: u64,
    pub path: String,
    pub label: String,
    pub on_edit: Action,
    pub on_remove: Action,
}

impl ComposerComment {
    pub fn new(
        id: u64,
        path: impl Into<String>,
        label: impl Into<String>,
        on_edit: impl Fn() + 'static,
        on_remove: impl Fn() + 'static,
    ) -> Self {
        Self {
            id,
            path: path.into(),
            label: label.into(),
            on_edit: Rc::new(on_edit),
            on_remove: Rc::new(on_remove),
        }
    }
}

/// A staged browser element annotation shown as a chip above the composer.
/// Label is `Component • file:line`; tooltip carries the user comment.
#[derive(Clone)]
pub struct ComposerAnnotation {
    pub id: String,
    pub label: String,
    pub tooltip: String,
    pub on_remove: Action,
}

impl ComposerAnnotation {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        tooltip: impl Into<String>,
        on_remove: impl Fn() + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            tooltip: tooltip.into(),
            on_remove: Rc::new(on_remove),
        }
    }
}

/// The composer run state the backend-facing shell drives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComposerRunState {
    #[default]
    Ready,
    Preparing,
    Running,
}

impl ComposerRunState {
    pub fn is_running(self) -> bool {
        matches!(self, Self::Preparing | Self::Running)
    }
}

/// Plan mode reads as faint accent stripes laid over a composer card. The GPUI
/// version painted a diagonal slash pattern; zgx has no pattern fill, so a
/// translucent accent wash stands in.
pub fn plan_mode_stripes() -> View {
    div().grow().bg(tinted(rgb(0x3B82F6), 0.12))
}

/// Waku-shaped prompt composer with callbacks at every backend seam. The
/// parent owns the model picker and thinking menus; this renders the card,
/// the staged chips, the attachment row, and the send/abort controls.
pub struct ComposerView {
    pub composer_input: Rc<ComposerInput>,
    pub run_state: ComposerRunState,
    pub model_label: String,
    pub model_menu_open: Signal<bool>,
    pub model_menu: Option<View>,
    pub thinking_label: Option<String>,
    pub thinking_menu: Option<View>,
    pub attachments: Vec<ImageAttachment>,
    pub comments: Vec<ComposerComment>,
    pub annotations: Vec<ComposerAnnotation>,
    /// A floating overlay (file/diff tabs) rather than the docked chat footer.
    pub floating: bool,
    pub has_queued_prompt: bool,
    pub mic_state: MicState,
    /// Failure text for the dictation flow, shown next to the button.
    pub mic_error: Option<String>,
    pub on_send: Action,
    pub on_queue: Action,
    pub on_abort: Action,
    pub on_pick_image: Action,
    pub on_mic_click: Option<Action>,
    pub on_remove_attachment: Rc<dyn Fn(usize) + 'static>,
    pub on_preview_attachment: Rc<dyn Fn(usize) + 'static>,
    pub on_remove_annotation: Rc<dyn Fn(usize) + 'static>,
    pub autocomplete: Option<AutocompleteView>,
}

impl ComposerView {
    pub fn new(
        cx: &mut Context,
        composer_input: Rc<ComposerInput>,
        on_send: Action,
        on_abort: Action,
        on_pick_image: Action,
    ) -> Self {
        Self {
            composer_input,
            run_state: ComposerRunState::Ready,
            model_label: "Select Model".into(),
            model_menu_open: cx.state(false),
            model_menu: None,
            thinking_label: None,
            thinking_menu: None,
            attachments: Vec::new(),
            comments: Vec::new(),
            annotations: Vec::new(),
            floating: false,
            has_queued_prompt: false,
            mic_state: MicState::default(),
            mic_error: None,
            on_queue: on_send.clone(),
            on_send,
            on_abort,
            on_pick_image,
            on_mic_click: None,
            on_remove_attachment: Rc::new(|_| {}),
            on_preview_attachment: Rc::new(|_| {}),
            on_remove_annotation: Rc::new(|_| {}),
            autocomplete: None,
        }
    }

    pub fn run_state(mut self, state: ComposerRunState) -> Self {
        self.run_state = state;
        self
    }

    /// Compatibility builder for the existing app shell.
    pub fn running(self, running: bool) -> Self {
        self.run_state(if running {
            ComposerRunState::Running
        } else {
            ComposerRunState::Ready
        })
    }

    pub fn model_menu(mut self, label: String, open: Signal<bool>, menu: Option<View>) -> Self {
        self.model_label = label;
        self.model_menu_open = open;
        self.model_menu = menu;
        self
    }

    pub fn thinking_menu(mut self, label: Option<String>, menu: Option<View>) -> Self {
        self.thinking_label = label;
        self.thinking_menu = menu;
        self
    }

    pub fn attachments(mut self, attachments: Vec<ImageAttachment>) -> Self {
        self.attachments = attachments;
        self
    }

    pub fn comments(mut self, comments: Vec<ComposerComment>) -> Self {
        self.comments = comments;
        self
    }

    pub fn annotations(mut self, annotations: Vec<ComposerAnnotation>) -> Self {
        self.annotations = annotations;
        self
    }

    pub fn floating(mut self, floating: bool) -> Self {
        self.floating = floating;
        self
    }

    pub fn has_queued_prompt(mut self, queued: bool) -> Self {
        self.has_queued_prompt = queued;
        self
    }

    pub fn mic(mut self, state: MicState, error: Option<String>, on_click: Option<Action>) -> Self {
        self.mic_state = state;
        self.mic_error = error;
        self.on_mic_click = on_click;
        self
    }

    pub fn autocomplete(mut self, view: Option<AutocompleteView>) -> Self {
        self.autocomplete = view;
        self
    }

    fn render_comments(comments: &[ComposerComment]) -> View {
        row()
            .w_full()
            .min_w(0.)
            .flex_wrap()
            .items_center()
            .gap(6.)
            .px(12.)
            .pb(7.)
            .children(comments.iter().map(|comment| {
                let edit = comment.on_edit.clone();
                let remove = comment.on_remove.clone();
                let chip_path = comment.path.clone();
                let chip_label = comment.label.clone();
                row()
                    .id(format!("composer-comment-{}", comment.id))
                    .w_full()
                    .min_w(0.)
                    .items_center()
                    .gap(1.)
                    .tooltip(chip_label.clone())
                    .child(
                        row()
                            .id(format!("edit-comment-{}", comment.id))
                            .grow()
                            .min_w(0.)
                            .on_click(move || edit())
                            .child(file_mention_chip(&chip_path, chip_label)),
                    )
                    .child(
                        row()
                            .id(format!("remove-comment-{}", comment.id))
                            .shrink_0()
                            .w(16.)
                            .h(16.)
                            .rounded(8.)
                            .items_center()
                            .justify_center()
                            .hover(|style| style.bg(token("console.overlay_strong")))
                            .on_click(move || remove())
                            .text_color(token("console.text_tertiary"))
                            .child(app_icon(IconName::X, 9.)),
                    )
            }))
    }

    fn render_annotations(
        annotations: &[ComposerAnnotation],
        on_remove: Rc<dyn Fn(usize)>,
    ) -> View {
        row()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap(6.)
            .px(12.)
            .pb(7.)
            .children(annotations.iter().enumerate().map(|(index, ann)| {
                let label = ann.label.clone();
                let tooltip = ann.tooltip.clone();
                let remove = on_remove.clone();
                let id = ann.id.clone();
                row()
                    .id(format!("composer-annotation-{id}"))
                    .shrink_0()
                    .max_w(260.)
                    .items_center()
                    .gap(4.)
                    .px(8.)
                    .py(3.)
                    .rounded(12.)
                    .border(1.)
                    .border_color(token("console.border"))
                    .bg(token("console.overlay"))
                    .tooltip(tooltip)
                    .child(
                        text(label)
                            .grow()
                            .min_w(0.)
                            .truncate()
                            .text_size(11.5)
                            .text_color(token("console.text_secondary")),
                    )
                    .child(
                        row()
                            .id(format!("remove-annotation-{id}"))
                            .w(16.)
                            .h(16.)
                            .rounded(8.)
                            .items_center()
                            .justify_center()
                            .hover(|style| style.bg(token("console.overlay_strong")))
                            .on_click(move || remove(index))
                            .text_color(token("console.text_tertiary"))
                            .child(app_icon(IconName::X, 9.)),
                    )
            }))
    }

    /// The composer card, or the compact one-line bar over a file or diff when
    /// the card is unfocused and empty.
    pub fn view(&self) -> View {
        let run_state = self.run_state;
        let is_running = run_state.is_running();
        let focused = self.composer_input.is_visually_focused();
        let has_draft = !self.composer_input.is_empty()
            || !self.attachments.is_empty()
            || !self.comments.is_empty()
            || !self.annotations.is_empty();
        let floating = self.floating;
        let autocomplete_open = self.autocomplete.is_some();

        if floating
            && !focused
            && !has_draft
            && !autocomplete_open
            && matches!(run_state, ComposerRunState::Ready)
        {
            let placeholder = self.composer_input.content();
            let placeholder = if placeholder.is_empty() {
                "Ask anything".to_string()
            } else {
                String::new()
            };
            return column()
                .id("composer-wrapper")
                .w_full()
                .px(24.)
                .pt(12.)
                .pb(18.)
                .items_center()
                .child(
                    row()
                        .id("composer-compact")
                        .w_full()
                        .max_w(768.)
                        .h(48.)
                        .px(14.)
                        .rounded(13.)
                        .bg(token("console.surface"))
                        .border(1.)
                        .border_color(token("console.border"))
                        .items_center()
                        .gap(10.)
                        .child(
                            text(placeholder)
                                .grow()
                                .text_size(14.)
                                .text_color(token("console.text_ghost")),
                        )
                        .child(
                            text("\u{2318}L to focus")
                                .text_size(11.5)
                                .text_color(token("console.text_ghost")),
                        )
                        .child(
                            row()
                                .w(26.)
                                .h(26.)
                                .rounded(13.)
                                .items_center()
                                .justify_center()
                                .bg(token("console.overlay_strong"))
                                .text_color(token("console.text_ghost"))
                                .child(app_icon(IconName::ArrowUp, 15.)),
                        ),
                );
        }

        let plan_mode = false;
        let mut card = column()
            .id("composer-box")
            .w_full()
            .rounded(13.)
            .bg(token("console.surface"))
            .border(1.)
            .border_color({
                let border: Themed<Color> = if is_running {
                    tinted(rgb(0x3B82F6), 0.32)
                } else if focused {
                    rgb(0x3B82F6).into()
                } else {
                    token("console.border").into()
                };
                border
            })
            .overflow_hidden()
            .py(10.);
        if plan_mode {
            card = card.child(plan_mode_stripes());
        }
        if !self.comments.is_empty() {
            card = card.child(Self::render_comments(&self.comments));
        }
        if !self.annotations.is_empty() {
            card = card.child(Self::render_annotations(
                &self.annotations,
                self.on_remove_annotation.clone(),
            ));
        }
        card = card.child(
            row()
                .w_full()
                .min_h(36.)
                .max_h(COMPOSER_MAX_HEIGHT)
                .px(12.)
                .pt(2.)
                .pb(2.)
                .child(self.composer_input.view()),
        );
        card = card.child(self.render_action_row(run_state, has_draft));

        let mut wrapper = column()
            .id("composer-wrapper")
            .w_full()
            .px(if floating { 24. } else { 20. })
            .pt(if floating { 12. } else { 4. })
            .pb(if floating { 18. } else { 9. })
            .items_center()
            .child(column().w_full().max_w(768.).child(card));
        if let Some(autocomplete) = &self.autocomplete {
            wrapper = wrapper.child(autocomplete.clone_view());
        }
        wrapper
    }

    fn render_action_row(&self, run_state: ComposerRunState, has_draft: bool) -> View {
        let on_pick = self.on_pick_image.clone();
        let mut controls = row()
            .mt(8.)
            .px(10.)
            .items_center()
            .gap(4.)
            .text_size(11.5)
            .child(
                row()
                    .id("btn-attach")
                    .p(5.)
                    .rounded(6.)
                    .hover(|style| style.bg(token("console.overlay")))
                    .on_click(move || on_pick())
                    .text_color(token("console.text_tertiary"))
                    .child(app_icon(IconName::Plus, 13.)),
            )
            .child(
                row()
                    .id("model-picker-chip")
                    .h(24.)
                    .px(8.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(token("console.border"))
                    .items_center()
                    .gap(6.)
                    .text_size(11.5)
                    .text_color(token("console.text"))
                    .child(text(self.model_label.clone()).min_w(0.).truncate())
                    .child(app_icon(IconName::ChevronDown, 11.)),
            );
        if let Some(label) = &self.thinking_label {
            controls = controls.child(
                row()
                    .id("thinking-level-chip")
                    .h(24.)
                    .px(8.)
                    .rounded(6.)
                    .border(1.)
                    .border_color(token("console.border"))
                    .items_center()
                    .gap(6.)
                    .text_size(11.5)
                    .text_color(token("console.text"))
                    .child(text(label.clone()).min_w(0.).truncate())
                    .child(app_icon(IconName::ChevronDown, 11.)),
            );
        }
        controls = controls.child(div().grow());
        controls = controls.child(mic_button("btn", self.mic_state, self.on_mic_click.clone()));
        if let Some(error) = &self.mic_error {
            controls = controls.child(text(error.clone()).text_size(11.5).text_color(danger()));
        }
        controls = controls.child(match run_state {
            ComposerRunState::Preparing => row()
                .id("btn-composer-preparing")
                .w(26.)
                .h(26.)
                .rounded(13.)
                .items_center()
                .justify_center()
                .bg(token("console.overlay_strong"))
                .text_color(token("console.text_secondary"))
                .child(app_icon(IconName::LoaderCircle, 14.)),
            ComposerRunState::Running => {
                let on_abort = self.on_abort.clone();
                let on_queue = self.on_queue.clone();
                let mut actions = row()
                    .id("composer-running-actions")
                    .items_center()
                    .gap(6.)
                    .child(
                        row()
                            .id("btn-abort-prompt")
                            .w(26.)
                            .h(26.)
                            .rounded(13.)
                            .items_center()
                            .justify_center()
                            .bg(token("console.overlay_strong"))
                            .hover(|style| style.bg(tinted(danger_rgb(), 0.24)))
                            .on_click(move || on_abort())
                            .text_color(token("console.text"))
                            .child(app_icon(IconName::Stop, 16.)),
                    );
                if has_draft {
                    actions = actions.child(
                        row()
                            .id("btn-queue-follow-up")
                            .w(26.)
                            .h(26.)
                            .rounded(13.)
                            .items_center()
                            .justify_center()
                            .bg(inverse())
                            .hover(|style| style.opacity(0.9))
                            .on_click(move || on_queue())
                            .text_color(on_inverse())
                            .child(app_icon(IconName::ArrowUp, 15.)),
                    );
                }
                actions
            }
            ComposerRunState::Ready => {
                let on_send = self.on_send.clone();
                let mut send = row()
                    .id("btn-send-prompt")
                    .w(26.)
                    .h(26.)
                    .rounded(13.)
                    .items_center()
                    .justify_center()
                    .bg(if has_draft {
                        inverse()
                    } else {
                        token("console.overlay_strong").into()
                    })
                    .text_color(if has_draft {
                        on_inverse()
                    } else {
                        token("console.text_ghost").into()
                    })
                    .child(app_icon(IconName::ArrowUp, 15.));
                if has_draft {
                    send = send
                        .hover(|style| style.opacity(0.9))
                        .on_click(move || on_send());
                }
                send
            }
        });
        controls
    }
}

impl AutocompleteView {
    /// `AutocompleteView` is consumed by `view` in the GPUI original; the zgx
    /// port keeps it clonable so an owner can hand a copy to the view.
    fn clone_view(&self) -> View {
        Self {
            items: self.items.clone(),
            highlighted: self.highlighted,
            loading: self.loading,
            placement: self.placement,
            on_select: None,
        }
        .view()
    }
}
