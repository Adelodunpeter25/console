//! Renderer for workspace image visuals (`read_file`). Legacy chart/metric/table
//! specs show a compact fallback.

use console_core::{MediaKind, VisualArtifact, VisualBlock, VisualParse, parse_visual};
use gpui::{AnyElement, App, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px};

use crate::markdown::render::TranscriptSelection;
use crate::theme::Theme;

/// One card for a `VisualArtifact` (workspace image from `read_file`).
#[derive(IntoElement)]
pub struct VisualCard {
    artifact: VisualArtifact,
    session_id: Option<String>,
    #[allow(dead_code)]
    row: String,
    #[allow(dead_code)]
    selection: TranscriptSelection,
}

impl VisualCard {
    /// The chat the card belongs to, so ref-backed images fetch from its server.
    pub fn session_id(mut self, session_id: Option<String>) -> Self {
        self.session_id = session_id;
        self
    }

    pub fn new(
        row: impl Into<String>,
        artifact: VisualArtifact,
        selection: TranscriptSelection,
    ) -> Self {
        Self {
            artifact,
            session_id: None,
            row: row.into(),
            selection,
        }
    }
}

impl RenderOnce for VisualCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let body = match parse_visual(&self.artifact) {
            VisualParse::Ok(spec) => {
                let mut col = div().w_full().flex().flex_col().gap(px(8.0));
                if let Some(title) = spec.title.filter(|t| !t.trim().is_empty()) {
                    col = col.child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme.text)
                            .child(title.to_string()),
                    );
                }
                if let Some(subtitle) = spec.subtitle.filter(|s| !s.trim().is_empty()) {
                    col = col.child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(12.0))
                            .text_color(theme.text_secondary)
                            .child(subtitle.to_string()),
                    );
                }
                for block in spec.blocks {
                    match block {
                        VisualBlock::Image {
                            path,
                            alt,
                            ref_id,
                            mime_type,
                        } => {
                            let mut image = crate::chat::image::ChatImage::new(path, None)
                                .alt(alt.as_deref().map(str::to_owned))
                                .centered();
                            if let (Some(session), Some(ref_id)) =
                                (self.session_id.as_deref(), ref_id.as_deref())
                            {
                                image = image.session_ref(
                                    session.to_owned(),
                                    ref_id.to_owned(),
                                    mime_type.as_deref().unwrap_or("image/png"),
                                );
                            }
                            col = col.child(image);
                        }
                        VisualBlock::Media {
                            kind,
                            path,
                            label,
                            ..
                        } => {
                            let kind = match kind {
                                MediaKind::Pdf => "PDF",
                                MediaKind::Audio => "Audio",
                                MediaKind::Video => "Video",
                            };
                            let name = label
                                .as_deref()
                                .filter(|label| !label.trim().is_empty())
                                .unwrap_or_else(|| {
                                    path.rsplit(['/', '\\']).next().unwrap_or(path.as_ref())
                                });
                            col = col.child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(theme.border)
                                    .bg(theme.inset)
                                    .px(px(10.0))
                                    .py(px(8.0))
                                    .child(crate::primitives::file_type_icon(&path, 14.0))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme.text_secondary)
                                                    .child(kind.to_string()),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(12.5))
                                                    .text_color(theme.text)
                                                    .child(name.to_string()),
                                            ),
                                    ),
                            );
                        }
                    }
                }
                col.into_any_element()
            }
            VisualParse::Unsupported | VisualParse::Invalid => {
                fallback("Visual unavailable", theme)
            }
        };
        div()
            .w_full()
            .py(px(6.0))
            .px(px(4.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(body)
    }
}

fn fallback(message: &str, theme: Theme) -> AnyElement {
    div()
        .text_size(px(12.5))
        .text_color(theme.text_tertiary)
        .child(message.to_string())
        .into_any_element()
}
