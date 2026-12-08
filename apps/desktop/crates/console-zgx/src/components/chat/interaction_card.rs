//! Ported from GPUI `console-ui/src/chat/interaction_card.rs`: the question
//! card the agent raises when it needs an answer — single- or multi-select
//! options, an approve/deny split layout, an optional custom answer input, and
//! skip/submit actions.

use std::collections::HashSet;
use std::rc::Rc;

use console_core::AskQuestionRequest;
use zgx::{
    compose::{View, prelude::*},
    reactive::Signal,
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::{
    ACCENT, BORDER, DANGER, OVERLAY, RAISED, SUCCESS, SURFACE, TEXT, TEXT_SECONDARY, TEXT_TERTIARY,
};

/// The question interaction card the agent raises when it needs an answer:
/// single- or multi-select options, an approve/deny split layout, an optional
/// custom answer input, and skip/submit actions.
pub struct QuestionInteractionCard {
    pub request: AskQuestionRequest,
    pub selected: HashSet<String>,
    pub custom_answer: String,
    pub custom_input: Option<Signal<String>>,
    pub is_last: bool,
    pub submitting: bool,
    on_answer: Rc<dyn Fn(serde_json::Value)>,
    on_select: Rc<dyn Fn(String)>,
    on_skip: Option<Rc<dyn Fn()>>,
}

impl QuestionInteractionCard {
    pub fn new(
        request: AskQuestionRequest,
        is_last: bool,
        submitting: bool,
        on_answer: impl Fn(serde_json::Value) + 'static,
    ) -> Self {
        Self {
            request,
            selected: HashSet::new(),
            custom_answer: String::new(),
            custom_input: None,
            is_last,
            submitting,
            on_answer: Rc::new(on_answer),
            on_select: Rc::new(|_| {}),
            on_skip: None,
        }
    }

    pub fn selected(mut self, selected: HashSet<String>) -> Self {
        self.selected = selected;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(String) + 'static) -> Self {
        self.on_select = Rc::new(handler);
        self
    }

    pub fn custom_input(mut self, input: Signal<String>) -> Self {
        self.custom_input = Some(input);
        self
    }

    pub fn custom_answer(mut self, answer: String) -> Self {
        self.custom_answer = answer;
        self
    }

    pub fn on_skip(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_skip = Some(Rc::new(handler));
        self
    }

    pub fn view(self) -> View {
        let req = self.request.clone();
        let is_multi = req.is_multi_select.unwrap_or(false);
        let options = req.options.clone().unwrap_or_default();
        let is_approve_deny = !is_multi
            && options.len() == 2
            && options
                .iter()
                .any(|o| o.eq_ignore_ascii_case("approve") || o.eq_ignore_ascii_case("allow"))
            && options
                .iter()
                .any(|o| o.eq_ignore_ascii_case("deny") || o.eq_ignore_ascii_case("decline"));
        let (positive_opt, negative_opt) = if is_approve_deny {
            if options[0].eq_ignore_ascii_case("approve")
                || options[0].eq_ignore_ascii_case("allow")
            {
                (options[0].clone(), options[1].clone())
            } else {
                (options[1].clone(), options[0].clone())
            }
        } else {
            (String::new(), String::new())
        };

        let has_answer = !self.custom_answer.is_empty() || !self.selected.is_empty();

        let mut card = column()
            .id(format!("question-card-{}", req.request_id))
            .w_full()
            .max_w(728.)
            .p(14.)
            .rounded(12.)
            .bg(token(SURFACE))
            .border_1()
            .border_color(token(ACCENT))
            .gap(10.)
            // Question header. The text gets `min_w` 0 + `grow` so long
            // questions wrap instead of bleeding past the card edge.
            .child(
                row()
                    .gap(8.)
                    .items_start()
                    .child(app_icon(IconName::ALargeSmall, 16.))
                    .child(
                        text(req.question.clone())
                            .grow()
                            .min_w(0.)
                            .text_wrap(true)
                            .text_size(13.)
                            .font_weight(600)
                            .text_color(token(TEXT)),
                    ),
            );

        if is_approve_deny {
            let on_answer = self.on_answer.clone();
            card = card.child(
                row()
                    .gap(8.)
                    .child(
                        option_button(&negative_opt, false, {
                            let on_answer = on_answer.clone();
                            let value = negative_opt.clone();
                            move || (on_answer)(serde_json::json!({ "answer": value }))
                        })
                        .border_color(token(DANGER)),
                    )
                    .child(
                        option_button(&positive_opt, true, {
                            let on_answer = on_answer.clone();
                            let value = positive_opt.clone();
                            move || (on_answer)(serde_json::json!({ "answer": value }))
                        })
                        .border_color(token(SUCCESS)),
                    ),
            );
        } else {
            let on_select = self.on_select.clone();
            let selected = self.selected.clone();
            let mut option_column = column().gap(6.);
            for (index, option) in options.iter().enumerate() {
                let checked = selected.contains(option);
                let on_select = on_select.clone();
                let option = option.clone();
                let option_label = option.clone();
                option_column = option_column.child(
                    row()
                        .id(format!("question-option-{index}"))
                        .w_full()
                        .gap(8.)
                        .px(10.)
                        .py(7.)
                        .rounded(8.)
                        .border_1()
                        .border_color(token(BORDER))
                        .bg(token(if checked { OVERLAY } else { RAISED }))
                        .hover(|style| style.bg(token(OVERLAY)))
                        .on_click(move || (on_select)(option.clone()))
                        .child(app_icon(
                            if is_multi {
                                IconName::Queue
                            } else {
                                IconName::Circle
                            },
                            14.,
                        ))
                        .child(
                            text(option_label)
                                .grow()
                                .min_w(0.)
                                .text_wrap(true)
                                .text_size(13.)
                                .text_color(token(TEXT)),
                        ),
                );
            }
            card = card.child(option_column);
        }

        if let Some(input) = self.custom_input.clone() {
            card = card.child(text_input("Custom answer", input));
        }

        let mut actions = row().gap(8.).justify_end();
        if req.skippable.unwrap_or(false) {
            let on_skip = self.on_skip.clone();
            actions = actions.child(
                text("Skip")
                    .id(format!("question-skip-{}", req.request_id))
                    .px(10.)
                    .py(6.)
                    .rounded(8.)
                    .border_1()
                    .border_color(token(BORDER))
                    .text_size(12.)
                    .text_color(token(TEXT_SECONDARY))
                    .hover(|style| style.bg(token(OVERLAY)))
                    .on_click(move || {
                        if let Some(on_skip) = &on_skip {
                            on_skip();
                        }
                    }),
            );
        }
        let on_answer = self.on_answer.clone();
        let custom_answer = self.custom_answer.clone();
        let selected = self.selected.clone();
        let label = if self.is_last { "Submit" } else { "Answer" };
        actions = actions.child(
            text(if self.submitting { "Sending…" } else { label })
                .id(format!("question-answer-{}", req.request_id))
                .px(10.)
                .py(6.)
                .rounded(8.)
                .bg(token(if has_answer { ACCENT } else { OVERLAY }))
                .text_size(12.)
                .font_weight(600)
                .text_color(token(if has_answer { SURFACE } else { TEXT_TERTIARY }))
                .on_click(move || {
                    if !has_answer {
                        return;
                    }
                    (on_answer)(serde_json::json!({
                        "answer": custom_answer,
                        "selected": selected,
                    }));
                }),
        );
        card = card.child(actions);
        card
    }
}

/// One option/answer push button used by [`QuestionInteractionCard`].
fn option_button(label: &str, positive: bool, on_click: impl Fn() + 'static) -> View {
    let _ = positive;
    text(label.to_owned())
        .px(12.)
        .py(7.)
        .rounded(8.)
        .border_1()
        .text_size(12.)
        .font_weight(600)
        .text_color(token(TEXT))
        .hover(|style| style.bg(token(OVERLAY)))
        .on_click(on_click)
}
