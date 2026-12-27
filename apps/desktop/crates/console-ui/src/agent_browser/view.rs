//! Agent browser viewer: the live picture of the server's active tab for this
//! chat, with a button to take control of it.

use std::time::Duration;

use console_core::{AgentBrowserTab, BrowserControl, BrowserStreamStatus, ConsoleClient};
use gpui::{
    AppContext, Context, ElementId, Entity, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::stream::BrowserStreamView;
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

pub struct AgentBrowserViewer {
    tabs: Vec<AgentBrowserTab>,
    stream: Entity<BrowserStreamView>,
}

/// The server's active tab, which follows the agent.
pub(super) fn shown_tab(tabs: &[AgentBrowserTab]) -> Option<&AgentBrowserTab> {
    tabs.iter().find(|tab| tab.active).or_else(|| tabs.first())
}

impl AgentBrowserViewer {
    pub fn new(client: ConsoleClient, session_id: String, cx: &mut Context<Self>) -> Self {
        let stream =
            cx.new(|cx| BrowserStreamView::new(client, session_id, Duration::from_millis(40), cx));
        cx.observe(&stream, |_, _, cx| cx.notify()).detach();
        Self {
            tabs: Vec::new(),
            stream,
        }
    }

    pub fn set_client(&mut self, client: ConsoleClient, cx: &mut Context<Self>) {
        self.stream
            .update(cx, |stream, _| stream.set_client(client));
    }

    pub fn set_tabs(&mut self, tabs: Vec<AgentBrowserTab>, cx: &mut Context<Self>) {
        if self.tabs != tabs {
            self.tabs = tabs;
            self.sync_shown_tab(cx);
        }
    }

    fn sync_shown_tab(&mut self, cx: &mut Context<Self>) {
        let tab_id = shown_tab(&self.tabs).map(|tab| tab.id.clone());
        self.stream
            .update(cx, |stream, cx| stream.set_tab(tab_id, cx));
        cx.notify();
    }
}

impl AgentBrowserViewer {
    fn control_bar(
        &self,
        control: BrowserControl,
        error: Option<String>,
        streaming: bool,
        theme: Theme,
    ) -> gpui::AnyElement {
        let (line, color, label, enabled) = match control {
            BrowserControl::You => (
                "You are in control. The agent waits until you are done.",
                theme.text,
                "Done",
                true,
            ),
            BrowserControl::Other => (
                "Another device is in control.",
                theme.text_secondary,
                "Take control",
                false,
            ),
            BrowserControl::Agent => (
                "Sign in or solve a check yourself.",
                theme.text_secondary,
                "Take control",
                streaming,
            ),
        };
        let stream = self.stream.clone();
        let driving = control == BrowserControl::You;
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(12.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(color)
                            .child(line),
                    )
                    .children(error.map(|error| {
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.danger)
                            .child(error)
                    })),
            )
            .child(
                div()
                    .id(ElementId::from("agent-browser-control"))
                    .flex_none()
                    .px(px(12.0))
                    .py(px(5.0))
                    .rounded(px(8.0))
                    .border_1()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .when(driving, |el| {
                        el.bg(theme.accent)
                            .border_color(theme.accent)
                            .text_color(theme.on_inverse)
                    })
                    .when(!driving, |el| {
                        el.bg(theme.overlay)
                            .border_color(theme.border_strong)
                            .text_color(theme.text)
                    })
                    .when(enabled, |el| el.cursor_pointer())
                    .when(!enabled, |el| el.opacity(0.5))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        if !enabled {
                            return;
                        }
                        stream.update(cx, |stream, cx| {
                            if driving {
                                stream.give_back(cx);
                            } else {
                                stream.take_control(cx);
                            }
                        });
                    })
                    .child(label),
            )
            .into_any_element()
    }
}

impl Render for AgentBrowserViewer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let picture = if self.tabs.is_empty() {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .bg(theme.canvas)
                .child(app_icon(IconName::Globe, 28.0, theme.text_tertiary))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_tertiary)
                        .child("No browser tab is open in this chat yet."),
                )
                .into_any_element()
        } else {
            self.stream.clone().into_any_element()
        };
        let (control, error, streaming) = {
            let stream = self.stream.read(cx);
            (
                stream.control(),
                stream.error().map(str::to_owned),
                stream.status() == BrowserStreamStatus::Streaming,
            )
        };
        let bar =
            (!self.tabs.is_empty()).then(|| self.control_bar(control, error, streaming, theme));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.surface)
            .children(bar)
            .child(div().flex_1().min_h_0().w_full().child(picture))
    }
}
