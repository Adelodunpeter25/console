//! Agent browser viewer: the live picture of the server's active tab for this
//! chat, with a button to take control of it.

use std::time::Duration;

use console_core::{AgentBrowserTab, BrowserControl, BrowserStreamStatus, ConsoleClient};
use gpui::{
    AppContext, Context, ElementId, Entity, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, Styled, Subscription, Window, div, prelude::FluentBuilder,
    px,
};

use super::stream::BrowserStreamView;
use crate::common::input::{ComposerEvent, ComposerInput};
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

pub struct AgentBrowserViewer {
    tabs: Vec<AgentBrowserTab>,
    stream: Entity<BrowserStreamView>,
    /// Made the first time the user takes control, when there is a window.
    address: Option<(Entity<ComposerInput>, Subscription)>,
    /// The page address the field last followed.
    shown_url: String,
}

/// The server's active tab, which follows the agent.
pub(super) fn shown_tab(tabs: &[AgentBrowserTab]) -> Option<&AgentBrowserTab> {
    tabs.iter().find(|tab| tab.active).or_else(|| tabs.first())
}

impl AgentBrowserViewer {
    pub fn new(client: ConsoleClient, session_id: String, cx: &mut Context<Self>) -> Self {
        let stream =
            cx.new(|cx| BrowserStreamView::new(client, session_id, Duration::from_millis(16), cx));
        cx.observe(&stream, |_, _, cx| cx.notify()).detach();
        Self {
            tabs: Vec::new(),
            stream,
            address: None,
            shown_url: String::new(),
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
    fn address_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ComposerInput> {
        if let Some((input, _)) = &self.address {
            return input.clone();
        }
        let input = cx.new(|cx| {
            ComposerInput::new(window, cx)
                .search_field()
                .select_all_on_focus_click()
                .placeholder("Enter website address")
        });
        let stream = self.stream.clone();
        let subscription = cx.subscribe(&input, move |_, _, event: &ComposerEvent, cx| {
            if let ComposerEvent::Submit(text, _) = event {
                stream.read(cx).navigate("go", text);
            }
        });
        self.address = Some((input.clone(), subscription));
        input
    }

    /// The field follows the page, unless the user is typing in it.
    fn follow_page(
        &mut self,
        input: &Entity<ComposerInput>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let url = shown_tab(&self.tabs)
            .map(|tab| tab.url.clone())
            .unwrap_or_default();
        let typing = input.read(cx).focus().is_focused(window);
        if url != self.shown_url && !typing {
            self.shown_url = url.clone();
            input.update(cx, |input, cx| input.set_content(url, cx));
        }
    }

    fn nav_button(
        &self,
        id: &'static str,
        icon: IconName,
        kind: &'static str,
        theme: Theme,
    ) -> gpui::AnyElement {
        let stream = self.stream.clone();
        div()
            .id(ElementId::from(id))
            .flex_none()
            .size(px(26.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.0))
            .cursor_pointer()
            .hover(|style| style.bg(theme.raised))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                stream.read(cx).navigate(kind, "");
            })
            .child(app_icon(icon, 14.0, theme.text_secondary))
            .into_any_element()
    }

    fn control_bar(
        &mut self,
        control: BrowserControl,
        error: Option<String>,
        streaming: bool,
        pending: bool,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let (line, color, enabled) = match control {
            BrowserControl::You => (
                "You are in control. The agent waits until you hand back.",
                theme.text,
                true,
            ),
            BrowserControl::Other => ("Another device is in control.", theme.text_secondary, false),
            BrowserControl::Agent => (
                "Sign in or solve a check yourself.",
                theme.text_secondary,
                streaming,
            ),
        };
        let driving = control == BrowserControl::You;
        let enabled = enabled && !pending;
        let navigation = driving.then(|| {
            let input = self.address_input(window, cx);
            self.follow_page(&input, window, cx);
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(self.nav_button("agent-browser-back", IconName::ArrowLeft, "back", theme))
                .child(self.nav_button(
                    "agent-browser-forward",
                    IconName::ArrowRight,
                    "forward",
                    theme,
                ))
                .child(self.nav_button("agent-browser-reload", IconName::RotateCw, "reload", theme))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(26.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .bg(theme.raised)
                        .child(input),
                )
        });
        let stream = self.stream.clone();
        let button = div()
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
                        stream.hand_back(cx);
                    } else {
                        stream.take_control(cx);
                    }
                });
            })
            .child(match (pending, driving) {
                (true, true) => "Handing back…",
                (true, false) => "Taking control…",
                (false, true) => "Hand back",
                (false, false) => "Take control",
            });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(12.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(theme.border)
            .children(navigation)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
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
                    .child(button),
            )
            .into_any_element()
    }
}

impl Render for AgentBrowserViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let (control, error, streaming, pending) = {
            let stream = self.stream.read(cx);
            (
                stream.control(),
                stream.error().map(str::to_owned),
                stream.status() == BrowserStreamStatus::Streaming,
                stream.pending(),
            )
        };
        let bar = (!self.tabs.is_empty())
            .then(|| self.control_bar(control, error, streaming, pending, theme, window, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.surface)
            .children(bar)
            .child(div().flex_1().min_h_0().w_full().child(picture))
    }
}
