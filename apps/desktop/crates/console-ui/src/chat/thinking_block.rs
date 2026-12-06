use std::cell::RefCell;
use std::rc::Rc;

use super::markdown_helpers::{assistant_ctx, render_selectable_markdown};
use crate::markdown::render::{LinkHandler, MarkdownView, Palette, TranscriptSelection};
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;
use gpui::{
    App, ElementId, FontWeight, IntoElement, ParentElement, RenderOnce, Styled, Window, div,
    prelude::*, px,
};

fn thinking_preview(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        if out.len() >= 160 {
            break;
        }
    }
    out
}

/// A collapsible assistant reasoning section.
///
/// The caller owns the disclosure state so it survives transcript
/// virtualization. This component only renders the stable header/content pair
/// and reports the requested expanded state when the header is clicked.
#[derive(IntoElement)]
pub struct ThinkingBlock {
    id: String,
    text: String,
    collapsed: bool,
    markdown_view: Option<Rc<RefCell<MarkdownView>>>,
    selection: TranscriptSelection,
    is_streaming: bool,
    on_toggle: Option<Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>>,
    link_handler: Option<LinkHandler>,
    cwd: Option<String>,
}

impl ThinkingBlock {
    pub fn new(id: impl Into<String>, text: impl Into<String>, collapsed: bool) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            collapsed,
            markdown_view: None,
            selection: TranscriptSelection::default(),
            is_streaming: false,
            on_toggle: None,
            link_handler: None,
            cwd: None,
        }
    }

    pub fn markdown_view(mut self, view: Rc<RefCell<MarkdownView>>) -> Self {
        self.markdown_view = Some(view);
        self
    }

    pub fn selection(mut self, selection: TranscriptSelection) -> Self {
        self.selection = selection;
        self
    }

    pub fn streaming(mut self, streaming: bool) -> Self {
        self.is_streaming = streaming;
        self
    }

    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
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

impl RenderOnce for ThinkingBlock {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        // Reasoning is secondary content — paint it a step quieter than the
        // assistant's answer text.
        let mut palette = Palette::from_theme(&theme);
        palette.text = theme.text_secondary;
        let markdown_ctx = assistant_ctx(
            self.id.clone(),
            &palette,
            self.selection,
            self.link_handler,
            self.cwd,
        );
        let collapsed = self.collapsed;
        let on_toggle = self.on_toggle;
        let id = self.id;
        let preview = if collapsed {
            thinking_preview(&self.text)
        } else {
            String::new()
        };
        let has_preview = !preview.is_empty();
        let text = self.text;
        let markdown_view = self.markdown_view;
        let is_streaming = self.is_streaming;
        let header_id = format!("thinking-header-{id}");
        let block_id = format!("thinking-{id}");
        let hover_group: gpui::SharedString = format!("thinking-hover-{id}").into();
        let chevron = if collapsed {
            IconName::ChevronRight
        } else {
            IconName::ChevronUp
        };

        let header = div()
            .id(ElementId::Name(header_id.into()))
            .group(hover_group.clone())
            .w_full()
            .min_h(px(18.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(2.0))
            .py(px(3.0))
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                if let Some(on_toggle) = &on_toggle {
                    on_toggle(collapsed, window, cx);
                }
            })
            .child(
                div()
                    .relative()
                    .size(px(12.0))
                    .flex_none()
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .group_hover(hover_group.clone(), |s| s.opacity(0.0))
                            .child(app_icon(IconName::Brain, 12.0, theme.accent)),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .opacity(0.0)
                            .group_hover(hover_group, |s| s.opacity(1.0))
                            .child(app_icon(chevron, 12.0, theme.text_tertiary)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text_secondary)
                    .child(if is_streaming { "Thinking" } else { "Thought" }),
            )
            .when(collapsed && has_preview, |element| {
                element.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(theme.text_ghost)
                        .child(preview),
                )
            });

        div()
            .id(ElementId::Name(block_id.into()))
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(header)
            .when(!collapsed, |element| {
                element.child(div().pl(px(18.0)).child(render_selectable_markdown(
                    &text,
                    markdown_view.as_ref(),
                    &markdown_ctx,
                    is_streaming,
                )))
            })
    }
}
