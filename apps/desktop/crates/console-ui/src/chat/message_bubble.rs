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
use crate::primitives::menu::{ContextMenuHandle, MenuItem, context_menu_where};
use crate::primitives::tooltip::Tooltip;
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;
use crate::utils::{format_message_time, format_tokens_per_second};

use super::ThinkingBlock;
use console_core::{AssistantContentPart, ImageAttachment};
use gpui::{
    App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    Styled, Window, div, img, prelude::*, px,
};

/// Keep the message as one flat string and return the ranges that should be
/// painted as file mentions. Separate flex children cannot wrap text around a
/// pill like the composer does. The shared resolver also finds pasted uploads
/// and chat refs; this adapter only maps them onto the UI's chip type.
pub(crate) fn message_text_with_mentions(
    content: &str,
    context_files: &[String],
) -> (String, Vec<InlineFileMention>) {
    let (text, mentions) = console_shared::composer::bubble::resolve(content, context_files, false);
    (
        text,
        mentions
            .into_iter()
            .map(|mention| InlineFileMention {
                range: mention.range,
                path: mention.path,
            })
            .collect(),
    )
}

/// File paths come from structured context metadata and are never guessed
/// from the message text on reload.
/// Invoked with the decoded image when the user clicks an image in a message,
/// opening the app's image preview modal.
type PreviewImageHandler = Rc<dyn Fn(Arc<gpui::Image>, &mut Window, &mut App) + 'static>;

fn selection_row_for_part(row: &str, part_index: usize) -> String {
    format!("{row}-part-{part_index}")
}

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
    /// Server-resolved display text + mentions (loaded turns).
    pub display_text: Option<String>,
    pub mentions: Vec<console_core::MessageMention>,
    pub created_at: Option<i64>,
    plan_mode: bool,
    source: Option<String>,
    source_provider: Option<String>,
    selection: Option<TranscriptSelection>,
    selection_row: String,
    on_preview_image: Option<PreviewImageHandler>,
    expanded: bool,
    on_toggle_expand: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    link_handler: Option<LinkHandler>,
}

impl UserMessageBubble {
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            session_id: None,
            content: content.into(),
            attachments: Vec::new(),
            annotations: Vec::new(),
            context_files: Vec::new(),
            display_text: None,
            mentions: Vec::new(),
            created_at: None,
            plan_mode: false,
            source: None,
            source_provider: None,
            selection: None,
            selection_row: "user-message".to_owned(),
            on_preview_image: None,
            expanded: false,
            on_toggle_expand: None,
            link_handler: None,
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

    /// Server-resolved display text + mention chips (loaded turns).
    pub fn resolved(
        mut self,
        display_text: Option<String>,
        mentions: Vec<console_core::MessageMention>,
    ) -> Self {
        self.display_text = display_text;
        self.mentions = mentions;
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

    /// Provider of the session that sent an inter-session prompt.
    pub fn source_provider(mut self, provider: Option<String>) -> Self {
        self.source_provider = provider;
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

    pub fn link_handler(mut self, handler: Option<LinkHandler>) -> Self {
        self.link_handler = handler;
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
        let session_id = self.session_id.clone();
        const FROM_PREFIX: &str = "Message from ";
        let message_from_title = self
            .source
            .as_deref()
            .and_then(|src| src.strip_prefix(FROM_PREFIX))
            .filter(|title| !title.is_empty());
        // Server-initiated sources keep the small badge inside the bubble.
        let source_badge = self.source.as_deref().and_then(|src| match src {
            "automation" => Some((IconName::Calendar, "Scheduled run")),
            "webhook" => Some((IconName::Zap, "Webhook event")),
            "" => None,
            other if other.starts_with(FROM_PREFIX) => None,
            other => Some((IconName::Bell, other)),
        });

        // Loaded turns carry server-resolved display text + mentions:
        // file-comment blocks are stripped into chips and chip ranges are
        // precomputed. Live/optimistic messages resolve locally.
        let (message_text, mentions, file_comments): (
            String,
            Vec<InlineFileMention>,
            Vec<console_core::MessageMention>,
        ) = match &self.display_text {
            Some(display) => {
                let inline: Vec<InlineFileMention> = self
                    .mentions
                    .iter()
                    .filter(|m| m.kind.as_deref() != Some("file_comment"))
                    .map(|m| InlineFileMention {
                        range: (m.start as usize)..(m.end as usize),
                        path: m.path.clone(),
                    })
                    .collect();
                let comments: Vec<console_core::MessageMention> = self
                    .mentions
                    .iter()
                    .filter(|m| m.kind.as_deref() == Some("file_comment"))
                    .cloned()
                    .collect();
                (display.clone(), inline, comments)
            }
            None => {
                let (body_text, comments) =
                    console_shared::composer::file_comments::split_file_comments(&self.content);
                let (text, inline) = message_text_with_mentions(&body_text, &self.context_files);
                let comments = comments
                    .into_iter()
                    .map(|c| console_core::MessageMention {
                        path: c.path,
                        lines: Some(c.lines),
                        comment: Some(c.text),
                        kind: Some("file_comment".to_string()),
                        ..Default::default()
                    })
                    .collect();
                (text, inline, comments)
            }
        };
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
                    let lines = comment.lines.as_deref().unwrap_or("").replace('–', "-");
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
            Some(selection) => InlineFileMentionText::new(message_text.clone(), mentions.clone())
                .with_selection(
                    selection.clone(),
                    crate::markdown::selection::TextKey::new(
                        format!("{}-body", self.selection_row),
                        0,
                    ),
                ),
            None => InlineFileMentionText::new(message_text.clone(), mentions.clone()),
        };
        let message_text_element = match on_image_click {
            Some(handler) => message_text_element.on_image_click(handler),
            None => message_text_element,
        };
        let message_text_element = message_text_element.link_handler(self.link_handler.clone());
        let message_text_element = message_text_element.text_hover(_window.use_keyed_state(
            ElementId::Name(format!("user-text-hover-{}", self.selection_row).into()),
            cx,
            |_, _| crate::common::text_hover::TextChipHover::default(),
        ));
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

        // Right-click on a URL in the prompt: Copy URL / Open in browser.
        // Same pattern as FileLinkMenu: the hit closure maps the pointer to a
        // byte index in the laid-out text and records the URL it landed on;
        // the menu (built next frame) reads it back. The ranges here are
        // InlineFileMentionText's display-text offsets (mention spacers
        // included), matching its linkified runs.
        let message_text_element: gpui::AnyElement = {
            let menu_id: ElementId = ElementId::Name(format!("user-url-menu-{}", self.selection_row).into());
            let handle: ContextMenuHandle = _window
                .use_keyed_state(menu_id.clone(), cx, |_, cx| ContextMenuHandle::new(cx))
                .read(cx)
                .clone();
            let hit_target: Rc<RefCell<Option<String>>> = _window
                .use_keyed_state(
                    ElementId::Name(format!("user-url-menu-{}-target", self.selection_row).into()),
                    cx,
                    |_, _| Rc::<RefCell<Option<String>>>::default(),
                )
                .read(cx)
                .clone();
            let menu_links: Vec<(std::ops::Range<usize>, String)> =
                crate::common::file_mention_chip::bare_web_url_links(&message_text, &mentions);
            let layout_handle = message_text_element.layout_handle();
            let open_browser = self.link_handler.clone();
            let target_for_hit = hit_target.clone();
            let wrapper = div().child(message_text_element);
            if menu_links.is_empty() {
                wrapper.into_any_element()
            } else {
                        context_menu_where(
                            wrapper,
                            menu_id,
                            &handle,
                            move |position| {
                                let Some(layout) = layout_handle.borrow().clone() else {
                                    return false;
                                };
                                let index = layout.index_for_position(position).unwrap_or_else(|i| i);
                                let found = menu_links
                                    .iter()
                                    .find(|(range, _)| range.contains(&index))
                                    .map(|(_, url)| url.clone());
                                let hit = found.is_some();
                                *target_for_hit.borrow_mut() = found;
                                hit
                            },
                            move |_| {
                                let target_for_items = hit_target.clone();
                                let Some(url) = target_for_items.borrow().clone() else {
                                    return Vec::new();
                                };
                                let mut items = vec![MenuItem::new("Copy URL", {
                                    let url = url.clone();
                                    move |_, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(url.clone()));
                                    }
                                })
                                .icon(IconName::Copy.path())];
                                if let Some(open) = open_browser.clone() {
                                    items.push(
                                        MenuItem::new("Open in browser", move |window, cx| {
                                            open(&url, window, cx)
                                        })
                                        .icon(IconName::Globe.path()),
                                    );
                                }
                                items
                            },
                        )
            }
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(3.0))
            .group(group_name.clone())
            .when_some(message_from_title, |el, title| {
                el.child(
                    div()
                        .max_w(px(540.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(12.0))
                                .text_color(theme.text_ghost)
                                .child("Message from"),
                        )
                        .child(div().flex_none().child(match self.source_provider.as_deref() {
                            Some(provider) if !provider.is_empty() => {
                                match crate::primitives::provider_color_icon(provider, 14.0) {
                                    Some(logo) => logo.into_any_element(),
                                    None => crate::primitives::provider_app_icon(
                                        provider,
                                        14.0,
                                        crate::primitives::provider_color(&theme, provider),
                                    )
                                    .into_any_element(),
                                }
                            }
                            _ => app_icon(IconName::Sparkle, 14.0, theme.text_secondary)
                                .into_any_element(),
                        }))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text)
                                .child(title.to_string()),
                        ),
                )
            })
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
                                            label
                                        } else {
                                            format!("{label}\n{comment}")
                                        };
                                        let thumb = ann.screenshot_base64.as_ref().map(|b64| {
                                            crate::chat::image::annotation_images(
                                                session_id.as_deref(),
                                                b64,
                                                cx,
                                            )
                                        });
                                        let on_preview = preview_handler.clone();
                                        let (chip_bg, chip_border, chip_text_color) =
                                            crate::common::file_mention_colors(theme);
                                        div()
                                            .flex()
                                            .flex_col()
                                            .items_end()
                                            .gap(px(4.0))
                                            .when_some(thumb, |column, state| {
                                                let crate::chat::image::WorkspaceImageState::Ready { image: thumb, full: image, .. } = state else {
                                                    let text = match state {
                                                        crate::chat::image::WorkspaceImageState::Failed => "Image unavailable",
                                                        _ => "Loading…",
                                                    };
                                                    return column.child(crate::chat::image::image_notice(text, 80.0, 80.0, &theme));
                                                };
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
                                                            img(thumb)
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
    is_error: bool,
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
            is_error: false,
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

    pub fn is_error(mut self, is_error: bool) -> Self {
        self.is_error = is_error;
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
        let palette = if self.is_error {
            palette.with_text_color(theme.danger)
        } else {
            palette
        };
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
        let coalesced_parts = coalesce_parts(&content_parts);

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
                            let decoded =
                                crate::chat::image::cached_inline_image_state(data, mime_type);
                            let crate::chat::image::WorkspaceImageState::Ready {
                                image,
                                full,
                                dims,
                            } = decoded
                            else {
                                let text = match decoded {
                                    crate::chat::image::WorkspaceImageState::Failed => {
                                        "Image unavailable"
                                    }
                                    _ => "Loading…",
                                };
                                return crate::chat::image::image_notice(
                                    text, 240.0, 120.0, &theme,
                                );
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
                                    let full = full.clone();
                                    tile.on_click(move |_, window, cx| {
                                        (on_preview)(full.clone(), window, cx);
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
            // time + copy (hover only). Hidden while streaming.
            .when(!is_streaming, |element| {
                element.child(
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
            })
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

/// Display order for an assistant message: reasoning before text, and
/// fragmented text parts merged into one markdown span.
pub(crate) fn coalesce_parts(content_parts: &[AssistantContentPart]) -> Vec<AssistantContentPart> {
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
    coalesced_parts
}
