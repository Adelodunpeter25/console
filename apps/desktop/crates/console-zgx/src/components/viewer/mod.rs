//! File viewer components ported from the GPUI `console-ui` `viewer` module,
//! adapted to the zgx compose grammar: blocked panels, code and diff viewers,
//! file/image/markdown/log viewers, the media view and the review tab.
//!
//! Port-wide adaptations, forced by the compose API:
//! - GPUI handlers take `&mut Window, &mut App`; compose callbacks are plain
//!   closures, so the same handlers here are `Fn()` / `Fn(arg)`.
//! - Signals replace entities: selection and picker state are `Signal`s the
//!   host creates, and every internally owned signal is made inside a
//!   `component`.
//! - `View` is not `Clone`, so viewers that handed elements around in GPUI
//!   either build them per call or consume `self` (see `FileViewer::view`).
//! - The GPUI scrollbar and selection-input plumbing, editor-entity comment
//!   anchoring, and the macOS native webview host have no compose
//!   counterpart; the modules note what stands in for each.

pub mod blocked_panel;
pub mod code_viewer;
pub mod diff_viewer;
pub mod file_comment;
pub mod file_viewer;
pub mod image_preview;
pub mod logs_viewer;
pub mod markdown_viewer;
pub mod media_view;
pub mod review_tab;
pub mod svg;

#[allow(unused_imports)] // the facade is not wired up yet; the binary crate sees no users
pub use blocked_panel::BlockedFilePanel;
#[allow(unused_imports)] // the facade is not wired up yet; the binary crate sees no users
pub use code_viewer::{
    CHAR_WIDTH, CODE_LINE_HEIGHT, CODE_VIEWER_CONTEXT, CodePosition, CodeSelection, CodeViewer,
    CodeViewerLine, SelectionState, build_diff_lines, build_file_lines, floor_selection_range,
    select_all, selection_text,
};
#[allow(unused_imports)] // the facade is not wired up yet; the binary crate sees no users
pub use diff_viewer::{
    DIFF_LINE_HEIGHT, DiffViewer, EditorDiff, build_editor_diff, build_editor_diff_capped,
    build_editor_diff_capped_sized, build_editor_diff_from_parsed, build_editor_diff_sized,
    editor_diff_from_parsed, editor_diff_result, file_diff_block,
};
#[allow(unused_imports)] // the facade is not wired up yet; the binary crate sees no users
pub use file_comment::{FileCommentCard, FileCommentCardState};
#[allow(unused_imports)] // the facade is not wired up yet; the binary crate sees no users
pub use file_viewer::{FileCommentOverlay, FileViewer, file_path_header};
#[allow(unused_imports)] // the facade is not wired up yet; the binary crate sees no users
pub use image_preview::{
    ImageMeta, ImagePreview, SvgViewMode, format_bytes, image_dimensions, source_header,
    svg_source_header, view_header, view_mode_toggle,
};
#[allow(unused_imports)] // the facade is not wired up yet; the binary crate sees no users
pub use logs_viewer::{ESTIMATED_LOG_ROW_HEIGHT, LogsViewer};
#[allow(unused_imports)] // the facade is not wired up yet; the binary crate sees no users
pub use markdown_viewer::MarkdownViewer;
#[allow(unused_imports)] // the facade is not wired up yet; the binary crate sees no users
pub use media_view::{FileMediaView, MediaFileKind, media_page_html};
#[allow(unused_imports)] // the facade is not wired up yet; the binary crate sees no users
pub use review_tab::ReviewTab;

use zgx::{
    scene::Color,
    theme::{ColorToken, Themed, token},
};

const fn console_color(red: u8, green: u8, blue: u8, alpha: u8) -> Color {
    Color(red, green, blue, alpha)
}

/// `+` line colour and its translucent row wash, in place of the GPUI theme's
/// `success` / `diff_added_bg` (the zgx console theme exposes no diff tokens).
const DIFF_ADDED: Color = console_color(0x62, 0xC9, 0x87, 0xFF);
const DIFF_REMOVED: Color = console_color(0xE2, 0x72, 0x6A, 0xFF);
const DIFF_ADDED_BG: Color = console_color(0x62, 0xC9, 0x87, 0x26);
const DIFF_REMOVED_BG: Color = console_color(0xE2, 0x72, 0x6A, 0x26);

fn canvas() -> Themed<Color> {
    ColorToken(token("console.canvas")).into()
}

fn text_color_token() -> Themed<Color> {
    ColorToken(token("console.text")).into()
}

fn token_tertiary_color() -> Color {
    console_color(0x7D, 0x7D, 0x7D, 0xFF)
}

fn token_secondary_color() -> Color {
    console_color(0xA3, 0xA3, 0xA3, 0xFF)
}

fn token_accent_color() -> Color {
    console_color(0xE2, 0x79, 0x5B, 0xFF)
}

fn base_name(path: &str) -> String {
    match path.rfind('/') {
        Some(index) => path[index + 1..].to_owned(),
        None => path.to_owned(),
    }
}

fn short_parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(index) => path[..index].rsplit('/').next().unwrap_or("").to_owned(),
        None => String::new(),
    }
}
