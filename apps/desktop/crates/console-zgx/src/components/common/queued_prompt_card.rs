use super::*;

/// Mention-aware preview: cuts at the first line break or char limit and drops
/// mentions that no longer fit.
fn preview_with_mentions(
    text: &str,
    mut mentions: Vec<(std::ops::Range<usize>, String)>,
) -> (String, Vec<(std::ops::Range<usize>, String)>) {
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
    mentions.retain_mut(|(range, _)| {
        if range.start < offset || range.end > end {
            return false;
        }
        *range = (range.start - offset)..(range.end - offset);
        true
    });
    let mut preview = trimmed[..cut].trim_end().to_string();
    mentions.retain(|(range, _)| range.end <= preview.len());
    if truncated || has_more_lines {
        preview.push_str("...");
    }
    (preview, mentions)
}

pub fn queued_prompt_row(
    prompt: QueuedPrompt,
    on_edit: Option<Action>,
    on_delete: Option<Action>,
    on_steer: Option<Action>,
) -> View {
    let extra_attachments = prompt.attachments.len().saturating_sub(1);
    let show_attachment_icon = !prompt.attachments.is_empty();
    // The GPUI version also showed the first attachment thumbnail and browser
    // annotations; both come from chat-layer state that has not been ported,
    // so the row keeps the text plus the paperclip marker.
    let (message_text, _mentions) = (prompt.prompt.clone(), Vec::new());
    let (display_text, _mentions) = preview_with_mentions(&message_text, _mentions);

    row()
        .w_full()
        .max_w(728.)
        .px(12.)
        .py(8.)
        .rounded(8.)
        .bg(token("console.surface"))
        .border(1.)
        .border_color(token("console.border"))
        .items_center()
        .justify_between()
        .gap(10.)
        .child(
            row()
                .grow()
                .min_w(0.)
                .items_center()
                .gap(8.)
                .child(
                    text(display_text)
                        .grow()
                        .min_w(0.)
                        .text_size(13.)
                        .line_height(18.)
                        .h(18.)
                        .overflow_hidden()
                        .text_color(token("console.text")),
                )
                .when(show_attachment_icon, |el| {
                    el.child(
                        row()
                            .shrink_0()
                            .text_color(token("console.text_tertiary"))
                            .child(app_icon(IconName::Paperclip, 11.)),
                    )
                    .when(extra_attachments > 0, |el| {
                        el.child(
                            text(format!("+{extra_attachments}"))
                                .shrink_0()
                                .text_size(11.)
                                .text_color(token("console.text_tertiary")),
                        )
                    })
                }),
        )
        .child(
            row()
                .shrink_0()
                .items_center()
                .gap(2.)
                .child(icon_button(
                    "queued-edit",
                    "Edit prompt",
                    IconName::Pencil,
                    on_edit,
                ))
                .child(icon_button(
                    "queued-delete",
                    "Delete prompt",
                    IconName::TrashBinMinimalistic,
                    on_delete,
                ))
                .child(icon_button(
                    "queued-steer",
                    "Send now",
                    IconName::ArrowUp,
                    on_steer,
                )),
        )
}

/// A 24px icon button used by the queued card and the pill popovers.
fn icon_button(id: &str, tip: &str, icon: IconName, handler: Option<Action>) -> View {
    let mut button = row()
        .id(id)
        .w(24.)
        .h(24.)
        .rounded(5.)
        .shrink_0()
        .items_center()
        .justify_center()
        .text_color(token("console.text_secondary"))
        .tooltip(tip);
    if let Some(handler) = handler {
        button = button
            .hover(|style| style.bg(token("console.overlay")))
            .on_click(move || handler());
    }
    button.child(app_icon(icon, 12.))
}

pub fn queued_prompt_card(
    prompt: QueuedPrompt,
    on_edit: Option<Action>,
    on_delete: Option<Action>,
    on_steer: Option<Action>,
) -> View {
    centered_stripe(queued_prompt_row(prompt, on_edit, on_delete, on_steer), 6.)
}

pub fn queued_prompts_stack(
    prompts: Vec<QueuedPrompt>,
    on_edit: Option<StringAction>,
    on_delete: Option<StringAction>,
    on_steer: Option<StringAction>,
) -> View {
    centered_stripe(
        column()
            .w_full()
            .max_w(728.)
            .gap(6.)
            .children(prompts.into_iter().map(|prompt| {
                let id = prompt.id.clone();
                fn wrap(id: &String, cb: &Option<StringAction>) -> Option<Action> {
                    let id = id.clone();
                    cb.clone().map(move |cb| {
                        let id = id.clone();
                        Rc::new(move || cb(id.clone())) as Action
                    })
                }
                queued_prompt_row(
                    prompt,
                    wrap(&id, &on_edit),
                    wrap(&id, &on_delete),
                    wrap(&id, &on_steer),
                )
            })),
        6.,
    )
}
