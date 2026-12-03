use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use super::change_chips::{
    LoadDiffHandler, OpenChangeHandler, ToggleChangesHandler, TurnChanges, turn_change_chips,
};
use super::markdown_helpers::assistant_ctx;
pub(crate) use super::markdown_helpers::render_selectable_markdown;
use crate::chat::image::{session_image_ref, session_image_state};
use crate::common::{InlineFileMention, InlineFileMentionText, attachment_image, copy_button};
use crate::markdown::render::{LinkHandler, MarkdownView, Palette, TranscriptSelection};
use crate::primitives::tooltip::Tooltip;
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;
use crate::utils::{format_message_time, format_tokens_per_second};

use super::ThinkingBlock;
use base64::Engine as _;
use console_core::{AssistantContentPart, ImageAttachment};
use gpui::{
    App, ElementId, FontWeight, IntoElement, ParentElement, RenderOnce, Styled, Window, div, img,
    prelude::*, px,
};

/// Find the next `pasted <N> lines` label (the friendly text a large-paste
/// mention writes into the prompt) bounded by whitespace. Returns its
/// byte range within `remaining`.
pub(crate) fn find_paste_label(remaining: &str) -> Option<(usize, usize)> {
    const PREFIX: &str = "pasted ";
    let mut from = 0;
    loop {
        let rel = remaining[from..].find(PREFIX)?;
        let start = from + rel;
        let before_ok = start == 0
            || remaining[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace());
        let mut end = start + PREFIX.len();
        let digits = remaining[end..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == ',')
            .map(|c| c.len_utf8())
            .sum::<usize>();
        end += digits;
        if before_ok
            && digits > 0
            && remaining[end..].starts_with(" lines")
            && (end + " lines".len() >= remaining.len()
                || remaining[end + " lines".len()..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_whitespace()))
        {
            return Some((start, end + " lines".len()));
        }
        from = start + PREFIX.len();
    }
}

/// A pasted upload's context file lives under the server's pastes dir
/// (`.../pastes/<session>/pasted-<ts>-<rand>.log|.txt`).
fn is_paste_path(path: &str) -> bool {
    path.contains("/pastes/")
        || Path::new(path)
            .file_name()
            .is_some_and(|n| n.to_str().is_some_and(|name| name.starts_with("pasted-")))
}

/// Keep the message as one flat string and return the ranges that should be
/// painted as file mentions. Separate flex children cannot wrap text around a
/// pill like the composer does.
pub(crate) fn message_text_with_mentions(
    content: &str,
    context_files: &[String],
) -> (String, Vec<InlineFileMention>) {
    // Build (label, path) pairs. Pastes are kept apart: their friendly
    // composer text is `pasted <N> lines`, which never matches the
    // basename, so they are detected by pattern and mapped in order.
    let mut pills: Vec<(String, String)> = Vec::new();
    let mut paste_paths: Vec<String> = Vec::new();
    for path in context_files {
        if is_paste_path(path) {
            paste_paths.push(path.clone());
        } else {
            let label = console_shared::composer::mentions::mention_label(path);
            pills.push((label, path.clone()));
        }
    }
    let mut next_paste = 0;

    let mut text = String::new();
    let mut mentions = Vec::new();
    let mut remaining = content;

    while !remaining.is_empty() {
        // Find the earliest label-or-path occurrence among all pills.
        let mut earliest: Option<(usize, usize, usize)> = None; // (match_start, match_end, pill_idx)
        let mut earliest_paste: Option<(usize, usize)> = None;
        if next_paste < paste_paths.len() {
            earliest_paste = find_paste_label(remaining);
        }
        for (pill_idx, (label, path)) in pills.iter().enumerate() {
            for needle in [label.as_str(), path.as_str()] {
                if needle.is_empty() {
                    continue;
                }
                let Some(pos) = remaining.find(needle) else {
                    continue;
                };
                // Must be surrounded by whitespace or string boundaries.
                let before_ok = pos == 0
                    || remaining[..pos]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_whitespace());
                let after_pos = pos + needle.len();
                let after_ok = after_pos >= remaining.len()
                    || remaining[after_pos..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_whitespace());

                if before_ok && after_ok {
                    // Prefer the earliest match; break ties with the longer
                    // needle so a full path wins over its bare filename.
                    let replace = match earliest {
                        None => true,
                        Some((start, end, _)) => {
                            pos < start || (pos == start && (after_pos - pos) > (end - start))
                        }
                    };
                    if replace {
                        earliest = Some((pos, after_pos, pill_idx));
                    }
                    break;
                }
            }
        }

        // A paste label only wins if it starts before the earliest pill.
        if let Some((pstart, pend)) = earliest_paste
            && earliest.is_none_or(|(start, _, _)| pstart < start)
        {
            if pstart > 0 {
                let prefix = &remaining[..pstart];
                if prefix.chars().all(char::is_whitespace) && text.is_empty() {
                } else if prefix.ends_with(|c: char| c.is_whitespace()) {
                    let trimmed = prefix.trim_end_matches(' ');
                    text.push_str(trimmed);
                    if !text.is_empty() && !text.ends_with('\n') {
                        text.push(' ');
                    }
                } else {
                    text.push_str(prefix);
                }
            }
            let label = &remaining[pstart..pend];
            let mention_start = text.len();
            text.push_str(label);
            mentions.push(InlineFileMention {
                range: mention_start..text.len(),
                path: paste_paths[next_paste].clone(),
            });
            next_paste += 1;
            remaining = &remaining[pend..];
            if remaining.starts_with("  ") {
                remaining = remaining.trim_start_matches(' ');
                if !remaining.is_empty() {
                    text.push(' ');
                }
            }
            continue;
        }

        match earliest {
            None => {
                text.push_str(remaining);
                break;
            }
            Some((start, end, pill_idx)) => {
                if start > 0 {
                    let prefix = &remaining[..start];
                    if prefix.chars().all(char::is_whitespace) && text.is_empty() {
                        // Mention at start of message: don't add leading whitespace
                    } else if prefix.ends_with(|c: char| c.is_whitespace()) {
                        let trimmed = prefix.trim_end_matches(' ');
                        text.push_str(trimmed);
                        if !text.is_empty() && !text.ends_with('\n') {
                            text.push(' ');
                        }
                    } else {
                        text.push_str(prefix);
                    }
                }
                let (label, path) = &pills[pill_idx];
                let mention_start = text.len();
                text.push_str(label);
                mentions.push(InlineFileMention {
                    range: mention_start..text.len(),
                    path: path.clone(),
                });
                remaining = &remaining[end..];
                if remaining.starts_with("  ") {
                    remaining = remaining.trim_start_matches(' ');
                    if !remaining.is_empty() {
                        text.push(' ');
                    }
                }
            }
        }
    }

    add_chat_ref_mentions(&text, &mut mentions);
    (text, mentions)
}

/// Chat refs sent before they were recorded as context paths have no metadata,
/// so find them in the text with the shared `$ref` rules.
fn add_chat_ref_mentions(text: &str, mentions: &mut Vec<InlineFileMention>) {
    let found: Vec<_> = console_shared::composer::mentions::parse_chat_refs(text)
        .into_iter()
        .filter(|found| {
            mentions
                .iter()
                .all(|m| m.range.end <= found.range.start || m.range.start >= found.range.end)
        })
        .map(|found| InlineFileMention {
            range: found.range,
            path: format!(
                "{}{}",
                console_shared::composer::mentions::CHAT_PATH_PREFIX,
                found.slug
            ),
        })
        .collect();
    mentions.extend(found);
}

/// File paths come from structured context metadata and are never guessed
/// from the message text on reload.
/// Invoked with the decoded image when the user clicks an image in a message,
/// opening the app's image preview modal.
type PreviewImageHandler = Rc<dyn Fn(Arc<gpui::Image>, &mut Window, &mut App) + 'static>;

fn selection_row_for_part(row: &str, part_index: usize) -> String {
    format!("{row}-part-{part_index}")
}

// `render_selectable_markdown` lives in `markdown_helpers` (A+B); kept
// re-exported here so existing `crate::chat::message_bubble::…` imports keep working.

// ─── User message ─────────────────────────────────────────────────────────────

/// Fold threshold for user message text: parity with mobile's 4-line fold,
/// scaled up since desktop lines hold ~2x the characters of a phone line.
const USER_FOLDED_LINES: usize = 8;
/// 8 lines at the bubble's 20px line height.
const USER_FOLDED_MAX_HEIGHT_PX: f32 = 8.0 * 20.0;
/// Conservative characters-per-line estimate for 14px text in the ~512px
/// message column (the bubble caps at 540px with 14px side padding).
const USER_FOLD_CHARS_PER_LINE: usize = 64;

/// Rough wrapped-line count for fold decisions (GPUI has no max-lines):
/// hard breaks plus length-based wrapping per segment.
pub fn estimated_text_lines(text: &str) -> usize {
    text.split('\n')
        .map(|line| {
            let wrapped = line.chars().count().div_ceil(USER_FOLD_CHARS_PER_LINE);
            wrapped.max(1)
        })
        .sum()
}

#[derive(IntoElement)]
pub struct UserMessageBubble {
    pub session_id: Option<String>,
    pub content: String,
    pub attachments: Vec<ImageAttachment>,
    pub annotations: Vec<console_core::BrowserElementAnnotation>,
    pub context_files: Vec<String>,
    pub created_at: Option<i64>,
    plan_mode: bool,
    source: Option<String>,
    selection: Option<TranscriptSelection>,
    selection_row: String,
    on_preview_image: Option<PreviewImageHandler>,
    expanded: bool,
    on_toggle_expand: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
}

impl UserMessageBubble {
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            session_id: None,
            content: content.into(),
            attachments: Vec::new(),
            annotations: Vec::new(),
            context_files: Vec::new(),
            created_at: None,
            plan_mode: false,
            source: None,
            selection: None,
            selection_row: "user-message".to_owned(),
            on_preview_image: None,
            expanded: false,
            on_toggle_expand: None,
        }
    }

    pub fn selection(mut self, selection: TranscriptSelection, row: impl Into<String>) -> Self {
        self.selection = Some(selection);
        self.selection_row = row.into();
        self
    }

    pub fn session_id(mut self, session_id: impl Into<String>) -> Self {
        self.session_id = Some(session_id.into());
        self
    }

    pub fn attachments(mut self, attachments: Vec<ImageAttachment>) -> Self {
        self.attachments = attachments;
        self
    }

    pub fn annotations(mut self, annotations: Vec<console_core::BrowserElementAnnotation>) -> Self {
        self.annotations = annotations;
        self
    }

    pub fn context_files(mut self, files: Vec<String>) -> Self {
        self.context_files = files;
        self
    }

    pub fn created_at(mut self, created_at: Option<i64>) -> Self {
        self.created_at = created_at;
        self
    }

    pub fn on_preview_image(mut self, handler: PreviewImageHandler) -> Self {
        self.on_preview_image = Some(handler);
        self
    }

    /// The prompt was sent in plan mode: the card carries the composer's stripes.
    pub fn plan_mode(mut self, plan_mode: bool) -> Self {
        self.plan_mode = plan_mode;
        self
    }

    /// Server-initiated turn source ("automation", "webhook").
    pub fn source(mut self, source: Option<String>) -> Self {
        self.source = source;
        self
    }

    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn on_toggle_expand(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_toggle_expand = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for UserMessageBubble {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        // Ref-backed attachments fetch as soon as the bubble is composed
        // (i.e. scrolled into the virtualized list), not during bootstrap.
        if let Some(session_id) = self.session_id.as_deref() {
            for attachment in &self.attachments {
                if let Some(ref_id) = session_image_ref(&attachment.data) {
                    session_image_state(session_id, ref_id, &attachment.mime_type, cx);
                }
            }
        }
        let group_name = format!("user-message-{}", self.selection_row);
        let copy_content = self.content.clone();
        let timestamp = format_message_time(self.created_at);

        let preview_handler = self.on_preview_image.clone();
        let source_badge = self.source.as_deref().and_then(|src| match src {
            "automation" => Some((IconName::Calendar, "Scheduled run")),
            "webhook" => Some((IconName::Zap, "Webhook event")),
            "" => None,
            other => Some((IconName::Bell, other)),
        });

        // Staged file comments ride the prompt as tagged blocks; show them as
        // chips like mentions instead of dumping the raw markup in the bubble.
        let (body_text, file_comments) =
            console_shared::composer::file_comments::split_file_comments(&self.content);
        let (message_text, mentions) = message_text_with_mentions(&body_text, &self.context_files);
        let has_text = !message_text.is_empty();
        let has_content = has_text || !file_comments.is_empty();
        let comment_chips = (!file_comments.is_empty()).then(|| {
            div()
                .max_w(px(540.0))
                .flex()
                .flex_row()
                .flex_wrap()
                .justify_end()
                .gap(px(6.0))
                .children(file_comments.iter().map(|comment| {
                    let name = Path::new(&comment.path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&comment.path);
                    let lines = comment.lines.replace('–', "-");
                    crate::common::file_mention_chip(
                        &comment.path,
                        format!("{name} +{lines}"),
                        theme,
                    )
                }))
        });
        // The bubble's text joins the transcript's selection registry, so
        // prompts are highlightable (and citable) like assistant replies.
        let on_image_click: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>> =
            preview_handler.clone().map(|on_preview| {
                let attachments = self.attachments.clone();
                Rc::new(move |number: usize, window: &mut Window, cx: &mut App| {
                    if let Some(image) = attachments
                        .get(number.wrapping_sub(1))
                        .and_then(attachment_image)
                    {
                        (on_preview)(image, window, cx);
                    }
                }) as Rc<dyn Fn(usize, &mut Window, &mut App)>
            });
        let message_text_element = match &self.selection {
            Some(selection) => InlineFileMentionText::new(message_text.clone(), mentions)
                .with_selection(
                    selection.clone(),
                    crate::markdown::selection::TextKey::new(
                        format!("{}-body", self.selection_row),
                        0,
                    ),
                ),
            None => InlineFileMentionText::new(message_text.clone(), mentions),
        };
        let message_text_element = match on_image_click {
            Some(handler) => message_text_element.on_image_click(handler),
            None => message_text_element,
        };
        let message_text_element = if self.attachments.is_empty() {
            message_text_element
        } else {
            let hover = _window.use_keyed_state(
                ElementId::Name(format!("user-image-hover-{}", self.selection_row).into()),
                cx,
                |_, _| crate::common::image_hover::ImageChipHover::default(),
            );
            message_text_element.image_hover(hover, self.attachments.clone())
        };
        // Long prompts fold to 8 lines with a Show more/less toggle inside the card,
        // mirroring mobile's 4-line fold.
        let foldable = has_text && estimated_text_lines(&message_text) > USER_FOLDED_LINES;
        let folded = foldable && !self.expanded;
        let expanded = self.expanded;
        let expand_toggle = if foldable {
            self.on_toggle_expand.clone()
        } else {
            None
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(3.0))
            .group(group_name.clone())
            // Message: image(s) pinned to the top, user bubble card below.
            .child(
                div()
                    .max_w(px(540.0))
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(px(8.0))
                    .when(!self.annotations.is_empty(), |element| {
                        element.child(
                            div().flex().flex_col().items_end().gap(px(6.0)).children(
                                self.annotations
                                    .iter()
                                    .cloned()
                                    .enumerate()
                                    .map(|(index, ann)| {
                                        let label =
                                            match (&ann.component_name, &ann.source_location) {
                                                (Some(c), Some(s)) => format!("<{c} />  •  {s}"),
                                                (Some(c), None) => format!("<{c} />"),
                                                (None, Some(s)) => s.clone(),
                                                (None, None) => {
                                                    console_shared::format::format_selector_label(
                                                        &ann.selector,
                                                    )
                                                }
                                            };
                                        let comment = ann.user_comment.trim().to_string();
                                        let chip_text = if comment.is_empty() {
                                            label.clone()
                                        } else {
                                            format!("{label}  \"{comment}\"")
                                        };
                                        let tooltip = if comment.is_empty() {
                                            label.clone()
                                        } else {
                                            format!("{label}\n{comment}")
                                        };
                                        let thumb =
                                            ann.screenshot_base64.as_ref().and_then(|b64| {
                                                let bytes =
                                                    base64::engine::general_purpose::STANDARD
                                                        .decode(b64)
                                                        .ok()?;
                                                if bytes.is_empty() {
                                                    return None;
                                                }
                                                Some(Arc::new(gpui::Image::from_bytes(
                                                    gpui::ImageFormat::Png,
                                                    bytes,
                                                )))
                                            });
                                        let on_preview = preview_handler.clone();
                                        let (chip_bg, chip_border, chip_text_color) =
                                            crate::common::file_mention_colors(theme);
                                        div()
                                            .flex()
                                            .flex_col()
                                            .items_end()
                                            .gap(px(4.0))
                                            .when_some(thumb, |column, image| {
                                                column.child(
                                                    div()
                                                        .id(ElementId::Name(
                                                            format!("user-annotation-{index}")
                                                                .into(),
                                                        ))
                                                        .size(px(80.0))
                                                        .rounded(px(9.0))
                                                        .overflow_hidden()
                                                        .border_1()
                                                        .border_color(theme.user_bubble_border)
                                                        .bg(theme.overlay)
                                                        .cursor_default()
                                                        // Letterbox rather than
                                                        // fill, so a tall element
                                                        // screenshot keeps its
                                                        // whole shape in the tile.
                                                        .child(
                                                            img(image.clone())
                                                                .size_full()
                                                                .object_fit(
                                                                    gpui::ObjectFit::Contain,
                                                                ),
                                                        )
                                                        .when_some(
                                                            on_preview,
                                                            |tile, on_preview| {
                                                                tile.on_click(
                                                                    move |_, window, cx| {
                                                                        (on_preview)(
                                                                            image.clone(),
                                                                            window,
                                                                            cx,
                                                                        );
                                                                        cx.stop_propagation();
                                                                    },
                                                                )
                                                            },
                                                        ),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("user-annotation-chip-{index}")
                                                            .into(),
                                                    ))
                                                    .max_w(px(540.0))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded(px(crate::common::FILE_MENTION_RADIUS))
                                                    .border_1()
                                                    .border_color(chip_border)
                                                    .bg(chip_bg)
                                                    .tooltip(Tooltip::text(tooltip))
                                                    .child(app_icon(
                                                        IconName::Inspector,
                                                        crate::common::FILE_MENTION_ICON_SIZE,
                                                        chip_text_color,
                                                    ))
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_size(px(12.5))
                                                            .text_color(chip_text_color)
                                                            .child(chip_text),
                                                    ),
                                            )
                                    }),
                            ),
                        )
                    })
                    .when(has_content, |element| {
                        element.child(
                            div()
                                .max_w(px(540.0))
                                .px(px(14.0))
                                .py(px(9.0))
                                .rounded(px(12.0))
                                .bg(theme.user_bubble)
                                .border_1()
                                .border_color(theme.user_bubble_border)
                                .flex()
                                .flex_col()
                                .when(self.plan_mode, |el| {
                                    el.child(
                                        crate::common::plan_mode_stripes(theme).rounded(px(11.0)),
                                    )
                                })
                                .when_some(source_badge, |el, (icon, label)| {
                                    el.child(
                                        div()
                                            .pb(px(4.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(app_icon(icon, 11.5, theme.accent))
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.accent)
                                                    .child(label.to_string()),
                                            ),
                                    )
                                })
                                .text_size(px(14.0))
                                .line_height(px(20.0))
                                .text_color(theme.text)
                                // Clip the text itself rather than the card, so the
                                // fold toggle below stays on the bubble's background.
                                .child(
                                    div()
                                        .when(folded, |el| {
                                            el.max_h(px(USER_FOLDED_MAX_HEIGHT_PX))
                                                .overflow_hidden()
                                        })
                                        .when_some(comment_chips, |el, chips| el.child(chips))
                                        .when(has_text, |el| el.child(message_text_element)),
                                )
                                .when_some(expand_toggle, |card, on_toggle| {
                                    card.child(
                                        div()
                                            .id(ElementId::Name(
                                                format!("toggle-user-fold-{}", self.selection_row)
                                                    .into(),
                                            ))
                                            .pt(px(4.0))
                                            .text_size(px(12.0))
                                            .text_color(theme.accent)
                                            .cursor_pointer()
                                            .on_click(move |_, window, cx| {
                                                (on_toggle)(window, cx);
                                                cx.stop_propagation();
                                            })
                                            .child(if expanded {
                                                "Show less"
                                            } else {
                                                "Show more"
                                            }),
                                    )
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .h(px(27.0))
                    .flex()
                    .items_center()
                    .gap(px(1.0))
                    .invisible()
                    .group_hover(group_name, |element| element.visible())
                    .when_some(timestamp, |element, timestamp| {
                        element.child(
                            div()
                                .px(px(4.0))
                                .text_size(px(11.5))
                                .text_color(theme.text_ghost)
                                .child(timestamp),
                        )
                    })
                    .child(copy_button(
                        format!("copy-user-message-{}", self.selection_row),
                        copy_content,
                        theme,
                        cx,
                    )),
            )
    }
}

// ─── Assistant message ────────────────────────────────────────────────────────

/// Fork handler: the server-assigned id of the assistant message to fork
/// through (inclusive).
pub type ForkHandler = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct AssistantMessageBubble {
    pub content_parts: Rc<[AssistantContentPart]>,
    pub is_streaming: bool,
    pub created_at: Option<i64>,
    /// Server-computed output throughput for this turn, already gated there.
    pub tok_per_sec: Option<f64>,
    content_for_copy: Option<gpui::SharedString>,
    fork_message_id: Option<String>,
    on_fork: Option<ForkHandler>,
    markdown_views: Vec<Option<Rc<RefCell<MarkdownView>>>>,
    selection: Option<TranscriptSelection>,
    selection_row: String,
    on_preview_image: Option<PreviewImageHandler>,
    thinking_expanded: Option<Rc<RefCell<HashSet<String>>>>,
    on_thinking_toggle: Option<Rc<dyn Fn(String, bool, &mut Window, &mut App) + 'static>>,
    link_handler: Option<LinkHandler>,
    /// Session working directory, for resolving workspace-relative image
    /// paths in markdown and `image` visual blocks.
    cwd: Option<String>,
    file_changes: Option<Rc<TurnChanges>>,
    on_open_change: Option<OpenChangeHandler>,
    load_diff: Option<LoadDiffHandler>,
    changes_expanded: bool,
    on_toggle_changes: Option<ToggleChangesHandler>,
}

impl AssistantMessageBubble {
    pub fn new(content_parts: Rc<[AssistantContentPart]>) -> Self {
        Self {
            content_parts,
            is_streaming: false,
            created_at: None,
            tok_per_sec: None,
            content_for_copy: None,
            fork_message_id: None,
            on_fork: None,
            markdown_views: Vec::new(),
            selection: None,
            selection_row: "assistant-message".to_owned(),
            on_preview_image: None,
            thinking_expanded: None,
            on_thinking_toggle: None,
            link_handler: None,
            cwd: None,
            file_changes: None,
            on_open_change: None,
            load_diff: None,
            changes_expanded: false,
            on_toggle_changes: None,
        }
    }

    pub fn changes_expanded(mut self, expanded: bool) -> Self {
        self.changes_expanded = expanded;
        self
    }

    pub fn on_toggle_changes(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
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

    pub fn load_diff(mut self, handler: Option<LoadDiffHandler>) -> Self {
        self.load_diff = handler;
        self
    }

    pub fn selection(mut self, selection: TranscriptSelection, row: impl Into<String>) -> Self {
        self.selection = Some(selection);
        self.selection_row = row.into();
        self
    }

    pub fn streaming(mut self, is_streaming: bool) -> Self {
        self.is_streaming = is_streaming;
        self
    }

    pub fn copy_content(mut self, content: gpui::SharedString) -> Self {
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

    pub fn markdown_views(
        mut self,
        markdown_views: Vec<Option<Rc<RefCell<MarkdownView>>>>,
    ) -> Self {
        self.markdown_views = markdown_views;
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

    pub fn on_preview_image(mut self, handler: PreviewImageHandler) -> Self {
        self.on_preview_image = Some(handler);
        self
    }

    pub fn thinking_expanded(mut self, expanded: Rc<RefCell<HashSet<String>>>) -> Self {
        self.thinking_expanded = Some(expanded);
        self
    }

    pub fn on_thinking_toggle(
        mut self,
        handler: impl Fn(String, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_thinking_toggle = Some(Rc::new(handler));
        self
    }

    pub fn link_handler(mut self, handler: Option<LinkHandler>) -> Self {
        self.link_handler = handler;
        self
    }

    pub fn cwd(mut self, cwd: Option<String>) -> Self {
        self.cwd = cwd.filter(|c| !c.is_empty());
        self
    }
}

impl RenderOnce for AssistantMessageBubble {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let content_for_copy = self.content_for_copy.unwrap_or_else(|| {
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
                .into()
        });
        let timestamp = format_message_time(self.created_at);
        let throughput = format_tokens_per_second(self.tok_per_sec);
        let group_name = format!("assistant-message-{}", self.selection_row);
        let palette = Palette::from_theme(&theme);
        let selection = self.selection.clone().unwrap_or_default();
        let markdown_views = self.markdown_views;
        let content_parts = self.content_parts;
        let is_streaming = self.is_streaming;
        let preview_handler = self.on_preview_image.clone();
        let thinking_expanded = self.thinking_expanded.clone();
        let on_thinking_toggle = self.on_thinking_toggle.clone();
        let link_handler = self.link_handler.clone();
        let cwd = self.cwd.clone();
        let file_changes = self.file_changes;
        let on_open_change = self.on_open_change;
        let load_diff = self.load_diff;
        // The in-flight message hides its own fork button: it has no
        // server-assigned id yet (`fork_message_id` is None until finalize),
        // so no extra streaming gate — a finalized message stays forkable
        // for the rest of the run.
        let fork_action = self.fork_message_id.zip(self.on_fork);
        let chips = file_changes.as_ref().and_then(|turn| {
            turn_change_chips(
                &self.selection_row,
                turn,
                self.changes_expanded,
                on_open_change,
                self.on_toggle_changes.clone(),
                load_diff,
                &theme,
                window,
                cx,
            )
        });

        // Coalesce content parts for display so reasoning precedes text and any
        // fragmented text parts (from mid-stream reasoning or legacy sessions)
        // merge into an unbroken markdown span.
        let mut coalesced_parts: Vec<AssistantContentPart> = Vec::new();
        for part in content_parts.iter() {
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
                AssistantContentPart::Text {
                    text,
                    thought_signature,
                } => {
                    if let Some(existing) = coalesced_parts.iter_mut().find_map(|p| match p {
                        AssistantContentPart::Text { text: t, .. } => Some(t),
                        _ => None,
                    }) {
                        existing.push_str(text);
                    } else {
                        coalesced_parts.push(AssistantContentPart::Text {
                            text: text.clone(),
                            thought_signature: thought_signature.clone(),
                        });
                    }
                }
                other => coalesced_parts.push(other.clone()),
            }
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .group(group_name.clone())
            .children(
                coalesced_parts
                    .iter()
                    .enumerate()
                    .map(|(index, part)| match part {
                        AssistantContentPart::Thinking { text } => {
                            let thinking_id = selection_row_for_part(&self.selection_row, index);
                            let collapsed = !thinking_expanded
                                .as_ref()
                                .is_some_and(|state| state.borrow().contains(&thinking_id));
                            let action_id = thinking_id.clone();
                            let on_toggle = on_thinking_toggle.clone();
                            let markdown_view = markdown_views
                                .get(index)
                                .and_then(Option::as_ref)
                                .cloned()
                                .unwrap_or_else(|| Rc::new(RefCell::new(MarkdownView::new())));
                            ThinkingBlock::new(thinking_id, text.clone(), collapsed)
                                .markdown_view(markdown_view)
                                .selection(selection.clone())
                                .streaming(is_streaming)
                                .link_handler(link_handler.clone())
                                .cwd(cwd.clone())
                                .on_toggle(move |expanded, window, cx| {
                                    if let Some(on_toggle) = &on_toggle {
                                        on_toggle(action_id.clone(), expanded, window, cx);
                                    }
                                })
                                .into_any_element()
                        }
                        AssistantContentPart::Text { text, .. } => {
                            let markdown_ctx = assistant_ctx(
                                selection_row_for_part(&self.selection_row, index),
                                &palette,
                                selection.clone(),
                                link_handler.clone(),
                                cwd.clone(),
                            );
                            render_selectable_markdown(
                                text,
                                markdown_views.get(index).and_then(Option::as_ref),
                                &markdown_ctx,
                                is_streaming,
                            )
                        }
                        // Tool calls are rendered in the user's grouped run activity,
                        // not inline in the assistant bubble. Keeping this branch empty
                        // also prevents the same call from appearing twice while a
                        // streamed turn is replaced by its persisted form.
                        AssistantContentPart::ToolCall { .. } => div().into_any_element(),
                        AssistantContentPart::Image { data, mime_type } => {
                            // Decode the payload; skip the part when the format is not
                            // supported by gpui rather than rendering a blank tile.
                            let decoded =
                                gpui::ImageFormat::from_mime_type(mime_type).and_then(|format| {
                                    base64::engine::general_purpose::STANDARD
                                        .decode(data)
                                        .ok()
                                        .map(|bytes| {
                                            let dims = crate::image_dimensions(&bytes);
                                            (Arc::new(gpui::Image::from_bytes(format, bytes)), dims)
                                        })
                                });
                            let Some((image, dims)) = decoded else {
                                return div().into_any_element();
                            };
                            let scale_factor = window.scale_factor();
                            let sized = dims.and_then(|(w, h)| {
                                if w == 0 || h == 0 {
                                    return None;
                                }
                                let lw = w as f32 / scale_factor;
                                let lh = h as f32 / scale_factor;
                                let s = (420.0 / lw).min(480.0 / lh).min(1.0);
                                Some((lw * s, lh * s))
                            });
                            let on_preview = preview_handler.clone();
                            div()
                                .id(ElementId::Name(format!("assistant-image-{index}").into()))
                                .max_w(px(420.0))
                                .rounded(px(8.0))
                                .overflow_hidden()
                                .border_1()
                                .border_color(theme.border)
                                .cursor_pointer()
                                .when_some(sized, |tile, (w, h)| tile.w(px(w)).h(px(h)))
                                .when_some(on_preview, |tile, on_preview| {
                                    let image = image.clone();
                                    tile.on_click(move |_, window, cx| {
                                        (on_preview)(image.clone(), window, cx);
                                        cx.stop_propagation();
                                    })
                                })
                                .child(match sized {
                                    Some(_) => {
                                        img(image).size_full().object_fit(gpui::ObjectFit::Contain)
                                    }
                                    None => img(image)
                                        .max_w(gpui::relative(1.0))
                                        .max_h(px(480.0))
                                        .object_fit(gpui::ObjectFit::ScaleDown),
                                })
                                .into_any_element()
                        }
                    }),
            )
            // The live working indicator (dots + "Working for Ns") is the
            // single streaming signal, rendered as the transcript's trailing
            // row — no per-bubble "Working…" here.
            // Footer: this turn's changed-file chips (always visible), then
            // time + copy (hover only).
            .child(
                div().flex().flex_col().gap(px(4.0)).children(chips).child(
                    div()
                        .h(px(27.0))
                        .flex()
                        .items_center()
                        .gap(px(1.0))
                        .invisible()
                        .group_hover(group_name, |element| element.visible())
                        .when_some(timestamp, |element, timestamp| {
                            element.child(
                                div()
                                    .px(px(4.0))
                                    .text_size(px(11.5))
                                    .text_color(theme.text_ghost)
                                    .child(timestamp),
                            )
                        })
                        .when_some(throughput, |element, throughput| {
                            element.child(
                                div()
                                    .px(px(4.0))
                                    .text_size(px(11.5))
                                    .text_color(theme.text_ghost)
                                    .child(throughput),
                            )
                        })
                        .when_some(fork_action, |element, (message_id, on_fork)| {
                            element.child(fork_button(message_id, on_fork, theme, cx))
                        })
                        .child(copy_button(
                            format!("copy-assistant-message-{}", self.selection_row),
                            content_for_copy,
                            theme,
                            cx,
                        )),
                ),
            )
    }
}

/// Fork icon button matching [`copy_button`]'s size and hover treatment.
/// Clicking forks the session through `message_id`; no clipboard involved.
fn fork_button(
    message_id: String,
    on_fork: ForkHandler,
    theme: Theme,
    _cx: &mut App,
) -> impl IntoElement {
    div()
        .id(ElementId::Name(
            format!("fork-assistant-message-{message_id}").into(),
        ))
        .size(px(27.0))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_default()
        .hover(|element| element.bg(theme.overlay_strong))
        .tooltip(Tooltip::text("Fork from this message"))
        .on_click(move |_, window, cx| {
            (on_fork)(message_id.clone(), window, cx);
            cx.stop_propagation();
        })
        .child(
            div()
                .size(px(14.0))
                .flex()
                .items_center()
                .justify_center()
                .child(app_icon(IconName::Fork, 14.0, theme.text_ghost)),
        )
}
