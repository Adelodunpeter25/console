//! Image and SVG preview viewer component for workspace tabs.

use std::{rc::Rc, sync::Arc};

use zgx::{compose::prelude::*, image::ImageData, scene::Color, svg::SvgData, theme::token};

use super::{canvas, text_color_token};

/// Preview / Source switch state, shared by the SVG and Markdown viewers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SvgViewMode {
    Preview,
    Source,
}

#[derive(Debug, Clone, Default)]
pub struct ImageMeta {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size_bytes: Option<u64>,
    pub mime_type: Option<String>,
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Sniff image dimensions from the byte header. The GPUI original delegated to
/// the `imagesize` crate, which the zgx crate does not depend on; this reads
/// the PNG, GIF, BMP and JPEG headers directly and gives up on anything else.
pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let be16 = |b: &[u8]| u16::from_be_bytes([b[0], b[1]]) as u32;
    let be32 = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let le16 = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]) as u32;
    match bytes {
        // PNG: IHDR width/height, big-endian, at offset 16.
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] if bytes.len() >= 24 => {
            Some((be32(&bytes[16..20]), be32(&bytes[20..24])))
        }
        // GIF: little-endian u16 width then height at offset 6.
        [b'G', b'I', b'F', ..] if bytes.len() >= 10 => {
            Some((le16(&bytes[6..8]), le16(&bytes[8..10])))
        }
        // BMP: little-endian i32 width then height at offset 18.
        [b'B', b'M', ..] if bytes.len() >= 26 => {
            let width = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
            let height =
                i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
            (width > 0).then(|| (width as u32, height))
        }
        // JPEG: walk the segment markers for the SOFn frame header.
        [0xFF, 0xD8, ..] => {
            let mut cursor = 2;
            while cursor + 9 <= bytes.len() {
                if bytes[cursor] != 0xFF {
                    return None;
                }
                let marker = bytes[cursor + 1];
                if marker == 0xD8 || (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
                    cursor += 2;
                    continue;
                }
                let length = be16(&bytes[cursor + 2..cursor + 4]) as usize;
                // SOF0-SOF15 except DHT (C4), JPG (C8) and DAC (CC).
                if (0xC0..=0xCF).contains(&marker)
                    && marker != 0xC4
                    && marker != 0xC8
                    && marker != 0xCC
                {
                    if cursor + 9 > bytes.len() {
                        return None;
                    }
                    return Some((
                        be16(&bytes[cursor + 7..cursor + 9]),
                        be16(&bytes[cursor + 5..cursor + 7]),
                    ));
                }
                cursor += 2 + length;
            }
            None
        }
        _ => None,
    }
}

/// Image and SVG preview for a workspace tab. The GPUI original held an
/// encoded `gpui::Image`; compose needs decoded RGBA (`ImageData`), and SVG
/// data renders through the native `svg()` view, so a preview holds one of
/// the two.
pub struct ImagePreview {
    path: String,
    image: ImageSource,
    meta: Option<ImageMeta>,
    is_svg: bool,
    svg_mode: SvgViewMode,
    on_toggle_svg_mode: Option<Rc<dyn Fn(SvgViewMode)>>,
    on_zoom: Option<Rc<dyn Fn()>>,
}

enum ImageSource {
    Pixels(Arc<ImageData>),
    Svg(Arc<SvgData>),
}

impl ImagePreview {
    pub fn new(path: impl Into<String>, image: Arc<ImageData>) -> Self {
        Self {
            path: path.into(),
            image: ImageSource::Pixels(image),
            meta: None,
            is_svg: false,
            svg_mode: SvgViewMode::Preview,
            on_toggle_svg_mode: None,
            on_zoom: None,
        }
    }

    pub fn new_svg(path: impl Into<String>, image: Arc<SvgData>) -> Self {
        Self {
            path: path.into(),
            image: ImageSource::Svg(image),
            meta: None,
            is_svg: true,
            svg_mode: SvgViewMode::Preview,
            on_toggle_svg_mode: None,
            on_zoom: None,
        }
    }

    pub fn meta(mut self, meta: ImageMeta) -> Self {
        self.meta = Some(meta);
        self
    }

    pub fn is_svg(mut self, is_svg: bool) -> Self {
        self.is_svg = is_svg;
        self
    }

    pub fn svg_mode(mut self, mode: SvgViewMode) -> Self {
        self.svg_mode = mode;
        self
    }

    pub fn on_toggle_svg_mode(mut self, handler: impl Fn(SvgViewMode) + 'static) -> Self {
        self.on_toggle_svg_mode = Some(Rc::new(handler));
        self
    }

    pub fn on_zoom(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_zoom = Some(Rc::new(handler));
        self
    }

    pub fn view(&self) -> View {
        let mut meta_parts = Vec::new();
        if let Some(meta) = &self.meta {
            if let (Some(w), Some(h)) = (meta.width, meta.height) {
                meta_parts.push(format!("{w} × {h} px"));
            }
            if let Some(bytes) = meta.size_bytes {
                meta_parts.push(format_bytes(bytes));
            }
            if let Some(mime) = &meta.mime_type {
                meta_parts.push(mime.clone());
            }
        }
        let meta_text = meta_parts.join("  •  ");

        let body = match &self.image {
            ImageSource::Pixels(pixels) => image(self.path.clone(), pixels.clone())
                .max_w_percent(100.)
                .max_h_percent(100.)
                .object_fit(ObjectFit::ScaleDown)
                .rounded(4.),
            ImageSource::Svg(data) => svg(self.path.clone(), data.clone())
                .max_w_percent(100.)
                .max_h_percent(100.)
                .rounded(4.),
        };

        let on_zoom = self.on_zoom.clone();
        column()
            .id(format!("image-preview-{}", self.path))
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .bg(canvas())
            .child(
                row()
                    .id("image-preview-header")
                    .h(32.)
                    .shrink_0()
                    .px(12.)
                    .bg(token("console.surface"))
                    .border_1()
                    .border_color(token("console.border"))
                    .items_center()
                    .justify_between()
                    .gap(8.)
                    .child(
                        text(meta_text)
                            .min_w(0.)
                            .truncate()
                            .text_size(11.)
                            .text_color(token("console.text_tertiary")),
                    )
                    .children(self.is_svg.then(|| {
                        view_mode_toggle(self.svg_mode, "svg-mode", self.on_toggle_svg_mode.clone())
                    })),
            )
            .child(
                column()
                    .id("image-preview-viewport")
                    .grow()
                    .min_h(0.)
                    .min_w(0.)
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .bg(token("console.chat"))
                    .p(24.)
                    .child(
                        // A flat underlay stands in for the GPUI transparency
                        // checkerboard: the compose port keeps dark images on
                        // transparent backgrounds visible without the grid.
                        column()
                            .id("image-preview-box")
                            .items_center()
                            .justify_center()
                            .rounded(4.)
                            .bg(Color(0, 0, 0, 32))
                            .when_some(on_zoom, |box_view, on_zoom| {
                                box_view
                                    .cursor(zgx::cursor::Cursor::Pointer)
                                    .on_click(move || on_zoom())
                            })
                            .child(body),
                    ),
            )
    }
}

/// Segmented Preview / Source switch shared by the SVG and Markdown viewers.
pub fn view_mode_toggle(
    mode: SvgViewMode,
    id: &'static str,
    on_toggle: Option<Rc<dyn Fn(SvgViewMode)>>,
) -> View {
    let segment = |label: &'static str, target: SvgViewMode| {
        let active = mode == target;
        let on_toggle = on_toggle.clone();
        div()
            .id(format!("{id}-{label}"))
            .px(8.)
            .py(2.)
            .rounded(3.)
            .text_size(11.)
            .font_weight(if active { 600 } else { 400 })
            .when(active, |style| {
                style
                    .bg(token("console.surface"))
                    .text_color(text_color_token())
            })
            .when(!active, |style| {
                style
                    .text_color(token("console.text_tertiary"))
                    .hover(|hover| hover.text_color(text_color_token()))
            })
            .on_click(move || {
                if let Some(on_toggle) = &on_toggle {
                    on_toggle(target);
                }
            })
            .child(label)
    };
    row()
        .id(format!("{id}-toggle"))
        .items_center()
        .bg(canvas())
        .border_1()
        .border_color(token("console.border"))
        .rounded(5.)
        .p(1.5)
        .gap(2.)
        .child(segment("Preview", SvgViewMode::Preview))
        .child(segment("Source", SvgViewMode::Source))
}

/// Header bar for a file shown in Source mode, with the switch back to Preview.
pub fn svg_source_header(on_toggle_svg_mode: Option<Rc<dyn Fn(SvgViewMode)>>) -> View {
    source_header("SVG Source", on_toggle_svg_mode)
}

pub fn source_header(title: &'static str, on_toggle: Option<Rc<dyn Fn(SvgViewMode)>>) -> View {
    view_header(title, SvgViewMode::Source, on_toggle)
}

/// Header bar with a title and the Preview / Source switch.
pub fn view_header(
    title: &'static str,
    mode: SvgViewMode,
    on_toggle: Option<Rc<dyn Fn(SvgViewMode)>>,
) -> View {
    row()
        .id(format!("{title}-header"))
        .h(32.)
        .shrink_0()
        .px(12.)
        .bg(token("console.surface"))
        .border_1()
        .border_color(token("console.border"))
        .items_center()
        .justify_between()
        .gap(8.)
        .child(
            text(title)
                .text_size(11.)
                .text_color(token("console.text_tertiary")),
        )
        .child(view_mode_toggle(mode, "view-mode", on_toggle))
}
