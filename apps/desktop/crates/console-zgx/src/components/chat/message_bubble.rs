//! Ported from GPUI `console-ui/src/chat/message_bubble.rs`: the user and
//! assistant transcript bubbles.
//!
//! The GPUI originals decode image payloads (`gpui::Image`, base64) for
//! attachment thumbnails, annotation screenshots, and image content parts;
//! compose has no image decoding here yet, so those render as placeholder
//! tiles. The hover-only message footer (time / throughput / fork / copy) also
//! renders always, because compose has no group hover.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use console_core::AssistantContentPart;
use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::change_chips::{
    OpenChangeHandler, ToggleChangesHandler, TurnChanges, turn_change_chips,
};
use super::image::PreviewImageHandler;
use super::markdown_helpers::render_markdown_text;
use super::thinking_block::ThinkingBlock;
use super::{
    ACCENT, BORDER, DANGER, OVERLAY, OVERLAY_STRONG, TEXT, TEXT_GHOST, TEXT_SECONDARY, TEXT_TERTIARY, USER_BUBBLE,
    format_message_time, format_tokens_per_second,
};

/// Long prompts fold to 8 lines with a Show more/less toggle inside the card.
const USER_FOLDED_LINES: usize = 8;

/// Fork handler: the server-assigned id of the assistant message to fork
/// through (inclusive).
pub type ForkHandler = Rc<dyn Fn(String)>;
/// Copies the message content. zgx compose has no direct clipboard call in
/// scope, so the owning workspace supplies the clipboard write.
pub type CopyHandler = Rc<dyn Fn(String)>;

/// One assistant content part, mirrored from `console_core`.
/// (Re-exported alias for readability at the call sites.)
pub type ContentPart = AssistantContentPart;

/// The user's message: a right-aligned bubble card with context-file chips,
/// annotation chips, an optional plan-mode badge, and a hover footer with the
/// timestamp and copy action. Image attachments and screenshot thumbnails
/// render as labelled placeholders (see the module-level API-gap notes).
pub struct UserMessageBubble {
    content: String,
    attachments: Vec<String>,
    annotations: Vec<String>,
    context_files: Vec<String>,
    created_at: Option<i64>,
    plan_mode: bool,
    expanded: bool,
    selection_row: String,
    on_toggle_expand: Option<Rc<dyn Fn()>>,
    on_preview_image: Option<PreviewImageHandler>,
    on_copy: Option<CopyHandler>,
}

impl UserMessageBubble {
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            attachments: Vec::new(),
            annotations: Vec::new(),
            context_files: Vec::new(),
            created_at: None,
            plan_mode: false,
            expanded: false,
            selection_row: "user-message".to_owned(),
            on_toggle_expand: None,
            on_preview_image: None,
            on_copy: None,
        }
    }

    pub fn created_at(mut self, created_at: Option<i64>) -> Self {
        self.created_at = created_at;
        self
    }

    pub fn plan_mode(mut self, plan_mode: bool) -> Self {
        self.plan_mode = plan_mode;
        self
    }

    pub fn source(mut self, source: Option<String>) -> Self {
        // The source badge ("Pasted text" and friends) rides the selection row
        // name in the GPUI build; compose keeps it as part of the row key.
        if let Some(source) = source {
            self.selection_row = format!("user-{source}");
        }
        self
    }

    pub fn selection_row(mut self, row: impl Into<String>) -> Self {
        self.selection_row = row.into();
        self
    }

    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn on_toggle_expand(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_toggle_expand = Some(Rc::new(handler));
        self
    }

    pub fn attachments(mut self, attachments: Vec<String>) -> Self {
        self.attachments = attachments;
        self
    }

    pub fn annotations(mut self, annotations: Vec<String>) -> Self {
        self.annotations = annotations;
        self
    }

    pub fn context_files(mut self, context_files: Vec<String>) -> Self {
        self.context_files = context_files;
        self
    }

    pub fn on_preview_image(mut self, handler: PreviewImageHandler) -> Self {
        self.on_preview_image = Some(handler);
        self
    }

    pub fn on_copy(mut self, handler: Option<CopyHandler>) -> Self {
        self.on_copy = handler;
        self
    }

    fn estimated_text_lines(&self) -> usize {
        self.content.lines().count().max(1)
    }

    pub fn view(self) -> View {
        let has_text = !self.content.trim().is_empty();
        let has_content = has_text
            || !self.attachments.is_empty()
            || !self.annotations.is_empty()
            || !self.context_files.is_empty();
        // Long prompts fold to 8 lines with a Show more/less toggle inside the
        // card, mirroring mobile's 4-line fold.
        let foldable = has_text && self.estimated_text_lines() > USER_FOLDED_LINES;
        let folded = foldable && !self.expanded;
        let expanded = self.expanded;
        let timestamp = format_message_time(self.created_at);
        let content = self.content;

        let mut column_view = column().w_full().items_end().gap(3.);

        // Message: images pinned to the top, user bubble card below.
        let mut message = column().max_w(540.).items_end().gap(8.);

        if !self.annotations.is_empty() {
            let mut chips = column().items_end().gap(6.);
            for (index, annotation) in self.annotations.iter().enumerate() {
                let handler = self.on_preview_image.clone();
                chips = chips.child(
                    column()
                        .id(format!("user-annotation-{index}"))
                        .items_end()
                        .gap(4.)
                        .child(
                            // Screenshot thumbnails need image decoding; show
                            // the annotation label tile instead.
                            div()
                                .id(format!("user-annotation-chip-{index}"))
                                .max_w(540.)
                                .px(6.)
                                .py(1.)
                                .rounded(9.)
                                .border_1()
                                .border_color(token(BORDER))
                                .bg(token(OVERLAY))
                                .hover(|style| style.bg(token(OVERLAY_STRONG)))
                                .on_click({
                                    let annotation = annotation.clone();
                                    move || {
                                        if let Some(handler) = &handler {
                                            (handler)(annotation.clone());
                                        }
                                    }
                                })
                                .child(
                                    row()
                                        .gap(4.)
                                        .child(app_icon(IconName::Inspector, 12.))
                                        .child(
                                            text(annotation.clone())
                                                .min_w(0.)
                                                .truncate()
                                                .text_size(12.5)
                                                .text_color(token(TEXT_SECONDARY)),
                                        ),
                                ),
                        ),
                );
            }
            message = message.child(chips);
        }

        if !self.attachments.is_empty() {
            let mut tiles = row().flex_wrap().gap(8.).justify_end();
            for (index, attachment) in self.attachments.iter().enumerate() {
                tiles = tiles.child(
                    div()
                        .id(format!("user-attachment-{index}"))
                        .w(80.)
                        .h(80.)
                        .rounded(9.)
                        .overflow_hidden()
                        .border_1()
                        .border_color(token(BORDER))
                        .bg(token(OVERLAY))
                        .items_center()
                        .justify_center()
                        .on_click({
                            let handler = self.on_preview_image.clone();
                            let attachment = attachment.clone();
                            move || {
                                if let Some(handler) = &handler {
                                    (handler)(attachment.clone());
                                }
                            }
                        })
                        .child(app_icon(IconName::File, 18.)),
                );
            }
            message = message.child(tiles);
        }

        if has_content {
            let mut card = column()
                .max_w(540.)
                .px(14.)
                .py(9.)
                .rounded(12.)
                .bg(token(USER_BUBBLE))
                .border_1()
                .border_color(token(BORDER))
                .text_size(14.)
                .line_height(20.)
                .text_color(token(TEXT));

            if self.plan_mode {
                card = card.child(
                    text("Plan mode")
                        .pb(4.)
                        .text_size(11.)
                        .font_weight(600)
                        .text_color(token(ACCENT)),
                );
            }

            // Clip the text itself rather than the card, so the fold toggle
            // below stays on the bubble's background.
            let mut text_host = div().min_w(0.);
            if folded {
                text_host = text_host.max_h(160.).overflow_hidden();
            }
            if has_text {
                text_host = text_host.child(text(content.clone()).text_wrap(true));
            }
            card = card.child(text_host);

            if foldable {
                let on_toggle = self.on_toggle_expand.clone();
                card = card.child(
                    text(if expanded { "Show less" } else { "Show more" })
                        .id(format!("toggle-user-fold-{}", self.selection_row))
                        .pt(4.)
                        .text_size(12.)
                        .text_color(token(ACCENT))
                        .on_click(move || {
                            if let Some(on_toggle) = &on_toggle {
                                on_toggle();
                            }
                        }),
                );
            }
            message = message.child(card);
        }
        column_view = column_view.child(message);

        // Footer: timestamp + copy. The GPUI version reveals this on hover;
        // compose has no group hover, so it renders in the ghost palette.
        let mut footer = row().h(27.).items_center().gap(1.);
        if let Some(timestamp) = timestamp {
            footer = footer.child(
                text(timestamp)
                    .px(4.)
                    .text_size(11.5)
                    .text_color(token(TEXT_GHOST)),
            );
        }
        if let Some(on_copy) = self.on_copy.clone() {
            footer = footer.child(copy_button(
                format!("copy-user-message-{}", self.selection_row),
                content,
                on_copy,
            ));
        }
        column_view = column_view.child(footer);

        column_view
    }
}

/// The assistant's message: coalesced reasoning + markdown text parts with
/// thinking disclosures, a turn-change chip row, and a footer with time,
/// throughput, fork, and copy. Tool calls render in the grouped run activity,
/// not inline, so the same call never appears twice.
pub struct AssistantMessageBubble {
    content_parts: Vec<AssistantContentPart>,
    is_streaming: bool,
    created_at: Option<i64>,
    /// Server-computed output throughput for this turn, already gated there.
    tok_per_sec: Option<f64>,
    content_for_copy: Option<String>,
    fork_message_id: Option<String>,
    on_fork: Option<ForkHandler>,
    thinking_expanded: Option<Rc<RefCell<HashSet<String>>>>,
    on_thinking_toggle: Option<Rc<dyn Fn(String, bool)>>,
    selection_row: String,
    file_changes: Option<Rc<TurnChanges>>,
    changes_expanded: bool,
    on_open_change: Option<OpenChangeHandler>,
    on_toggle_changes: Option<ToggleChangesHandler>,
    on_copy: Option<CopyHandler>,
    is_error: bool,
}

impl AssistantMessageBubble {
    pub fn new(content_parts: Vec<AssistantContentPart>) -> Self {
        Self {
            content_parts,
            is_streaming: false,
            created_at: None,
            tok_per_sec: None,
            content_for_copy: None,
            fork_message_id: None,
            on_fork: None,
            thinking_expanded: None,
            on_thinking_toggle: None,
            selection_row: "assistant-message".to_owned(),
            file_changes: None,
            changes_expanded: false,
            on_open_change: None,
            on_toggle_changes: None,
            on_copy: None,
            is_error: false,
        }
    }

    pub fn changes_expanded(mut self, expanded: bool) -> Self {
        self.changes_expanded = expanded;
        self
    }

    pub fn on_toggle_changes(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_toggle_changes = Some(Rc::new(handler));
        self
    }

    pub fn file_changes(mut self, changes: Option<Rc<TurnChanges>>) -> Self {
        self.file_changes = changes;
        self
    }

    pub fn on_open_change(mut self, handler: Option<OpenChangeHandler>) -> Self {
        self.on_open_change = handler;
        self
    }

    pub fn selection_row(mut self, row: impl Into<String>) -> Self {
        self.selection_row = row.into();
        self
    }

    pub fn streaming(mut self, is_streaming: bool) -> Self {
        self.is_streaming = is_streaming;
        self
    }

    pub fn copy_content(mut self, content: String) -> Self {
        self.content_for_copy = Some(content);
        self
    }

    pub fn fork_message_id(mut self, id: Option<String>) -> Self {
        self.fork_message_id = id;
        self
    }

    pub fn on_fork(mut self, handler: Option<ForkHandler>) -> Self {
        self.on_fork = handler;
        self
    }

    pub fn on_copy(mut self, handler: Option<CopyHandler>) -> Self {
        self.on_copy = handler;
        self
    }

    pub fn created_at(mut self, created_at: Option<i64>) -> Self {
        self.created_at = created_at;
        self
    }

    /// Output throughput computed by the server; `None` hides the metric.
    pub fn tok_per_sec(mut self, tok_per_sec: Option<f64>) -> Self {
        self.tok_per_sec = tok_per_sec;
        self
    }

    pub fn thinking_expanded(mut self, expanded: Rc<RefCell<HashSet<String>>>) -> Self {
        self.thinking_expanded = Some(expanded);
        self
    }

    pub fn on_thinking_toggle(mut self, handler: impl Fn(String, bool) + 'static) -> Self {
        self.on_thinking_toggle = Some(Rc::new(handler));
        self
    }

    pub fn is_error(mut self, is_error: bool) -> Self {
        self.is_error = is_error;
        self
    }

    pub fn view(self) -> View {
        let content_for_copy = self.content_for_copy.clone().unwrap_or_else(|| {
            self.content_parts
                .iter()
                .filter_map(|part| match part {
                    AssistantContentPart::Text { text, .. }
                    | AssistantContentPart::Thinking { text } => Some(text.as_str()),
                    AssistantContentPart::ToolCall { .. } | AssistantContentPart::Image { .. } => {
                        None
                    }
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        });
        let timestamp = format_message_time(self.created_at);
        let throughput = format_tokens_per_second(self.tok_per_sec);

        // The in-flight message hides its own fork button: it has no
        // server-assigned id yet (`fork_message_id` is None until finalize).
        let fork_action = self.fork_message_id.clone().zip(self.on_fork.clone());
        let chips = self.file_changes.as_ref().and_then(|turn| {
            turn_change_chips(
                &self.selection_row,
                turn,
                self.changes_expanded,
                self.on_open_change.clone(),
                self.on_toggle_changes.clone(),
            )
        });

        // Coalesce content parts for display so reasoning precedes text and
        // any fragmented text parts merge into an unbroken markdown span.
        let mut coalesced_parts: Vec<AssistantContentPart> = Vec::new();
        for part in &self.content_parts {
            match part {
                AssistantContentPart::Thinking { text } => {
                    if let Some(existing) = coalesced_parts.iter_mut().find_map(|p| match p {
                        AssistantContentPart::Thinking { text: t } => Some(t),
                        _ => None,
                    }) {
                        if !existing.is_empty() && !text.is_empty() && !existing.ends_with('\n') {
                            existing.push('\n');
                        }
                        existing.push_str(text);
                    } else {
                        let text_pos = coalesced_parts
                            .iter()
                            .position(|p| matches!(p, AssistantContentPart::Text { .. }));
                        let p = AssistantContentPart::Thinking { text: text.clone() };
                        if let Some(pos) = text_pos {
                            coalesced_parts.insert(pos, p);
                        } else {
                            coalesced_parts.push(p);
                        }
                    }
                }
                AssistantContentPart::Text { text, .. } => {
                    if let Some(existing) = coalesced_parts.iter_mut().find_map(|p| match p {
                        AssistantContentPart::Text { text: t, .. } => Some(t),
                        _ => None,
                    }) {
                        if !existing.is_empty() && !text.is_empty() {
                            existing.push('\n');
                        }
                        existing.push_str(text);
                    } else {
                        coalesced_parts.push(AssistantContentPart::Text {
                            text: text.clone(),
                            thought_signature: None,
                        });
                    }
                }
                AssistantContentPart::ToolCall { .. } | AssistantContentPart::Image { .. } => {}
            }
        }

        let text_color = if self.is_error { DANGER } else { TEXT };
        let mut body = column()
            .w_full()
            .max_w(540.)
            .gap(3.)
            .text_color(token(text_color));

        for (index, part) in coalesced_parts.iter().enumerate() {
            match part {
                AssistantContentPart::Thinking { text } => {
                    let thinking_id = format!("{}-thinking-{index}", self.selection_row);
                    let collapsed = !self
                        .thinking_expanded
                        .as_ref()
                        .is_some_and(|state| state.borrow().contains(&thinking_id));
                    let action_id = thinking_id.clone();
                    let on_toggle = self.on_thinking_toggle.clone();
                    body = body.child(
                        ThinkingBlock::new(thinking_id, text.clone(), collapsed)
                            .streaming(self.is_streaming)
                            .on_toggle(move |expanded| {
                                if let Some(on_toggle) = &on_toggle {
                                    on_toggle(action_id.clone(), expanded);
                                }
                            })
                            .view(),
                    );
                }
                AssistantContentPart::Text { text, .. } => {
                    body = body.child(
                        div()
                            .id(format!("md-text-{index}"))
                            .w_full()
                            .min_w(0.)
                            .child(render_markdown_text(text, self.is_streaming))
                            .text_color(token(text_color)),
                    );
                }
                // Tool calls are rendered in the user's grouped run activity,
                // not inline in the assistant bubble. Image parts need image
                // decoding (see the API-gap notes) and render as a placeholder
                // tile rather than a blank row.
                AssistantContentPart::ToolCall { .. } => {}
                AssistantContentPart::Image { .. } => {
                    body = body.child(
                        row()
                            .id(format!("assistant-image-{index}"))
                            .max_w(420.)
                            .h(120.)
                            .rounded(8.)
                            .border_1()
                            .border_color(token(BORDER))
                            .bg(token(OVERLAY))
                            .items_center()
                            .justify_center()
                            .child(app_icon(IconName::File, 20.)),
                    );
                }
            }
        }

        let mut column_view = column().w_full().items_start().gap(3.).child(body);

        // Footer: this turn's changed-file chips (always visible), then time +
        // copy. Hidden while streaming.
        if !self.is_streaming {
            let mut footer_column = column().gap(4.);
            if let Some(chips) = chips {
                footer_column = footer_column.child(chips);
            }
            let mut footer = row().h(27.).items_center().gap(1.);
            if let Some(timestamp) = timestamp {
                footer = footer.child(
                    text(timestamp)
                        .px(4.)
                        .text_size(11.5)
                        .text_color(token(TEXT_GHOST)),
                );
            }
            if let Some(throughput) = throughput {
                footer = footer.child(
                    text(throughput)
                        .px(4.)
                        .text_size(11.5)
                        .text_color(token(TEXT_GHOST)),
                );
            }
            if let Some((message_id, on_fork)) = fork_action {
                footer = footer.child(fork_button(message_id, on_fork));
            }
            if let Some(on_copy) = self.on_copy.clone() {
                footer = footer.child(copy_button(
                    format!("copy-assistant-message-{}", self.selection_row),
                    content_for_copy,
                    on_copy,
                ));
            }
            footer_column = footer_column.child(footer);
            column_view = column_view.child(footer_column);
        }

        column_view
    }
}

/// Fork icon button matching [`copy_button`]'s size and hover treatment.
/// Clicking forks the session through `message_id`; no clipboard involved.
fn fork_button(message_id: String, on_fork: ForkHandler) -> View {
    row()
        .id(format!("fork-assistant-message-{message_id}"))
        .shrink_0()
        .w(24.)
        .h(24.)
        .items_center()
        .justify_center()
        .rounded(6.)
        .cursor(zgx::cursor::Cursor::Pointer)
        .text_color(token(TEXT_TERTIARY))
        .hover(|style| style.bg(token(OVERLAY_STRONG)))
        .tooltip("Fork from this message")
        .child(
            crate::icons::app_icon(crate::icons::IconName::Fork, 13.)
                .text_color(token(TEXT_TERTIARY)),
        )
        .on_click(move || (on_fork)(message_id.clone()))
}

/// Copy icon button: ghost-coloured until hover, then copies `content` via
/// the workspace-provided clipboard handler.
fn copy_button(id: String, content: String, on_copy: CopyHandler) -> View {
    row()
        .id(id)
        .shrink_0()
        .w(24.)
        .h(24.)
        .items_center()
        .justify_center()
        .rounded(6.)
        .cursor(zgx::cursor::Cursor::Pointer)
        .text_color(token(TEXT_TERTIARY))
        .hover(|style| style.bg(token(OVERLAY_STRONG)))
        .tooltip("Copy message")
        .child(
            crate::icons::app_icon(crate::icons::IconName::Copy, 13.)
                .text_color(token(TEXT_TERTIARY)),
        )
        .on_click(move || (on_copy)(content.clone()))
}
