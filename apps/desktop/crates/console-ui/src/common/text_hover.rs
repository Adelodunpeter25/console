//! The scrollable text card shown above a pasted-text or file chip while the
//! pointer rests on it. The card stays open while the pointer is on the chip
//! or on the card, so a long text can be scrolled.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use console_shared::composer::mentions::{
    CHAT_PATH_PREFIX, IMAGE_PATH_PREFIX, MODEL_PATH_PREFIX, SKILL_PATH_PREFIX,
};
use gpui::{
    AnyElement, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::primitives::menu::{FloatingSurface, MenuAlign};
use crate::theme::Theme;
use crate::utils::FilePreviewKind;

const SHOW_DELAY: Duration = Duration::from_millis(300);
const HIDE_DELAY: Duration = Duration::from_millis(150);
const CARD_WIDTH: f32 = 520.0;
const CARD_MAX_HEIGHT: f32 = 260.0;
/// Only this many lines are built, so a huge file cannot stall the opening frame.
const MAX_LINES: usize = 400;

/// Whether a chip with this mention path gets a text card.
pub(crate) fn previewable(path: &str) -> bool {
    if [
        CHAT_PATH_PREFIX,
        IMAGE_PATH_PREFIX,
        SKILL_PATH_PREFIX,
        MODEL_PATH_PREFIX,
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
        || path.ends_with('/')
        || path.ends_with('\\')
    {
        return false;
    }
    is_image(path)
        || path.starts_with("pending-paste:")
        || path.contains("/pastes/")
        || matches!(
            FilePreviewKind::from_path(path),
            FilePreviewKind::Text | FilePreviewKind::Markdown
        )
}

fn is_image(path: &str) -> bool {
    FilePreviewKind::from_path(path) == FilePreviewKind::RasterImage
}

/// The open card for whichever chip is shown: a thumbnail for an image file,
/// the scrollable text for anything else.
pub(crate) fn open_card(
    state: &Entity<TextChipHover>,
    rect_for: impl FnOnce(&str) -> Option<gpui::Bounds<gpui::Pixels>>,
    theme: Theme,
    cx: &mut gpui::App,
) -> Option<AnyElement> {
    let path = state.read(cx).shown.clone()?;
    if !is_image(&path) {
        return state.read(cx).card(state.clone(), rect_for, theme);
    }
    let rect = rect_for(&path)?;
    match crate::image::workspace_image_state(&path, cx)? {
        crate::image::WorkspaceImageState::Ready { image, dims, .. } => Some(
            super::image_hover::image_hover_card(image, dims, rect, theme),
        ),
        crate::image::WorkspaceImageState::Loading => {
            Some(state.read(cx).note_card("Loading…", rect, theme))
        }
        crate::image::WorkspaceImageState::Failed => {
            Some(state.read(cx).note_card("Preview unavailable", rect, theme))
        }
    }
}

#[derive(Default)]
pub(crate) struct TextChipHover {
    chip: Option<String>,
    card: bool,
    shown: Option<String>,
    generation: u64,
    /// `None` means the read failed.
    cache: HashMap<String, Option<Arc<str>>>,
    loading: HashSet<String>,
}

impl TextChipHover {
    /// Hold text the app already has (a composer paste not yet uploaded).
    pub fn preload(&mut self, path: &str, text: &str) {
        self.cache.insert(path.to_string(), Some(Arc::from(text)));
    }

    pub fn hover_chip(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        if self.chip == path {
            return;
        }
        self.chip = path;
        self.retarget(cx);
    }

    pub fn hover_card(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.card != on {
            self.card = on;
            self.retarget(cx);
        }
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.shown.is_some() || self.chip.is_some() {
            self.chip = None;
            self.card = false;
            self.shown = None;
            self.generation += 1;
            cx.notify();
        }
    }

    fn retarget(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let target = self
            .chip
            .clone()
            .or_else(|| self.card.then(|| self.shown.clone()).flatten());
        if target == self.shown {
            return;
        }
        let delay = if target.is_some() {
            SHOW_DELAY
        } else {
            HIDE_DELAY
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |s, cx| {
                if s.generation == generation {
                    s.shown = target.clone();
                    if let Some(path) = target {
                        s.load(path, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn load(&mut self, path: String, cx: &mut Context<Self>) {
        if self.cache.contains_key(&path) || !self.loading.insert(path.clone()) {
            return;
        }
        let Some(fs) = crate::chat::workspace_fs() else {
            self.loading.remove(&path);
            self.cache.insert(path, None);
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let read_path = path.clone();
        tokio::spawn(async move {
            let _ = tx.send(fs.read_file(&read_path).await.ok().map(|f| f.content));
        });
        cx.spawn(async move |this, cx| {
            let text = rx.await.ok().flatten();
            let _ = this.update(cx, |s, cx| {
                s.loading.remove(&path);
                s.cache.insert(path, text.map(Arc::from));
                cx.notify();
            });
        })
        .detach();
    }

    fn note_card(&self, note: &str, chip: gpui::Bounds<gpui::Pixels>, theme: Theme) -> AnyElement {
        let card = div()
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(10.0))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border_strong)
            .text_size(px(12.0))
            .text_color(theme.text_tertiary)
            .child(note.to_string());
        FloatingSurface::new(
            card.into_any_element(),
            chip,
            MenuAlign::AboveLeft,
            px(6.0),
            px(8.0),
        )
        .into_any_element()
    }

    /// The open card over the chip rect `rect_for` finds for the shown path.
    pub fn card(
        &self,
        this: Entity<Self>,
        rect_for: impl FnOnce(&str) -> Option<gpui::Bounds<gpui::Pixels>>,
        theme: Theme,
    ) -> Option<AnyElement> {
        let path = self.shown.as_deref()?;
        let rect = rect_for(path)?;
        let body = match self.cache.get(path) {
            None => div()
                .px(px(8.0))
                .py(px(6.0))
                .text_size(px(12.0))
                .text_color(theme.text_tertiary)
                .child("Loading…")
                .into_any_element(),
            Some(None) => div()
                .px(px(8.0))
                .py(px(6.0))
                .text_size(px(12.0))
                .text_color(theme.text_tertiary)
                .child("Preview unavailable")
                .into_any_element(),
            Some(Some(text)) => {
                let total = text.lines().count();
                let mut lines: Vec<AnyElement> = text
                    .lines()
                    .take(MAX_LINES)
                    .map(|line| {
                        div()
                            .whitespace_nowrap()
                            .child(if line.is_empty() {
                                " ".to_string()
                            } else {
                                line.to_string()
                            })
                            .into_any_element()
                    })
                    .collect();
                if total > MAX_LINES {
                    lines.push(
                        div()
                            .pt(px(4.0))
                            .text_color(theme.text_tertiary)
                            .child(format!("Showing the first {MAX_LINES} of {total} lines"))
                            .into_any_element(),
                    );
                }
                div()
                    .id("text-chip-hover-scroll")
                    .max_h(px(CARD_MAX_HEIGHT))
                    .overflow_scroll()
                    .px(px(8.0))
                    .py(px(6.0))
                    .font_family(crate::markdown::render::MONO_FAMILY)
                    .text_size(px(12.0))
                    .text_color(theme.text)
                    .children(lines)
                    .into_any_element()
            }
        };
        let card = div()
            .id("text-chip-hover-card")
            .occlude()
            .w(px(CARD_WIDTH))
            .rounded(px(10.0))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border_strong)
            .shadow_lg()
            .overflow_hidden()
            .on_hover(move |hovered, _, cx| {
                this.update(cx, |s, cx| s.hover_card(*hovered, cx));
            })
            .child(body);
        Some(
            FloatingSurface::new(
                card.into_any_element(),
                rect,
                MenuAlign::AboveLeft,
                px(6.0),
                px(8.0),
            )
            .into_any_element(),
        )
    }
}

/// Close the card when the wheel turns anywhere but over the card itself.
pub(crate) fn dismiss_on_scroll(window: &mut Window, state: Entity<TextChipHover>) {
    window.on_mouse_event(move |_: &gpui::ScrollEvent, phase, _window, cx| {
        if phase == gpui::DispatchPhase::Bubble && !state.read(cx).card {
            state.update(cx, |s, cx| s.dismiss(cx));
        }
    });
}
