//! Agent browser viewer: a tab switcher over the live picture of the chat's
//! server-side agent tab. View-only.

use std::time::Duration;

use console_core::{AgentBrowserTab, ConsoleClient};
use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::stream::BrowserStreamView;
use crate::primitives::{IconName, app_icon};
use crate::theme::Theme;

pub struct AgentBrowserViewer {
    tabs: Vec<AgentBrowserTab>,
    tab_id: Option<String>,
    picked_tab_id: Option<String>,
    stream: Entity<BrowserStreamView>,
}

/// The tab to show: the user's pick while it exists, else the agent's current
/// tab, else the first.
pub(super) fn shown_tab<'a>(
    tabs: &'a [AgentBrowserTab],
    picked: Option<&str>,
) -> Option<&'a AgentBrowserTab> {
    tabs.iter()
        .find(|tab| Some(tab.id.as_str()) == picked)
        .or_else(|| tabs.iter().find(|tab| tab.active))
        .or_else(|| tabs.first())
}

impl AgentBrowserViewer {
    pub fn new(client: ConsoleClient, session_id: String, cx: &mut Context<Self>) -> Self {
        let stream =
            cx.new(|cx| BrowserStreamView::new(client, session_id, Duration::from_millis(40), cx));
        Self {
            tabs: Vec::new(),
            tab_id: None,
            picked_tab_id: None,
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

    fn pick_tab(&mut self, tab_id: String, cx: &mut Context<Self>) {
        self.picked_tab_id = Some(tab_id);
        self.sync_shown_tab(cx);
    }

    fn sync_shown_tab(&mut self, cx: &mut Context<Self>) {
        self.tab_id =
            shown_tab(&self.tabs, self.picked_tab_id.as_deref()).map(|tab| tab.id.clone());
        let tab_id = self.tab_id.clone();
        self.stream
            .update(cx, |stream, cx| stream.set_tab(tab_id, cx));
        cx.notify();
    }

    fn render_tab_switcher(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.tabs.is_empty() {
            return div().into_any_element();
        }
        let mut row = div()
            .id("agent-browser-tabs")
            .flex_none()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .py(px(6.0))
            .bg(theme.surface)
            .border_b_1()
            .border_color(theme.border);
        for tab in &self.tabs {
            let is_current = self.tab_id.as_deref() == Some(tab.id.as_str());
            let label = if tab.title.trim().is_empty() {
                tab.url.clone()
            } else {
                tab.title.clone()
            };
            let label = if label.is_empty() {
                tab.id.clone()
            } else {
                label
            };
            let chip_id = tab.id.clone();
            row = row.child(
                div()
                    .id(gpui::ElementId::Name(chip_id.clone().into()))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(if is_current {
                        theme.raised.blend(theme.overlay_strong)
                    } else {
                        theme.raised
                    })
                    .hover(|style| style.bg(theme.raised.blend(theme.overlay_strong)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pick_tab(chip_id.clone(), cx);
                    }))
                    .child(app_icon(
                        IconName::Globe,
                        11.0,
                        if is_current {
                            theme.accent
                        } else {
                            theme.text_tertiary
                        },
                    ))
                    .child(
                        div()
                            .max_w(px(180.0))
                            .truncate()
                            .text_size(px(11.0))
                            .child(label),
                    ),
            );
        }
        row.into_any_element()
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
            .child(self.render_tab_switcher(theme, cx))
            .child(div().flex_1().min_h_0().w_full().child(picture))
    }
}
