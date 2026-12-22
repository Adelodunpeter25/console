//! Agent browser viewer: the live picture of the server's active tab for this
//! chat. View-only.

use std::time::Duration;

use console_core::{AgentBrowserTab, ConsoleClient};
use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px,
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
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.surface)
            .child(div().flex_1().min_h_0().w_full().child(picture))
    }
}
