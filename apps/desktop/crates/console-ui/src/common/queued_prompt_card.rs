//! Queued next-turn prompt card shown above the composer while a run is
//! active. Compact horizontal pill with inline Edit / Delete / Steer actions,
//! supporting a stack of multiple queued prompts.

use std::rc::Rc;

use console_core::{ImageAttachment, QueuedPrompt};
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, img, prelude::FluentBuilder, px,
};

use crate::chat::message_bubble::message_text_with_mentions;
use crate::common::{InlineFileMention, InlineFileMentionText, attachment_image, centered_stripe};
use crate::primitives::tooltip::Tooltip;
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

/// Mention-aware preview: cuts at the first line break or char limit and
/// drops mentions that no longer fit.
fn preview_with_mentions(
    text: &str,
    mut mentions: Vec<InlineFileMention>,
) -> (String, Vec<InlineFileMention>) {
    let trimmed = text.trim_start();
    let offset = text.len() - trimmed.len();
    let first_line_end = trimmed.find('\n').unwrap_or(trimmed.len());
    let has_more_lines = !trimmed[first_line_end..].trim().is_empty();
    let limit = if has_more_lines { 70 } else { 90 };
    let cut = trimmed[..first_line_end]
        .char_indices()
        .nth(limit)
        .map_or(first_line_end, |(i, _)| i);
    let truncated = cut < first_line_end;
    let end = offset + cut;
    mentions.retain_mut(|m| {
        if m.range.start < offset || m.range.end > end {
            return false;
        }
        m.range = (m.range.start - offset)..(m.range.end - offset);
        true
    });
    let mut preview = trimmed[..cut].trim_end().to_string();
    mentions.retain(|m| m.range.end <= preview.len());
    if truncated || has_more_lines {
        preview.push_str("...");
    }
    (preview, mentions)
}

pub fn queued_prompt_row(
    prompt: QueuedPrompt,
    on_edit: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    on_delete: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    on_steer: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    theme: Theme,
) -> impl IntoElement {
    let first_image = prompt.attachments.first().and_then(|attachment| {
        attachment_image(&ImageAttachment {
            data: attachment.data.clone(),
            mime_type: attachment.mime_type.clone(),
            path: None,
        })
    });
    let extra_attachments = prompt.attachments.len().saturating_sub(1);
    let show_attachment_icon = !prompt.attachments.is_empty() && first_image.is_none();
    let first_annotation = prompt.annotations.first();

    let (message_text, mentions) =
        message_text_with_mentions(&prompt.prompt, &prompt.context_files);
    let (display_text, mentions) = preview_with_mentions(&message_text, mentions);
    let edit_id = format!("queued-edit-{}", prompt.id);
    let delete_id = format!("queued-delete-{}", prompt.id);
    let steer_id = format!("queued-steer-{}", prompt.id);
    let edit_handler = on_edit.clone();
    let delete_handler = on_delete.clone();
    let steer_handler = on_steer.clone();

    div()
        .w_full()
        .max_w(px(728.0))
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .bg(theme.composer)
        .border_1()
        .border_color(theme.border_strong)
        .shadow_sm()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        // Left: attachment thumbnail (if any) + prompt text
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .when_some(first_image, |el, image| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .size(px(22.0))
                                    .rounded(px(5.0))
                                    .overflow_hidden()
                                    .bg(gpui::rgb(0x000000))
                                    .child(img(image).size_full()),
                            )
                            .when(extra_attachments > 0, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_tertiary)
                                        .child(format!("+{extra_attachments}")),
                                )
                            }),
                    )
                })
                .when_some(first_annotation, |el, ann| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .max_w(px(180.0))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(10.0))
                            .border_1()
                            .border_color(theme.border)
                            .text_size(px(10.5))
                            .text_color(theme.text_secondary)
                            .truncate()
                            .child(
                                ann.component_name
                                    .as_deref()
                                    .map(|c| c.to_string())
                                    .unwrap_or_else(|| {
                                        console_shared::format::format_selector_label(&ann.selector)
                                    }),
                            ),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .h(px(18.0))
                        .overflow_hidden()
                        .text_color(theme.text)
                        .child(InlineFileMentionText::new(display_text, mentions)),
                )
                .when(show_attachment_icon, |el| {
                    el.child(div().flex_shrink_0().child(app_icon(
                        IconName::Paperclip,
                        11.0,
                        theme.text_tertiary,
                    )))
                }),
        )
        // Right: Inline Action Buttons (Edit, Delete, Steer/Send)
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(2.0))
                // Edit (Pencil)
                .child(
                    div()
                        .id(edit_id)
                        .size(px(24.0))
                        .rounded(px(5.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .tooltip(Tooltip::text("Edit prompt"))
                        .when_some(edit_handler, |element, handler| {
                            element
                                .cursor_pointer()
                                .hover(|style| style.bg(theme.overlay))
                                .active(|style| style.bg(theme.overlay_strong))
                                .on_click(move |_, window, cx| {
                                    (handler)(window, cx);
                                })
                        })
                        .child(app_icon(IconName::Pencil, 12.0, theme.text_secondary)),
                )
                // Delete (Trash)
                .child(
                    div()
                        .id(delete_id)
                        .size(px(24.0))
                        .rounded(px(5.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .tooltip(Tooltip::text("Delete prompt"))
                        .when_some(delete_handler, |element, handler| {
                            element
                                .cursor_pointer()
                                .hover(|style| style.bg(theme.danger_soft))
                                .active(|style| style.bg(theme.danger_soft))
                                .on_click(move |_, window, cx| {
                                    (handler)(window, cx);
                                })
                        })
                        .child(app_icon(
                            IconName::TrashBinMinimalistic,
                            12.0,
                            theme.text_secondary,
                        )),
                )
                // Steer / Send Now (Arrow Up)
                .child(
                    div()
                        .id(steer_id)
                        .size(px(24.0))
                        .rounded(px(5.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .tooltip(Tooltip::text("Send now"))
                        .when_some(steer_handler, |element, handler| {
                            element
                                .cursor_pointer()
                                .hover(|style| style.bg(theme.overlay))
                                .active(|style| style.bg(theme.overlay_strong))
                                .on_click(move |_, window, cx| {
                                    (handler)(window, cx);
                                })
                        })
                        .child(app_icon(IconName::ArrowUp, 12.0, theme.text_secondary)),
                ),
        )
}

pub fn queued_prompt_card(
    prompt: QueuedPrompt,
    on_edit: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    on_delete: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    on_steer: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    theme: Theme,
) -> impl IntoElement {
    centered_stripe(
        queued_prompt_row(prompt, on_edit, on_delete, on_steer, theme),
        6.0,
    )
}

pub fn queued_prompts_stack(
    prompts: Vec<QueuedPrompt>,
    on_edit: Option<Rc<dyn Fn(String, &mut Window, &mut App) + 'static>>,
    on_delete: Option<Rc<dyn Fn(String, &mut Window, &mut App) + 'static>>,
    on_steer: Option<Rc<dyn Fn(String, &mut Window, &mut App) + 'static>>,
    theme: Theme,
) -> impl IntoElement {
    centered_stripe(
        div()
            .w_full()
            .max_w(px(728.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(prompts.into_iter().map(|prompt| {
                let prompt_id_edit = prompt.id.clone();
                let prompt_id_delete = prompt.id.clone();
                let prompt_id_steer = prompt.id.clone();

                let edit_cb = on_edit.as_ref().map(|cb| {
                    let cb = cb.clone();
                    Rc::new(move |window: &mut Window, cx: &mut App| {
                        (cb)(prompt_id_edit.clone(), window, cx);
                    }) as Rc<dyn Fn(&mut Window, &mut App)>
                });
                let delete_cb = on_delete.as_ref().map(|cb| {
                    let cb = cb.clone();
                    Rc::new(move |window: &mut Window, cx: &mut App| {
                        (cb)(prompt_id_delete.clone(), window, cx);
                    }) as Rc<dyn Fn(&mut Window, &mut App)>
                });
                let steer_cb = on_steer.as_ref().map(|cb| {
                    let cb = cb.clone();
                    Rc::new(move |window: &mut Window, cx: &mut App| {
                        (cb)(prompt_id_steer.clone(), window, cx);
                    }) as Rc<dyn Fn(&mut Window, &mut App)>
                });

                queued_prompt_row(prompt, edit_cb, delete_cb, steer_cb, theme)
            })),
        6.0,
    )
}
