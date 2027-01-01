//! [`BlockTree`] → GPUI elements.
//!
//! Two properties drive every decision here.
//!
//! **One shaped element per block.** A paragraph becomes a single
//! [`StyledText`] over one flat string with `TextRun`s for its inline styles —
//! not one element per line, and not an element per styled span. Layout cost
//! per block is therefore one measured-layout node and one `shape_text` call,
//! which GPUI's line-layout cache reuses verbatim across frames when the text
//! and wrap width are unchanged.
//!
//! **Color is paint, geometry is layout.** Syntax highlighting, inline-code
//! washes and the selection wash are all painted from geometry read back out of
//! the text's own [`TextLayout`], so none of them can change a row's measured
//! height. That is what lets a streaming code block colorize progressively
//! without ever reflowing, and what keeps the transcript's row measurements
//! stable while a selection is dragged across it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, BorderStyle, Bounds, ClipboardItem, CursorStyle, DispatchPhase, Font,
    FontStyle, FontWeight, Hsla, InteractiveText, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, SharedString,
    StrikethroughStyle, StyledText, TextLayout, TextRun, Window, canvas, div, font, img, point,
    prelude::*, px, quad, relative, size,
};

use super::file_links::{
    has_valid_web_host, is_file_link, is_html_link, is_http_url, is_web_url, resolve_file_link,
    strip_line_suffix,
};
use super::file_status;
use super::highlight::TokenClass;
use super::math::{self, MathMode};
use super::mend::PENDING_LINK_URL;
use super::parser::{
    Block, IncrementalParser, InlineRun, ListItem, TableAlign, TopBlock, format_math,
};
use super::selection::{
    ICON_GAP, PressAction, RegisteredText, Selection, SelectionMode, SelectionRegistry,
    SelectionState, TextKey, clamp_boundary, format_cite_quote, line_range, snap_head, word_range,
};
use super::veil::{RowVeil, apply_veil};
use crate::browser::{
    FaviconState, TitleState, favicon_state, page_title_generation, page_title_state,
};
use crate::primitives::tooltip::Tooltip;
use crate::primitives::{
    IconName, app_icon, file_icon, file_icon_for_language, file_icon_for_path,
};
use crate::theme::Theme;

/// Selection geometry: the laid-out text handle for one painted element.
pub type TextGeometry = TextLayout;

/// The transcript's shared selection handles, specialised to real geometry.
pub type TranscriptSelection = SelectionState<TextGeometry>;

/// An optional app-owned override for clicked markdown links.
///
/// The markdown renderer stays unaware of projects and workspace surfaces;
/// callers that do have that context can intercept a link, while every other
/// markdown view continues to use GPUI's ordinary URL opener.
pub type LinkHandler = Rc<dyn Fn(&str, &mut Window, &mut gpui::App)>;

//
// Everything in this block participates in measurement, so these are the only
// numbers that can change a transcript row's height.

/// Paragraph and inline metrics for one text scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub text_size: f32,
    pub line_height: f32,
    pub code_text_size: f32,
    pub code_line_height: f32,
    /// Vertical gap between sibling blocks.
    pub block_gap: f32,
}

impl Metrics {
    /// Assistant response scale, matching the transcript's body text.
    /// Body is 12.5pt so inline file paths / links (which inherit body size)
    /// sit a touch smaller; fenced code blocks stay on `code_text_size`.
    pub const BODY: Self = Self {
        text_size: 12.5,
        line_height: 20.0,
        code_text_size: 12.5,
        code_line_height: 18.5,
        block_gap: 10.0,
    };

    /// User-message scale. Markdown blocks keep the bubble's established body
    /// geometry instead of making every existing plain prompt subtly reflow.
    pub const USER_MESSAGE: Self = Self {
        text_size: 14.0,
        line_height: 20.0,
        code_text_size: 12.5,
        code_line_height: 18.5,
        block_gap: 10.0,
    };

    /// Compact scale for tool output and other secondary detail.
    pub const COMPACT: Self = Self {
        text_size: 11.5,
        line_height: 17.0,
        code_text_size: 10.5,
        code_line_height: 16.0,
        block_gap: 6.0,
    };
}

pub const SANS_FAMILY: &str = ".SystemUIFont";
/// The bundled mono face. "SF Mono" only exists on machines that installed it
/// with Xcode or Terminal, and silently falls back to the sans face when it
/// does not — which reads as proportional code.
pub const MONO_FAMILY: &str = "JetBrains Mono";

/// Inline-code wash geometry. Paint-only: the box overhangs the glyphs
/// horizontally and insets vertically inside the line box.
const CODE_WASH_RADIUS: f32 = 4.0;
const CODE_WASH_PAD_X: f32 = 2.5;
const CODE_WASH_INSET_Y: f32 = 1.5;

/// Heading scale relative to body text, by level.
fn heading_metrics(level: u8, metrics: &Metrics) -> (f32, f32, FontWeight) {
    let (scale, weight) = match level {
        1 => (1.45, FontWeight::BOLD),
        2 => (1.28, FontWeight::BOLD),
        3 => (1.14, FontWeight::SEMIBOLD),
        4 => (1.05, FontWeight::SEMIBOLD),
        _ => (1.0, FontWeight::SEMIBOLD),
    };
    let size = (metrics.text_size * scale).round();
    (size, (size * 1.42).round(), weight)
}

/// Colors for markdown paint, resolved once per render from the theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub text: Hsla,
    pub secondary: Hsla,
    pub tertiary: Hsla,
    pub ghost: Hsla,
    pub border: Hsla,
    pub inset: Hsla,
    pub overlay: Hsla,
    pub code_text: Hsla,
    pub code_wash: Hsla,
    pub selection: Hsla,
    pub accent: Hsla,
    pub added: Hsla,
    pub removed: Hsla,
    is_dark: bool,
}

impl Palette {
    pub fn with_text_color(mut self, color: Hsla) -> Self {
        self.text = color;
        self
    }

    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            text: theme.text,
            secondary: theme.text_secondary,
            tertiary: theme.text_tertiary,
            ghost: theme.text_ghost,
            border: theme.border,
            inset: theme.inset,
            overlay: theme.overlay,
            code_text: theme.code_text,
            code_wash: theme.code_wash,
            selection: theme.selection,
            accent: theme.accent,
            added: theme.success,
            removed: theme.danger,
            is_dark: theme.is_dark,
        }
    }

    /// Token colors. Deliberately restrained: three hues plus muted comments,
    /// so a code block still reads as part of a graphite transcript. Shared with
    /// the code editor, so both surfaces colour code identically.
    pub fn token(&self, class: TokenClass) -> Hsla {
        let dark = self.is_dark;
        match class {
            TokenClass::Keyword => hue(dark, 0xC98BC0, 0x9A4B92),
            TokenClass::Literal => hue(dark, 0xD9A05B, 0x9A6019),
            TokenClass::String => hue(dark, 0x94C08A, 0x3F7A36),
            TokenClass::Comment => self.ghost,
            TokenClass::Number => hue(dark, 0xD9A05B, 0x9A6019),
            TokenClass::Type => hue(dark, 0x8FB8D9, 0x2F6690),
            TokenClass::Function => hue(dark, 0x8FB8D9, 0x2F6690),
            TokenClass::Meta => self.tertiary,
            TokenClass::Added => self.added,
            TokenClass::Removed => self.removed,
        }
    }

    pub fn capture_color(&self, capture: syntax::Capture) -> Hsla {
        let dark = self.is_dark;
        match capture {
            syntax::Capture::Keyword => hue(dark, 0xC98BC0, 0x9A4B92),
            syntax::Capture::String => hue(dark, 0x94C08A, 0x3F7A36),
            syntax::Capture::Comment => self.ghost,
            syntax::Capture::Number => hue(dark, 0xD9A05B, 0x9A6019),
            syntax::Capture::Function => hue(dark, 0x8FB8D9, 0x2F6690),
            syntax::Capture::Type => hue(dark, 0x8FB8D9, 0x2F6690),
            syntax::Capture::Plain => self.secondary,
        }
    }
}

/// 0–255 RGB of a theme colour, for the formula rasterizer.
fn rgb_of(color: Hsla) -> [u8; 3] {
    let c: gpui::Rgba = color.into();
    [
        (c.r * 255.0).round() as u8,
        (c.g * 255.0).round() as u8,
        (c.b * 255.0).round() as u8,
    ]
}

fn hue(is_dark: bool, dark: u32, light: u32) -> Hsla {
    gpui::rgb(if is_dark { dark } else { light }).into()
}

/// One block's inline content, ready to shape: a flat string, the `TextRun`s
/// that tile it exactly, plus the byte ranges that need paint-only decoration.
#[derive(Debug)]
pub struct FlatText {
    pub text: SharedString,
    pub runs: Vec<TextRun>,
    pub links: Vec<(Range<usize>, String)>,
    pub code_ranges: Vec<Range<usize>>,
    /// Where file icons and favicons are painted, over the reserved gaps.
    pub icons: Vec<IconSlot>,
}

/// What an inline link icon shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconKind {
    /// File-type icon for the link's path.
    File(String),
    /// Site favicon for the link's URL.
    Favicon(String),
    /// A typeset inline formula, painted over the gap reserved for it. The
    /// image itself comes from [`math::render`]'s cache.
    Math {
        latex: String,
        /// `f32::to_bits` of the font size, so the kind stays `Eq`.
        size_bits: u32,
        rgb: [u8; 3],
    },
}

/// One icon to paint: the byte range of its reserved gap in the flat text.
#[derive(Clone, Debug)]
pub struct IconSlot {
    pub range: Range<usize>,
    pub kind: IconKind,
    /// Tint for the globe fallback.
    pub tint: Hsla,
    /// The label is a bare URL whose page title is still pending.
    pub wants_title: bool,
}

const ICON_SIZE: f32 = 11.0;

/// A file link only gets an icon and click target when the server says the
/// resolved path exists. Unknown results render as missing until the probe
/// arrives; the generation bump then rebuilds the cached flatten.
fn expand_home(path: String) -> String {
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = console_core::utils::home_dir()
    {
        return format!("{}/{}", home.display(), rest);
    }
    path
}

fn file_link_exists(url: &str, cwd: Option<&str>) -> bool {
    let resolved = expand_home(resolve_file_link(url, cwd, None));
    let key = format!("{}|{}", cwd.unwrap_or_default(), resolved);
    file_status::exists(&key, &resolved)
}

/// The icon a link deserves, or `None` for plain destinations.
fn link_icon_kind(url: &str, cwd: Option<&str>) -> Option<IconKind> {
    if is_web_url(url) && has_valid_web_host(url) {
        Some(IconKind::Favicon(url.to_owned()))
    } else if is_file_link(url) && file_link_exists(url, cwd) {
        Some(IconKind::File(url.to_owned()))
    } else {
        None
    }
}

/// Flatten inline runs for shaping at the body text size.
pub fn flatten(
    runs: &[InlineRun],
    palette: &Palette,
    base_weight: FontWeight,
    base_color: Hsla,
    cwd: Option<&str>,
) -> FlatText {
    flatten_sized(
        runs,
        palette,
        base_weight,
        base_color,
        Metrics::BODY.text_size,
        cwd,
    )
}

/// Flatten inline runs for shaping. Pure given the palette, base weight and
/// size (`em`, in px — inline formulas are typeset to match it).
pub fn flatten_sized(
    runs: &[InlineRun],
    palette: &Palette,
    base_weight: FontWeight,
    base_color: Hsla,
    em: f32,
    cwd: Option<&str>,
) -> FlatText {
    let mut text = String::new();
    let mut out: Vec<TextRun> = Vec::with_capacity(runs.len());
    let mut links: Vec<(Range<usize>, String)> = Vec::new();
    let mut code_ranges: Vec<Range<usize>> = Vec::new();
    let mut icons: Vec<IconSlot> = Vec::new();

    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        if run.style.math {
            let rgb = rgb_of(base_color);
            let rendered = math::render(&run.text, MathMode::Inline, em, rgb);
            let (shown, kind) = match &rendered {
                // The gap is what the layout sees; the formula is painted over it.
                Some(image) => (
                    math::gap_for_width(image.width, em),
                    Some(IconKind::Math {
                        latex: run.text.clone(),
                        size_bits: em.to_bits(),
                        rgb,
                    }),
                ),
                // Not typesettable (e.g. still streaming): show readable text.
                None => (format_math(&run.text), None),
            };
            let start = text.len();
            text.push_str(&shown);
            if let Some(kind) = kind {
                icons.push(IconSlot {
                    range: start..text.len(),
                    kind,
                    tint: palette.tertiary,
                    wants_title: false,
                });
            }
            out.push(TextRun {
                len: shown.len(),
                font: font(SANS_FAMILY),
                color: base_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            });
            continue;
        }
        let mut start = text.len();
        // The first run of a file or web link reserves a gap for its icon.
        // The gap belongs to the run (and its code wash) but not the link,
        // so only the label is clickable.
        let mut gap = 0;
        let mut missing_file = false;
        // A bare web URL shows its page title once it resolves.
        let mut shown: &str = &run.text;
        let mut wants_title = false;
        // Owns the resolved title that `shown` borrows; assigned only when one is ready.
        let title: String;
        if let Some(url) = run
            .style
            .link
            .as_deref()
            .filter(|url| *url != PENDING_LINK_URL)
        {
            if is_file_link(url) && !file_link_exists(url, cwd) {
                missing_file = true;
            }
            if is_http_url(url) && run.text == url {
                match page_title_state(url) {
                    TitleState::Ready(found) => {
                        title = found;
                        shown = &title;
                    }
                    TitleState::Loading => wants_title = true,
                    TitleState::Unavailable => {}
                }
            }
            let continues = matches!(
                links.last(),
                Some((range, last)) if range.end == start && last == url
            );
            if !continues && let Some(kind) = link_icon_kind(url, cwd) {
                text.push_str(ICON_GAP);
                gap = ICON_GAP.len();
                icons.push(IconSlot {
                    range: start..start + gap,
                    kind,
                    tint: palette.tertiary,
                    wants_title,
                });
            }
        }
        let gap_start = start;
        start = text.len();
        text.push_str(shown);
        let end = text.len();

        let mut run_font = font(if run.style.code {
            MONO_FAMILY
        } else {
            SANS_FAMILY
        });
        run_font.weight = if run.style.bold && base_weight < FontWeight::SEMIBOLD {
            FontWeight::SEMIBOLD
        } else {
            base_weight
        };
        run_font.style = if run.style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };

        if run.style.code {
            // Merge neighbouring code runs so their washes form one box.
            match code_ranges.last_mut() {
                Some(range) if range.end == gap_start => range.end = end,
                _ => code_ranges.push(gap_start..end),
            }
        }
        if let Some(url) = &run.style.link {
            // A still-streaming link keeps link styling — so the URL settling
            // changes nothing visually — but must not become clickable.
            if url != PENDING_LINK_URL && !missing_file {
                match links.last_mut() {
                    Some((range, last)) if range.end == start && last == url => range.end = end,
                    _ => links.push((start..end, url.clone())),
                }
            }
        }

        // Links (web + file paths) render in accent with no underline —
        // affordance is color + pointer cursor, not decoration. A file path
        // that does not exist is muted prose: no icon, no underline, no click.
        let is_link = run.style.link.is_some() && !missing_file;
        out.push(TextRun {
            len: gap + shown.len(),
            font: run_font,
            color: if missing_file {
                palette.tertiary
            } else if run.style.code {
                palette.code_text
            } else if is_link {
                palette.accent
            } else {
                base_color
            },
            // Inline code's wash is painted as *rounded* quads by the canvas
            // underlay; a run background could only ever be a square box.
            background_color: None,
            underline: None,
            strikethrough: run.style.strikethrough.then_some(StrikethroughStyle {
                thickness: px(1.0),
                color: Some(palette.tertiary),
            }),
        });
    }

    FlatText {
        text: text.into(),
        runs: out,
        links,
        code_ranges,
        icons,
    }
}

/// A flat string with uniform styling, for non-markdown transcript text.
pub fn flatten_plain(
    text: impl Into<SharedString>,
    family: &'static str,
    weight: FontWeight,
    color: Hsla,
) -> FlatText {
    let text: SharedString = text.into();
    let mut run_font = font(family);
    run_font.weight = weight;
    let runs = if text.is_empty() {
        Vec::new()
    } else {
        vec![TextRun {
            len: text.len(),
            font: run_font,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        }]
    };
    FlatText {
        text,
        runs,
        links: Vec::new(),
        code_ranges: Vec::new(),
        icons: Vec::new(),
    }
}

/// A flat, syntax-highlighted monospace string. Runs tile the code exactly and
/// share one font, so shaping is identical with or without highlighting.
pub fn flatten_code(
    text: impl Into<SharedString>,
    lang: Option<&'static syntax::Language>,
    palette: &Palette,
) -> FlatText {
    let text: SharedString = text.into();
    let runs = if text.is_empty() {
        Vec::new()
    } else {
        code_runs(&text, lang, &font(MONO_FAMILY), palette)
    };
    FlatText {
        text,
        runs,
        links: Vec::new(),
        code_ranges: Vec::new(),
        icons: Vec::new(),
    }
}

/// Syntax-highlighted monospace code for tool results (readFile output),
/// styled like the renderer's own fenced-code blocks.
pub fn highlighted_code(code: impl Into<SharedString>, lang_tag: &str, ctx: &Ctx) -> AnyElement {
    let reg = syntax::LanguageRegistry::builtin();
    let lang = reg
        .for_name(lang_tag)
        .or_else(|| reg.for_extension(lang_tag));
    let key = ctx.next_key();
    let flat = ctx.flat(key.index, || flatten_code(code.into(), lang, ctx.palette));
    text_element(&flat, key, ctx)
}

/// Everything the renderer keeps between frames for one markdown body.
///
/// The flatten cache is keyed by element ordinal and pruned only back to the
/// parser's stable prefix, so a streamed delta rebuilds the final block's
/// elements and reuses every settled one.
pub struct MarkdownView {
    parser: IncrementalParser,
    /// Mended replacement for the final block while streaming.
    tail: Vec<TopBlock>,
    flats: RefCell<HashMap<usize, Rc<FlatText>>>,
    /// First element ordinal belonging to the final block — the only block an
    /// append can change. Recorded during render, because only the renderer
    /// knows how many text elements each block expands into.
    volatile_from: Cell<usize>,
    /// Style the cached flats were built for. Colors live inside `TextRun`s, so
    /// a theme switch has to drop them or the transcript keeps painting the old
    /// palette.
    style: Cell<Option<(Palette, Metrics)>>,
    /// Page-title generation the cached flats were built at; a new title
    /// drops them so bare URLs are rebuilt with it.
    titles: Cell<usize>,
    /// File-existence generation the cached flats were built at; a finished
    /// server probe drops them so icons and click ranges update.
    files: Cell<usize>,
    /// Per-element opacity spans for the live response. Text is committed to
    /// layout immediately; only these paint colors animate.
    veil: RefCell<RowVeil>,
    /// Code-block ordinals currently showing successful copy feedback. Kept
    /// outside the parsed/flattened caches so a three-second icon change never
    /// invalidates text shaping.
    copied_code_blocks: Rc<RefCell<HashMap<usize, u64>>>,
    /// Markdown-fence ordinals the reader flipped to raw source. Absent means
    /// rendered, the default.
    source_code_blocks: Rc<RefCell<std::collections::HashSet<usize>>>,
    /// Rendered bodies of markdown fences, keyed by ordinal and rebuilt only
    /// when the fence text changes.
    nested_markdown: RefCell<HashMap<usize, (u64, Rc<RefCell<MarkdownView>>)>>,
    streaming: Cell<bool>,
}

impl Default for MarkdownView {
    fn default() -> Self {
        Self::new()
    }
}

/// Markdown parsed away from the UI thread. `MarkdownView` holds `Rc`s and
/// cannot cross threads; this can, and becomes one without reparsing.
pub struct ParsedMarkdown(IncrementalParser);

impl ParsedMarkdown {
    pub fn new(text: &str) -> Self {
        let mut parser = IncrementalParser::new();
        parser.set_text(text);
        Self(parser)
    }
}

impl From<ParsedMarkdown> for MarkdownView {
    fn from(parsed: ParsedMarkdown) -> Self {
        let mut view = Self::new();
        view.parser = parsed.0;
        view
    }
}

impl MarkdownView {
    pub fn new() -> Self {
        Self {
            parser: IncrementalParser::new(),
            tail: Vec::new(),
            flats: RefCell::new(HashMap::new()),
            volatile_from: Cell::new(0),
            style: Cell::new(None),
            titles: Cell::new(page_title_generation()),
            files: Cell::new(file_status::generation()),
            veil: RefCell::new(RowVeil::default()),
            copied_code_blocks: Rc::new(RefCell::new(HashMap::new())),
            source_code_blocks: Rc::new(RefCell::new(std::collections::HashSet::new())),
            nested_markdown: RefCell::new(HashMap::new()),
            streaming: Cell::new(false),
        }
    }

    /// A view attached to an already-streaming body. Its first rendered text
    /// becomes the full-opacity baseline; later appends fade normally.
    pub fn seeded() -> Self {
        let view = Self::new();
        *view.veil.borrow_mut() = RowVeil::seeded();
        view
    }

    /// Point the view at `text`. `mend` closes hanging inline markers, which is
    /// wanted while a response streams and not once it has settled.
    pub fn set_text(&mut self, text: &str, mend: bool) {
        let was_streaming = self.streaming.replace(mend);
        if !mend && was_streaming {
            *self.veil.borrow_mut() = RowVeil::default();
        } else if mend && !was_streaming && !self.parser.text().is_empty() {
            // A completed body that starts streaming again already has a
            // rendered baseline. Do not make that history dissolve again.
            *self.veil.borrow_mut() = RowVeil::seeded();
        }
        let changed = self.parser.text() != text;
        let is_append =
            changed && !self.parser.text().is_empty() && text.starts_with(self.parser.text());
        if changed {
            self.parser.set_text(text);
        }
        // The mended display tail depends only on the source and the
        // streaming flag. Deriving it re-mends — and, with a hanging marker,
        // re-parses — the final block, and `set_text` runs for every visible
        // row on every frame, so a frame that changed neither input must not
        // pay for it.
        if changed || mend != was_streaming {
            let tail = if mend {
                self.parser.display_tail().unwrap_or_default()
            } else {
                Vec::new()
            };
            if changed && !is_append {
                self.tail = tail;
                self.flats.borrow_mut().clear();
                self.nested_markdown.borrow_mut().clear();
                self.volatile_from.set(0);
            } else if changed || tail != self.tail {
                self.tail = tail;
                // Markdown block structure only ever extends the final block,
                // so every element before it is still valid. A streamed delta
                // thus re-flattens one block instead of the whole response.
                let boundary = self.volatile_from.get();
                self.flats
                    .borrow_mut()
                    .retain(|ordinal, _| *ordinal < boundary);
            }
        }
    }

    pub fn is_fading(&self) -> bool {
        self.streaming.get() && self.veil.borrow().is_fading()
    }

    /// Drop cached flats if the style they were built for no longer applies.
    fn sync_style(&self, palette: &Palette, metrics: &Metrics) {
        let current = (*palette, *metrics);
        let titles = page_title_generation();
        let files = file_status::generation();
        if self.style.get() != Some(current)
            || self.titles.get() != titles
            || self.files.get() != files
        {
            self.style.set(Some(current));
            self.titles.set(titles);
            self.files.set(files);
            self.flats.borrow_mut().clear();
            self.nested_markdown.borrow_mut().clear();
        }
    }

    fn nested_view(&self, ordinal: usize, code: &str) -> Rc<RefCell<MarkdownView>> {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        code.hash(&mut hasher);
        let hash = hasher.finish();
        let mut nested = self.nested_markdown.borrow_mut();
        if let Some((cached, view)) = nested.get(&ordinal)
            && *cached == hash
        {
            return view.clone();
        }
        let mut view = MarkdownView::new();
        view.set_text(code, false);
        let view = Rc::new(RefCell::new(view));
        nested.insert(ordinal, (hash, view.clone()));
        view
    }

    /// Flattened inline content for the element at `ordinal`, built on miss.
    fn flat(&self, ordinal: usize, build: impl FnOnce() -> FlatText) -> Rc<FlatText> {
        self.flats
            .borrow_mut()
            .entry(ordinal)
            .or_insert_with(|| Rc::new(build()))
            .clone()
    }

    /// Display blocks in document order: the settled prefix, then the mended
    /// tail when one is active.
    fn blocks(&self) -> impl Iterator<Item = &Block> + '_ {
        let all = &self.parser.tree().blocks;
        let settled = if self.tail.is_empty() {
            all.len()
        } else {
            all.len().saturating_sub(1)
        };
        all[..settled]
            .iter()
            .chain(self.tail.iter())
            .map(|top| &top.block)
    }

    /// Total count of top-level blocks in the document.
    pub fn block_count(&self) -> usize {
        let all = &self.parser.tree().blocks;
        let settled = if self.tail.is_empty() {
            all.len()
        } else {
            all.len().saturating_sub(1)
        };
        settled + self.tail.len()
    }

    /// Retrieve a single top-level block by index in O(1) time without allocation.
    pub fn get_block(&self, index: usize) -> Option<&Block> {
        let all = &self.parser.tree().blocks;
        let settled = if self.tail.is_empty() {
            all.len()
        } else {
            all.len().saturating_sub(1)
        };
        if index < settled {
            all.get(index).map(|top| &top.block)
        } else {
            self.tail.get(index - settled).map(|top| &top.block)
        }
    }
}

/// Everything a render pass needs, plus the element counter that assigns
/// document-ordered keys. Keys stay stable frame to frame as long as the block
/// structure does, which is what lets a selection survive scrolling.
pub struct Ctx<'a> {
    row: Rc<str>,
    palette: &'a Palette,
    pub metrics: Metrics,
    selection: TranscriptSelection,
    link_handler: Option<LinkHandler>,
    /// Cross-frame flatten cache, when this render has one to consult.
    cache: Option<&'a MarkdownView>,
    next_ordinal: Cell<usize>,
    /// Set while rendering the first element of a block, for copy spacing.
    starts_block: Cell<bool>,
    animate_streaming: bool,
    now: Instant,
    /// Session working directory for resolving workspace-relative image
    /// paths in `![alt](path)`.
    cwd: Option<String>,
}

impl<'a> Ctx<'a> {
    pub fn new(
        row: impl Into<Rc<str>>,
        palette: &'a Palette,
        metrics: Metrics,
        selection: TranscriptSelection,
    ) -> Self {
        Self {
            row: row.into(),
            palette,
            metrics,
            selection,
            link_handler: None,
            cache: None,
            next_ordinal: Cell::new(0),
            starts_block: Cell::new(true),
            animate_streaming: true,
            now: Instant::now(),
            cwd: None,
        }
    }

    pub fn selection(&self) -> &TranscriptSelection {
        &self.selection
    }

    pub fn with_link_handler(mut self, handler: LinkHandler) -> Self {
        self.link_handler = Some(handler);
        self
    }

    /// The session working directory workspace-relative image paths resolve
    /// against.
    pub fn with_cwd(mut self, cwd: Option<String>) -> Self {
        self.cwd = cwd.filter(|c| !c.is_empty());
        self
    }

    fn with_cache(&self, view: &'a MarkdownView) -> Self {
        Self {
            row: self.row.clone(),
            palette: self.palette,
            metrics: self.metrics,
            selection: self.selection.clone(),
            link_handler: self.link_handler.clone(),
            cache: Some(view),
            next_ordinal: Cell::new(self.next_ordinal.get()),
            starts_block: Cell::new(self.starts_block.get()),
            animate_streaming: self.animate_streaming,
            now: Instant::now(),
            cwd: self.cwd.clone(),
        }
    }

    fn next_key(&self) -> TextKey {
        let ordinal = self.next_ordinal.get();
        self.next_ordinal.set(ordinal + 1);
        TextKey::new(self.row.clone(), ordinal)
    }

    fn take_block_break(&self) -> bool {
        self.starts_block.replace(false)
    }

    /// Flatten through the cache when one is wired: a settled block reuses its
    /// string and `TextRun`s untouched, so an unchanged paragraph costs one
    /// `Rc` clone per frame instead of a fresh allocation.
    fn flat(&self, ordinal: usize, build: impl FnOnce() -> FlatText) -> Rc<FlatText> {
        match self.cache {
            Some(view) => view.flat(ordinal, build),
            None => Rc::new(build()),
        }
    }
}

/// One selectable, decorated text element.
///
/// The `canvas` underlay is an *earlier sibling* than the text, so GPUI paints
/// it first — underneath the glyphs — while the text's prepaint has already
/// filled in the shared [`TextLayout`]. That ordering is what lets a pure-paint
/// pass read real glyph geometry without a second layout pass.
fn text_element_with_selection(
    flat: &FlatText,
    runs: Vec<TextRun>,
    key: TextKey,
    selection: TranscriptSelection,
    link_handler: Option<LinkHandler>,
    code_wash: Hsla,
    selection_wash: Hsla,
    block_break: bool,
) -> AnyElement {
    let styled = StyledText::new(flat.text.clone()).with_runs(runs);
    let layout = styled.layout().clone();

    let menu_browser = link_handler.clone();
    let body: AnyElement = if flat.links.is_empty() {
        styled.into_any_element()
    } else {
        let (ranges, urls): (Vec<_>, Vec<_>) = flat.links.iter().cloned().unzip();
        let id = SharedString::from(format!("{}-t{}", key.row, key.index));
        InteractiveText::new(id, styled)
            .on_click(ranges, move |clicked, window, cx| {
                // Cmd-click (Ctrl on non-Mac) to open — plain click only
                // moves the cursor / adjusts selection.
                let mods = window.modifiers();
                if !(mods.platform || mods.control) {
                    return;
                }
                if let Some(url) = urls.get(clicked) {
                    if let Some(handler) = &link_handler {
                        handler(url, window, cx);
                    } else {
                        cx.open_url(url);
                    }
                }
            })
            .into_any_element()
    };

    let underlay = canvas(|_, _, _| (), {
        let text = flat.text.clone();
        let code_ranges = flat.code_ranges.clone();
        let layout = layout.clone();
        let key = key.clone();
        move |_, _, window, _| {
            for range in &code_ranges {
                for rect in range_rects(&layout, range, CODE_WASH_PAD_X, CODE_WASH_INSET_Y) {
                    window.paint_quad(quad(
                        rect,
                        px(CODE_WASH_RADIUS),
                        code_wash,
                        px(0.0),
                        gpui::transparent_black(),
                        BorderStyle::default(),
                    ));
                }
            }
            if let Some(range) = selection.selection.borrow().wash_range(&key) {
                for rect in range_rects(&layout, &range, 0.0, 0.0) {
                    window.paint_quad(quad(
                        rect,
                        px(0.0),
                        selection_wash,
                        px(0.0),
                        gpui::transparent_black(),
                        BorderStyle::default(),
                    ));
                }
            }
            // Paint order is document order, so simply appending here
            // rebuilds the frame's selection continuity.
            selection.registry.borrow_mut().push(RegisteredText {
                key: key.clone(),
                text: Rc::from(text.as_ref()),
                block_break,
                geometry: layout.clone(),
            });
        }
    })
    .absolute()
    .size_full();

    let mut container = div()
        .relative()
        .w_full()
        .min_w_0()
        .cursor(CursorStyle::IBeam)
        .child(underlay)
        .child(body);
    if !flat.icons.is_empty() {
        container = container.child(icon_overlay(flat.icons.clone(), layout.clone()));
    }
    // Every link gets a context menu: file paths get open/reveal/download,
    // web URLs get Copy URL. HTML file paths also keep browser/editor entries.
    let links: Vec<(Range<usize>, String)> = flat.links.iter().cloned().collect();
    let html_urls: Vec<String> = links
        .iter()
        .filter(|(_, url)| !is_http_url(url) && is_file_link(url) && is_html_link(url))
        .map(|(_, url)| url.clone())
        .collect();
    if links.is_empty() {
        return container.into_any_element();
    }
    FileLinkMenu {
        container,
        id: SharedString::from(format!("link-menu-{}-t{}", key.row, key.index)),
        layout,
        links,
        html_urls,
        open_browser: menu_browser,
    }
    .into_any_element()
}

thread_local! {
    static HTML_LINK_EDITOR: std::cell::RefCell<Option<Rc<dyn Fn(String, &mut Window, &mut gpui::App)>>> =
        const { std::cell::RefCell::new(None) };
    static FILE_LINK_DOWNLOAD: std::cell::RefCell<Option<Rc<dyn Fn(String, &mut Window, &mut gpui::App)>>> =
        const { std::cell::RefCell::new(None) };
    static FILE_LINK_REVEAL: std::cell::RefCell<Option<Rc<dyn Fn(String, &mut Window, &mut gpui::App)>>> =
        const { std::cell::RefCell::new(None) };
}

/// Registers what "Open in editor" does for an HTML link in the transcript.
pub fn set_html_link_editor(handler: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>) {
    HTML_LINK_EDITOR.with(|slot| *slot.borrow_mut() = Some(handler));
}

/// Registers what "Download" does for a file link in the transcript.
pub fn set_file_link_download(handler: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>) {
    FILE_LINK_DOWNLOAD.with(|slot| *slot.borrow_mut() = Some(handler));
}

/// Registers what "Reveal in file tree" does for a file link in the transcript.
pub fn set_file_link_reveal(handler: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>) {
    FILE_LINK_REVEAL.with(|slot| *slot.borrow_mut() = Some(handler));
}

/// Paragraph with a right-click menu (open / download) on its file links.
#[derive(IntoElement)]
struct FileLinkMenu {
    container: gpui::Div,
    id: SharedString,
    layout: TextLayout,
    links: Vec<(Range<usize>, String)>,
    /// Subset of [Self::links] that targets HTML, which gets browser/editor entries.
    html_urls: Vec<String>,
    open_browser: Option<LinkHandler>,
}

impl gpui::RenderOnce for FileLinkMenu {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        use crate::primitives::menu::{ContextMenuHandle, MenuItem, context_menu_where};
        let id: gpui::ElementId = self.id.clone().into();
        let handle: ContextMenuHandle = window
            .use_keyed_state(id.clone(), cx, |_, cx| ContextMenuHandle::new(cx))
            .read(cx)
            .clone();
        // Kept across frames: the click records the link in one frame and the
        // open menu reads it back in a later one.
        let target: Rc<std::cell::RefCell<Option<String>>> = window
            .use_keyed_state(
                SharedString::from(format!("{}-target", self.id)),
                cx,
                |_, _| Rc::<std::cell::RefCell<Option<String>>>::default(),
            )
            .read(cx)
            .clone();
        let hit_target = target.clone();
        let layout = self.layout;
        let links = self.links;
        let html_urls = self.html_urls;
        let open_browser = self.open_browser;
        context_menu_where(
            self.container,
            id,
            &handle,
            move |position| {
                let index = layout.index_for_position(position).unwrap_or_else(|i| i);
                let found = links
                    .iter()
                    .find(|(range, _)| range.contains(&index))
                    .map(|(_, url)| url.clone());
                let hit = found.is_some();
                *hit_target.borrow_mut() = found;
                hit
            },
            move |_| {
                let Some(url) = target.borrow().clone() else {
                    return Vec::new();
                };
                let is_html = html_urls.contains(&url);
                let mut items = Vec::new();
                if is_web_url(&url) {
                    let copy_url = url.clone();
                    items.push(
                        MenuItem::new("Copy URL", move |_, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                copy_url.clone(),
                            ));
                        })
                        .icon(crate::primitives::IconName::Copy.path()),
                    );
                    if let Some(open) = open_browser.clone() {
                        let open_url = url;
                        items.push(
                            MenuItem::new("Open in browser", move |window, cx| {
                                open(&open_url, window, cx)
                            })
                            .icon(crate::primitives::IconName::Globe.path()),
                        );
                    }
                    return items;
                }
                if is_html {
                    if let Some(editor) = HTML_LINK_EDITOR.with(|slot| slot.borrow().clone()) {
                        let editor_url = url.clone();
                        items.push(
                            MenuItem::new("Open in editor", move |window, cx| {
                                editor(editor_url.clone(), window, cx)
                            })
                            .icon(crate::primitives::IconName::OpenFile.path()),
                        );
                    }
                    if let Some(browser) = open_browser.clone() {
                        let browser_url = url.clone();
                        items.push(
                            MenuItem::new("Open in browser", move |window, cx| {
                                browser(&browser_url, window, cx)
                            })
                            .icon(crate::primitives::IconName::Globe.path()),
                        );
                    }
                } else if let Some(open) = open_browser.clone() {
                    let open_url = url.clone();
                    items.push(
                        MenuItem::new("Open", move |window, cx| open(&open_url, window, cx))
                            .icon(crate::primitives::IconName::OpenFile.path()),
                    );
                }
                if let Some(reveal) = FILE_LINK_REVEAL.with(|slot| slot.borrow().clone()) {
                    items.push(MenuItem::Separator);
                    let reveal_url = url.clone();
                    items.push(
                        MenuItem::new("Reveal in file tree", move |window, cx| {
                            reveal(reveal_url.clone(), window, cx)
                        })
                        .icon(crate::primitives::IconName::RevealInFileTree.path()),
                    );
                }
                if let Some(download) = FILE_LINK_DOWNLOAD.with(|slot| slot.borrow().clone()) {
                    let download_url = url;
                    items.push(MenuItem::Separator);
                    items.push(
                        MenuItem::new("Download", move |window, cx| {
                            download(download_url.clone(), window, cx)
                        })
                        .icon(crate::primitives::IconName::Download.path()),
                    );
                }
                items
            },
        )
    }
}

/// The icon for one slot. A favicon that has not arrived (or never will)
/// shows the globe so the reserved gap is never empty.
fn icon_element(slot: &IconSlot, window: &mut Window) -> AnyElement {
    match &slot.kind {
        IconKind::Math {
            latex,
            size_bits,
            rgb,
        } => match math::render(latex, MathMode::Inline, f32::from_bits(*size_bits), *rgb) {
            Some(formula) => img(formula.image.clone())
                .w(px(formula.width))
                .h(px(formula.height))
                .flex_none()
                .into_any_element(),
            None => div().into_any_element(),
        },
        IconKind::File(link) => {
            file_icon(file_icon_for_path(strip_line_suffix(link)), ICON_SIZE).into_any_element()
        }
        IconKind::Favicon(url) => match favicon_state(url) {
            FaviconState::Ready(image) => img(image)
                .size(px(ICON_SIZE))
                .rounded(px(2.0))
                .flex_none()
                .into_any_element(),
            state => {
                if matches!(state, FaviconState::Loading) {
                    window.request_animation_frame();
                }
                app_icon(IconName::Globe, ICON_SIZE, slot.tint).into_any_element()
            }
        },
    }
}

/// Paints link icons over the gaps the flattener reserved. It sits after the
/// text in the container so the layout is shaped by the time it prepaints.
fn icon_overlay(icons: Vec<IconSlot>, layout: TextLayout) -> impl IntoElement {
    canvas(
        move |_, window, cx| {
            let mut placed: Vec<AnyElement> = Vec::new();
            if layout_missing(&layout) {
                return placed;
            }
            for slot in &icons {
                let Some(rect) = range_rects(&layout, &slot.range, 0.0, 0.0)
                    .into_iter()
                    .next()
                else {
                    continue;
                };
                if slot.wants_title {
                    // Keeps frames coming until the title lands (or fails).
                    if let IconKind::Favicon(url) = &slot.kind
                        && page_title_state(url) == TitleState::Loading
                    {
                        window.request_animation_frame();
                    }
                }
                // A formula is painted at its own size from the gap's left edge;
                // an icon is a small square nudged in from it.
                let (inset, width, height) = match &slot.kind {
                    IconKind::Math {
                        latex,
                        size_bits,
                        rgb,
                    } => {
                        match math::render(
                            latex,
                            MathMode::Inline,
                            f32::from_bits(*size_bits),
                            *rgb,
                        ) {
                            Some(formula) => (0.0, formula.width, formula.height),
                            None => continue,
                        }
                    }
                    _ => (2.0, ICON_SIZE, ICON_SIZE),
                };
                let origin = point(
                    rect.left() + px(inset),
                    rect.top() + (rect.size.height - px(height)) / 2.0,
                );
                let mut element = icon_element(slot, window);
                element.prepaint_as_root(
                    origin,
                    size(px(width).into(), px(height).into()),
                    window,
                    cx,
                );
                placed.push(element);
            }
            placed
        },
        |_, mut placed, window, cx| {
            for element in &mut placed {
                element.paint(window, cx);
            }
        },
    )
    .absolute()
    .size_full()
}

fn text_element(flat: &FlatText, key: TextKey, ctx: &Ctx) -> AnyElement {
    let runs = match ctx
        .cache
        .filter(|view| ctx.animate_streaming && view.streaming.get())
    {
        Some(view) => {
            let spans = view
                .veil
                .borrow_mut()
                .advance(key.index, flat.text.as_ref(), ctx.now);
            apply_veil(flat.runs.clone(), &spans)
        }
        None => flat.runs.clone(),
    };
    text_element_with_selection(
        flat,
        runs,
        key,
        ctx.selection.clone(),
        ctx.link_handler.clone(),
        ctx.palette.code_wash,
        ctx.palette.selection,
        ctx.take_block_break(),
    )
}

/// A selectable styled line outside the markdown block renderer.
///
/// Diff viewers and other virtualized code surfaces can share the transcript's
/// cross-element selection behavior without manufacturing a markdown tree.
/// The caller supplies a stable key in paint order and decides whether copying
/// across this element should insert a paragraph break or a single newline.
pub fn selectable_flat_text(
    flat: &FlatText,
    key: TextKey,
    selection: TranscriptSelection,
    code_wash: Hsla,
    selection_wash: Hsla,
    block_break: bool,
) -> AnyElement {
    text_element_with_selection(
        flat,
        flat.runs.clone(),
        key,
        selection,
        None,
        code_wash,
        selection_wash,
        block_break,
    )
}

/// A selectable plain-text element: user messages, tool output, anything that
/// is not markdown but still takes part in transcript-wide selection.
pub fn plain_text(
    text: impl Into<SharedString>,
    family: &'static str,
    weight: FontWeight,
    color: Hsla,
    ctx: &Ctx,
) -> AnyElement {
    let key = ctx.next_key();
    let flat = ctx.flat(key.index, || flatten_plain(text, family, weight, color));
    text_element(&flat, key, ctx)
}

/// A selectable plain-text log line: mono, transcript-selected, but never a
/// block start, so multi-line log copies join with single newlines instead of
/// paragraph breaks.
pub fn plain_log_line(text: impl Into<SharedString>, color: Hsla, ctx: &Ctx) -> AnyElement {
    let key = ctx.next_key();
    let flat = ctx.flat(key.index, || {
        flatten_plain(text, MONO_FAMILY, FontWeight::NORMAL, color)
    });
    text_element_with_selection(
        &flat,
        flat.runs.clone(),
        key,
        ctx.selection.clone(),
        None,
        ctx.palette.code_wash,
        ctx.palette.selection,
        false,
    )
}

/// A zero-size canvas that clears the frame's registry. Paint it *before* any
/// transcript text so the registry holds exactly this frame's visible elements.
pub fn frame_reset(selection: TranscriptSelection) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, _, _| selection.registry.borrow_mut().clear(),
    )
    .absolute()
    .w(px(0.0))
    .h(px(0.0))
}

/// Wash boxes for one byte range: one box per visual row the range covers, in
/// window coordinates, from the laid-out text's own geometry. `pad_x` overhangs
/// horizontally (inline code) and `inset_y` shrinks vertically; a selection
/// wash passes zero for both so its boxes tile seamlessly across wrapped rows.
pub(crate) fn range_rects(
    layout: &TextLayout,
    range: &Range<usize>,
    pad_x: f32,
    inset_y: f32,
) -> Vec<Bounds<Pixels>> {
    let mut rects = Vec::new();
    if range.is_empty() || layout_missing(layout) {
        return rects;
    }

    let bounds = layout.bounds();
    let line_height = layout.line_height();
    let mut row_top = bounds.top();
    let mut line_start = 0;

    // A soft-wrap boundary belongs to both adjacent rows, but GPUI's generic
    // `position_for_index` gives it the preceding row's caret affinity. Walking
    // with that API therefore has to jump beyond the boundary to make progress,
    // dropping the first glyph of every continuation row. Use the shaped wrap
    // boundaries directly, as Zed's Markdown renderer does, so adjacent visual
    // rows share the exact same byte boundary without a gap.
    for line in layout.line_layouts() {
        let line_end = line_start + line.len();
        let unwrapped = &line.unwrapped_layout;
        let row_ends = line
            .wrap_boundaries()
            .iter()
            .map(|boundary| {
                let glyph = &unwrapped.runs[boundary.run_ix].glyphs[boundary.glyph_ix];
                (line_start + glyph.index, glyph.position.x)
            })
            .chain([(line_end, unwrapped.width)]);
        let mut row_start = line_start;
        let mut row_start_x = Pixels::ZERO;

        for (row_end, row_end_x) in row_ends {
            let selected_start = range.start.max(row_start);
            let selected_end = range.end.min(row_end);
            if selected_start < selected_end {
                let x_for_index =
                    |index| bounds.left() + unwrapped.x_for_index(index - line_start) - row_start_x;
                let start_x = x_for_index(selected_start);
                let end_x = x_for_index(selected_end);
                if end_x > start_x {
                    rects.push(Bounds::new(
                        point(start_x - px(pad_x), row_top + px(inset_y)),
                        size(
                            end_x - start_x + px(2.0 * pad_x),
                            line_height - px(2.0 * inset_y),
                        ),
                    ));
                }
            }

            row_start = row_end;
            row_start_x = row_end_x;
            row_top += line_height;
        }

        // `TextLayout` separates hard lines with one newline byte, which has
        // no glyph box of its own.
        line_start = line_end + 1;
        if line_start > range.end {
            break;
        }
    }
    rects
}

/// `TextLayout::bounds` panics before prepaint has run. A row that was spliced
/// this frame can reach paint with a fresh layout, so probe first.
fn layout_missing(layout: &TextLayout) -> bool {
    layout.line_layouts().is_empty()
}

/// The registry entry containing `position`, else the nearest by vertical
/// distance so a drag through a gutter or between blocks clamps sensibly.
fn registry_point(
    registry: &SelectionRegistry<TextGeometry>,
    position: Point<Pixels>,
) -> Option<(usize, usize)> {
    // Elements side by side (table cells) share a vertical range, so ties on
    // y break by horizontal distance rather than taking the first in the row.
    let mut best: Option<(usize, (f32, f32))> = None;
    for (index, entry) in registry.entries().iter().enumerate() {
        if layout_missing(&entry.geometry) {
            continue;
        }
        let bounds = entry.geometry.bounds();
        let dy = if position.y < bounds.top() {
            f32::from(bounds.top() - position.y)
        } else if position.y > bounds.bottom() {
            f32::from(position.y - bounds.bottom())
        } else {
            0.0
        };
        let dx = if position.x < bounds.left() {
            f32::from(bounds.left() - position.x)
        } else if position.x > bounds.right() {
            f32::from(position.x - bounds.right())
        } else {
            0.0
        };
        let score = (dy, dx);
        if best.is_none_or(|(_, best)| score < best) {
            best = Some((index, score));
        }
        if score == (0.0, 0.0) {
            break;
        }
    }
    let (index, _) = best?;
    let offset = match registry.entries()[index]
        .geometry
        .index_for_position(position)
    {
        Ok(offset) | Err(offset) => offset,
    };
    Some((index, offset))
}

/// Whether `position` sits on the popup pill `rect_of` names, with a few
/// pixels of slack so edge clicks near the rounded corners still register.
fn cite_button_contains(
    state: &TranscriptSelection,
    rect_of: impl Fn(&Selection) -> Option<[f32; 4]>,
    position: Point<Pixels>,
) -> bool {
    const SLACK: f32 = 4.0;
    let selection = state.selection.borrow();
    rect_of(&selection).is_some_and(|[x, y, w, h]| {
        Bounds::new(
            point(px(x - SLACK), px(y - SLACK)),
            size(px(w + 2.0 * SLACK), px(h + 2.0 * SLACK)),
        )
        .contains(&position)
    })
}

/// Window-space bounds of a component's visible area, recorded at paint time.
/// Selection hit-testing uses it to reject geometry laid out beyond the
/// viewport: a virtualized list paints an overdraw row past the fold whose
/// registered text bounds extend under whatever sits below (the composer),
/// and a press there must not begin an off-screen selection.
pub type SelectionViewport = Rc<RefCell<Option<Bounds<Pixels>>>>;

/// Install the frame's selection mouse listeners.
///
/// These live once per frame at the transcript root rather than once per
/// painted text element: the registry already holds every element's geometry,
/// so three closures replace three-per-element and a mouse move costs one
/// registry scan instead of one dispatch per visible paragraph.
pub fn install_selection_input(
    window: &mut Window,
    state: &TranscriptSelection,
    viewport: Option<SelectionViewport>,
) {
    window.on_mouse_event({
        let state = state.clone();
        let viewport = viewport.clone();
        move |event: &MouseDownEvent, phase, window, _| {
            if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                return;
            }
            {
                let mut motion = state.motion.borrow_mut();
                motion.pointer = Some(event.position);
                motion.anchor_point = Some(event.position);
                motion.velocity = 0.0;
            }
            // A press on either popup pill must not clear the selection: the
            // release below finishes that action, so the pill has to survive
            // until then. The contains checks take their own short borrows
            // and must finish before the mutable flag borrow begins.
            let on_copy =
                cite_button_contains(&state, |selection| selection.copy_button(), event.position);
            let on_cite = if on_copy {
                false
            } else {
                cite_button_contains(&state, |selection| selection.cite_button(), event.position)
            };
            let action = if on_copy {
                PressAction::Copy
            } else if on_cite {
                PressAction::Cite
            } else {
                PressAction::None
            };
            state.selection.borrow_mut().set_press_action(action);
            if action != PressAction::None {
                return;
            }
            // Only text inside the visible area can begin a selection. With
            // no recorded viewport (not painted yet) the whole registry is
            // fair game, matching the pre-viewport behaviour.
            let visible = viewport
                .as_ref()
                .and_then(|viewport| *viewport.borrow())
                .is_none_or(|bounds| bounds.contains(&event.position));
            let registry = state.registry.borrow();
            let hit = if visible {
                registry.entries().iter().enumerate().find(|(_, entry)| {
                    !layout_missing(&entry.geometry)
                        && entry.geometry.bounds().contains(&event.position)
                })
            } else {
                None
            };
            let mut selection = state.selection.borrow_mut();
            match hit {
                Some((_, entry)) => {
                    let offset = match entry.geometry.index_for_position(event.position) {
                        Ok(offset) | Err(offset) => offset,
                    };
                    match event.click_count {
                        2 => selection.begin_with_span(
                            entry.key.clone(),
                            entry.text.clone(),
                            word_range(&entry.text, offset),
                            SelectionMode::Word,
                        ),
                        count if count >= 3 => selection.begin_with_span(
                            entry.key.clone(),
                            entry.text.clone(),
                            line_range(&entry.text, offset),
                            SelectionMode::Line,
                        ),
                        _ => selection.begin(entry.key.clone(), offset),
                    }
                    drop(selection);
                    drop(registry);
                    window.refresh();
                }
                None => {
                    let had_selection = !selection.is_empty();
                    selection.clear();
                    drop(selection);
                    drop(registry);
                    if had_selection {
                        window.refresh();
                    }
                }
            }
        }
    });

    window.on_mouse_event({
        let state = state.clone();
        let viewport = viewport;
        move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !event.dragging() {
                return;
            }
            let velocity = edge_velocity(event.position, viewport.as_ref());
            {
                let mut motion = state.motion.borrow_mut();
                motion.pointer = Some(event.position);
                motion.velocity = velocity;
            }
            if resolve_drag(&state, event.position) {
                window.refresh();
            }
            // The pointer holding past an edge keeps scrolling and re-resolving
            // through a ticker: mouse events stop when the mouse stops moving.
            if velocity != 0.0 {
                spawn_auto_scroll(window, &state, cx);
            }
        }
    });

    window.on_mouse_event({
        let state = state.clone();
        move |event: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            // Popup activation: the press and release landed on the same
            // pill. The handler is invoked straight from here — the pills
            // never register their own click handlers, so nothing can race
            // them.
            let action = state.selection.borrow_mut().take_press_action();
            if action != PressAction::None {
                let inside = match action {
                    PressAction::Copy => cite_button_contains(
                        &state,
                        |selection| selection.copy_button(),
                        event.position,
                    ),
                    PressAction::Cite => cite_button_contains(
                        &state,
                        |selection| selection.cite_button(),
                        event.position,
                    ),
                    PressAction::None => false,
                };
                let text = state.selection.borrow().selected_text();
                let cite_ready = inside
                    && match action {
                        PressAction::Cite => text
                            .as_deref()
                            .map(|text| format_cite_quote(text).is_some())
                            .unwrap_or(false),
                        _ => text.is_some(),
                    };
                if inside
                    && cite_ready
                    && let Some(text) = text
                {
                    state.selection.borrow_mut().clear();
                    window.refresh();
                    match action {
                        PressAction::Copy => {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                        }
                        PressAction::Cite => {
                            if let Some(quote) = format_cite_quote(&text)
                                && let Some(handler) = state.cite_handler()
                            {
                                (handler)(quote, window, cx);
                            }
                        }
                        PressAction::None => {}
                    }
                    return;
                }
                // Missed the pill or nothing to act on: dismiss like any press.
                state.selection.borrow_mut().clear();
                window.refresh();
                return;
            }
            let key = state.selection.borrow().anchor().cloned();
            let Some(key) = key else {
                return;
            };
            let finished = state.selection.borrow_mut().end_drag(&key);
            {
                let mut motion = state.motion.borrow_mut();
                motion.velocity = 0.0;
                motion.epoch = motion.epoch.wrapping_add(1);
            }
            // The popup anchors from the live registry at render time, so
            // finishing a drag only needs a repaint for it to appear.
            if finished.is_some() {
                window.refresh();
            }
        }
    });
}

/// Signed scroll velocity for a pointer past the transcript's viewport edge,
/// in pixels per second; zero when it is inside. Speed ramps with how far
/// past the edge the pointer holds.
fn edge_velocity(position: Point<Pixels>, viewport: Option<&SelectionViewport>) -> f32 {
    const ZONE: f32 = 36.0;
    const SPEED: f32 = 480.0;
    let Some(bounds) = viewport.and_then(|viewport| *viewport.borrow()) else {
        return 0.0;
    };
    let penetration = if position.y < bounds.top() {
        f32::from(bounds.top() - position.y)
    } else if position.y > bounds.bottom() {
        f32::from(position.y - bounds.bottom())
    } else {
        return 0.0;
    };
    let direction = if position.y < bounds.top() { -1.0 } else { 1.0 };
    direction * SPEED * (penetration / ZONE).min(2.0)
}

/// Resolve the live drag's spans against the registry for `position`. True
/// when they changed. The anchor may have scrolled out of the frame: when its
/// recorded mouse-down point sits beyond the visible extremes, the anchor
/// clamps to the first or last visible element so the selection keeps
/// growing; between elements (a spliced row) the existing spans stand.
pub(crate) fn resolve_drag(state: &TranscriptSelection, position: Point<Pixels>) -> bool {
    let registry = state.registry.borrow();
    let anchor = {
        let selection = state.selection.borrow();
        selection
            .anchor()
            .cloned()
            .and_then(|key| selection.drag_anchor(&key).map(|offset| (key, offset)))
            .and_then(|(key, offset)| match registry.position(&key) {
                Some(index) => Some((index, offset)),
                None => {
                    let entries = registry.entries();
                    let first = entries.first()?;
                    let last = entries.last()?;
                    let anchor_point = state.motion.borrow().anchor_point?;
                    if anchor_point.y < first.geometry.bounds().top() {
                        Some((0usize, 0usize))
                    } else if anchor_point.y > last.geometry.bounds().bottom() {
                        Some((entries.len() - 1, last.text.len()))
                    } else {
                        None
                    }
                }
            })
    };
    let Some((anchor_index, anchor_offset)) = anchor else {
        return false;
    };
    let Some(head) = registry_point(&registry, position) else {
        return false;
    };
    // Word- and line-seeded drags grow by whole units: snap the head outward
    // in the direction it moved past the anchor.
    let head = {
        let (head_index, head_offset) = head;
        let mode = state.selection.borrow().mode();
        if mode == SelectionMode::Char {
            head
        } else {
            let forward = head_index > anchor_index
                || (head_index == anchor_index && head_offset >= anchor_offset);
            let text = registry.entries()[head_index].text.clone();
            (
                head_index,
                clamp_boundary(&text, snap_head(&text, head_offset, mode, forward)),
            )
        }
    };
    let spans = registry.resolve((anchor_index, anchor_offset), head);
    drop(registry);
    state.selection.borrow_mut().set_spans(spans)
}

/// Drive the drag auto-scroll: while the pointer holds past an edge, scroll
/// by its velocity each frame and re-resolve the selection from the stored
/// pointer, so content scrolling under a stationary pointer extends the
/// selection.
fn spawn_auto_scroll(window: &Window, state: &TranscriptSelection, cx: &mut App) {
    let Some(scroller) = state.scroller.borrow().clone() else {
        return;
    };
    {
        let mut motion = state.motion.borrow_mut();
        if motion.ticker_running {
            return;
        }
        motion.ticker_running = true;
    }
    let state = state.clone();
    let handle = window.window_handle();
    let epoch = state.motion.borrow().epoch;
    let frame = crate::primitives::ANIMATION_FRAME_INTERVAL;
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(frame).await;
            let running = {
                let motion = state.motion.borrow();
                state.selection.borrow().is_dragging() && motion.epoch == epoch
            };
            if !running {
                state.motion.borrow_mut().ticker_running = false;
                break;
            }
            let (velocity, pointer) = {
                let motion = state.motion.borrow();
                (motion.velocity, motion.pointer)
            };
            if velocity == 0.0 {
                continue;
            }
            let _ = cx.update_window(handle, |_, window, cx| {
                scroller(velocity * frame.as_secs_f32(), window, cx);
                if let Some(pointer) = pointer {
                    resolve_drag(&state, pointer);
                }
                window.refresh();
            });
        }
    })
    .detach();
}

/// One step of keyboard caret movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaretDirection {
    Left,
    Right,
    Up,
    Down,
}

/// Move a keyboard-selection caret one step from `(entry index, byte offset)`.
///
/// Vertical steps preserve the caret's x column and cross into the element
/// holding the adjacent visual row; horizontal steps cross at element
/// boundaries. `None` means the caret is already at the visible registry's
/// edge in that direction — the caller scrolls and the next press continues.
pub(crate) fn move_caret(
    registry: &SelectionRegistry<TextGeometry>,
    caret: (usize, usize),
    direction: CaretDirection,
) -> Option<(usize, usize)> {
    let entries = registry.entries();
    let (ix, offset) = caret;
    let entry = entries.get(ix)?;
    match direction {
        CaretDirection::Left => {
            if offset > 0 {
                let offset = clamp_boundary(&entry.text, offset);
                let prev = entry.text[..offset].chars().next_back();
                Some((ix, prev.map_or(0, |ch| offset - ch.len_utf8())))
            } else if ix > 0 {
                Some((ix - 1, entries[ix - 1].text.len()))
            } else {
                None
            }
        }
        CaretDirection::Right => {
            if offset < entry.text.len() {
                let offset = clamp_boundary(&entry.text, offset);
                let next = entry.text[offset..].chars().next()?;
                Some((ix, offset + next.len_utf8()))
            } else if ix + 1 < entries.len() {
                Some((ix + 1, 0))
            } else {
                None
            }
        }
        CaretDirection::Up | CaretDirection::Down => {
            let layout = &entry.geometry;
            if layout_missing(layout) {
                return None;
            }
            let position = layout.position_for_index(offset)?;
            let line_height = layout.line_height();
            let target_y = match direction {
                CaretDirection::Up => position.y - line_height,
                _ => position.y + line_height,
            };
            // The element holding, or nearest, the target visual row.
            let (target_ix, target) = entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| !layout_missing(&entry.geometry))
                .min_by(|(_, a), (_, b)| {
                    let distance = |entry: &RegisteredText<TextGeometry>| {
                        let bounds = entry.geometry.bounds();
                        if target_y < bounds.top() {
                            f32::from(bounds.top() - target_y)
                        } else if target_y > bounds.bottom() {
                            f32::from(target_y - bounds.bottom())
                        } else {
                            0.0
                        }
                    };
                    distance(a)
                        .partial_cmp(&distance(b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })?;
            let new_offset = match target
                .geometry
                .index_for_position(point(position.x, target_y))
            {
                Ok(offset) | Err(offset) => offset,
            };
            let new_offset = clamp_boundary(&target.text, new_offset);
            if target_ix == ix && new_offset == offset {
                // The step landed back on the caret: the target row lies
                // beyond the visible registry.
                return None;
            }
            Some((target_ix, new_offset))
        }
    }
}

/// Per-top-level-block ordinal stride: an element's ordinal is
/// `block_index << 16 | position_within_block`. Deriving keys from the
/// block's document index rather than a running document counter means a
/// walk that skips leading blocks ([`markdown_tail`]) hands every rendered
/// block exactly the flatten-cache and veil keys a full walk would, so the
/// two can alternate without thrashing either.
const BLOCK_ORDINAL_STRIDE_BITS: u32 = 16;

fn block_ordinal_base(block_ix: usize) -> usize {
    block_ix << BLOCK_ORDINAL_STRIDE_BITS
}

/// Render a markdown body. Returns `None` when it has no content.
pub fn markdown<'a>(view: &'a MarkdownView, ctx: &Ctx<'a>) -> Option<AnyElement> {
    markdown_capped(view, ctx, usize::MAX)
}

/// Convenience helper to parse and render a markdown string into a styled element tree.
pub fn render_markdown(text: &str, theme: &Theme) -> AnyElement {
    let mut view = MarkdownView::new();
    view.set_text(text, false);
    let palette = Palette::from_theme(theme);
    let selection = TranscriptSelection::default();
    let ctx = Ctx::new("md-block", &palette, Metrics::BODY, selection);
    if let Some(el) = markdown(&view, &ctx) {
        el
    } else {
        div()
            .text_size(px(Metrics::BODY.text_size))
            .line_height(px(Metrics::BODY.line_height))
            .text_color(palette.text)
            .child(text.to_string())
            .into_any_element()
    }
}

/// Render a single top-level markdown block by index for virtualized lists.
pub fn render_markdown_block<'a>(
    view: &'a MarkdownView,
    ctx: &Ctx<'a>,
    block_ix: usize,
) -> Option<AnyElement> {
    let block = view.get_block(block_ix)?;
    view.sync_style(ctx.palette, &ctx.metrics);
    let ctx = ctx.with_cache(view);
    let base = block_ordinal_base(block_ix);
    ctx.next_ordinal.set(base);
    Some(render_block(block, &ctx))
}

/// Like [`markdown`], but builds only the trailing `max_blocks` top-level
/// blocks. The live reasoning peek shows a tail-pinned viewport while a
/// thought streams, and building the whole growing document every pulse tick
/// made a long think O(document) per frame; the cap makes it O(window).
pub fn markdown_tail<'a>(
    view: &'a MarkdownView,
    ctx: &Ctx<'a>,
    max_blocks: usize,
) -> Option<AnyElement> {
    markdown_capped(view, ctx, max_blocks.max(1))
}

fn markdown_capped<'a>(
    view: &'a MarkdownView,
    ctx: &Ctx<'a>,
    max_blocks: usize,
) -> Option<AnyElement> {
    let blocks = view.blocks().collect::<Vec<_>>();
    let Some((&last, leading)) = blocks.split_last() else {
        if ctx.animate_streaming && view.streaming.get() {
            let mut veil = view.veil.borrow_mut();
            veil.begin_frame();
            veil.finish_frame();
        }
        return None;
    };

    view.sync_style(ctx.palette, &ctx.metrics);
    let ctx = ctx.with_cache(view);
    if ctx.animate_streaming && view.streaming.get() {
        view.veil.borrow_mut().begin_frame();
    }
    let first = blocks.len().saturating_sub(max_blocks);
    let mut children = Vec::with_capacity(blocks.len() - first);
    for (block_ix, block) in leading.iter().enumerate().skip(first) {
        ctx.next_ordinal.set(block_ordinal_base(block_ix));
        children.push(render_block(block, &ctx));
        debug_assert!(
            ctx.next_ordinal.get() - block_ordinal_base(block_ix) < 1 << BLOCK_ORDINAL_STRIDE_BITS,
            "a single block overflowed its ordinal stride"
        );
    }
    // Everything before the final block is settled, so its flattened elements
    // stay cacheable across appends.
    let last_base = block_ordinal_base(blocks.len() - 1);
    ctx.next_ordinal.set(last_base);
    view.volatile_from.set(last_base);
    children.push(render_block(last, &ctx));
    if ctx.animate_streaming && view.streaming.get() {
        // Every element visible on the attach pass has synchronously adopted
        // its baseline. Elements introduced by later appends should now fade.
        view.veil.borrow_mut().finish_frame();
    }

    Some(
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(ctx.metrics.block_gap))
            .children(children)
            .into_any_element(),
    )
}

fn render_block(block: &Block, ctx: &Ctx) -> AnyElement {
    ctx.starts_block.set(true);
    match block {
        Block::Paragraph { runs } => {
            let key = ctx.next_key();
            let flat = ctx.flat(key.index, || {
                flatten_sized(
                    runs,
                    ctx.palette,
                    FontWeight::NORMAL,
                    ctx.palette.text,
                    ctx.metrics.text_size,
                    ctx.cwd.as_deref(),
                )
            });
            div()
                .w_full()
                .min_w_0()
                .text_size(px(ctx.metrics.text_size))
                .line_height(px(ctx.metrics.line_height))
                .child(text_element(&flat, key, ctx))
                .into_any_element()
        }
        Block::Heading { level, runs } => {
            let (size, line_height, weight) = heading_metrics(*level, &ctx.metrics);
            let key = ctx.next_key();
            let flat = ctx.flat(key.index, || {
                flatten_sized(
                    runs,
                    ctx.palette,
                    weight,
                    ctx.palette.text,
                    size,
                    ctx.cwd.as_deref(),
                )
            });
            div()
                .w_full()
                .min_w_0()
                .when(*level <= 2, |element| element.pt(px(4.0)))
                .text_size(px(size))
                .line_height(px(line_height))
                .child(text_element(&flat, key, ctx))
                .into_any_element()
        }
        Block::Image { url, alt } => render_image(url, alt, ctx),
        Block::Math { latex } => render_math_block(latex, ctx),
        Block::CodeBlock { language, code } => render_code_block(language.as_deref(), code, ctx),
        Block::BlockQuote { children } => {
            let rendered = children
                .iter()
                .map(|child| render_block(child, ctx))
                .collect::<Vec<_>>();
            div()
                .w_full()
                .min_w_0()
                .flex()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(2.0))
                        .flex_none()
                        .rounded_full()
                        .bg(ctx.palette.border),
                )
                .child(
                    div()
                        // flex_auto, not flex_1: a zero flex-basis erases the
                        // content's intrinsic width, collapsing shrink-wrapped
                        // user bubbles to the quote bar.
                        .flex_auto()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(ctx.metrics.block_gap))
                        .children(rendered),
                )
                .into_any_element()
        }
        Block::List {
            ordered_start,
            items,
        } => render_list(*ordered_start, items, ctx),
        Block::Table {
            header,
            rows,
            align,
        } => render_table(header, rows, align, ctx),
        Block::Rule => div()
            .w_full()
            .h(px(1.0))
            .my(px(4.0))
            .bg(ctx.palette.border)
            .into_any_element(),
    }
}

fn render_list(ordered_start: Option<u64>, items: &[ListItem], ctx: &Ctx) -> AnyElement {
    let marker_width = if ordered_start.is_some() { 22.0 } else { 14.0 };
    let rendered = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let marker = match (ordered_start, item.task) {
                (_, Some(checked)) => div()
                    .w(px(marker_width))
                    .flex_none()
                    .flex()
                    .justify_start()
                    .child(checkbox(checked, ctx))
                    .into_any_element(),
                (Some(start), None) => {
                    marker_text(format!("{}.", start + index as u64), marker_width, ctx)
                }
                (None, None) => marker_text("•".to_owned(), marker_width, ctx),
            };
            let blocks = item
                .blocks
                .iter()
                .map(|block| render_block(block, ctx))
                .collect::<Vec<_>>();
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_start()
                .child(marker)
                .child(
                    div()
                        // flex_auto, not flex_1: a zero flex-basis erases the
                        // content's intrinsic width, collapsing shrink-wrapped
                        // user bubbles to the marker column.
                        .flex_auto()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(ctx.metrics.block_gap * 0.6))
                        .children(blocks),
                )
                .into_any_element()
        })
        .collect::<Vec<_>>();

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(ctx.metrics.block_gap * 0.5))
        .children(rendered)
        .into_any_element()
}

/// A list marker. Markers are not selectable: they are generated ornament, not
/// content the user typed, so they stay out of the selection registry.
fn marker_text(label: String, width: f32, ctx: &Ctx) -> AnyElement {
    div()
        .w(px(width))
        .flex_none()
        .text_size(px(ctx.metrics.text_size))
        .line_height(px(ctx.metrics.line_height))
        .text_color(ctx.palette.tertiary)
        .child(SharedString::from(label))
        .into_any_element()
}

fn checkbox(checked: bool, ctx: &Ctx) -> AnyElement {
    let box_size = (ctx.metrics.text_size * 0.92).round();
    div()
        .size(px(box_size))
        .my(px(((ctx.metrics.line_height - box_size) / 2.0).max(0.0)))
        .flex_none()
        .rounded(px(3.0))
        .border_1()
        .border_color(if checked {
            ctx.palette.accent
        } else {
            ctx.palette.border
        })
        .when(checked, |element| element.bg(ctx.palette.accent))
        .flex()
        .items_center()
        .justify_center()
        .when(checked, |element| {
            element.child(crate::primitives::icon(
                "icons/check.svg",
                box_size - 4.0,
                ctx.palette.inset,
            ))
        })
        .into_any_element()
}

/// An inline image. Data URLs decode in place; anything else is handed to GPUI
/// to load. The alt text renders beneath as a caption when there is one, so a
/// failed or slow load still says what it was.
/// Workspace-local image targets (`![alt](path)` without a scheme) go through
/// the authenticated fs endpoint; everything else keeps GPUI's own loaders.
fn render_image(url: &str, alt: &str, ctx: &Ctx) -> AnyElement {
    if let Some(image) =
        crate::chat::image::workspace_chat_image(url, alt, ctx.cwd.as_deref(), None)
    {
        return image;
    }
    const MAX_HEIGHT: f32 = 320.0;

    let key = ctx.next_key();
    let id = SharedString::from(format!("image-{}-{}", key.row, key.index));
    let image = match decode_data_url(url) {
        Some(decoded) => img(decoded).id(id),
        None => img(url.to_owned()).id(id),
    };
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.0))
        .child(
            image
                .max_w(relative(1.0))
                .max_h(px(MAX_HEIGHT))
                .rounded(px(6.0))
                .object_fit(gpui::ObjectFit::ScaleDown),
        )
        .when(!alt.trim().is_empty(), |element| {
            element.child(
                div()
                    .text_size(px(ctx.metrics.text_size - 2.0))
                    .line_height(px(ctx.metrics.line_height - 4.0))
                    .text_color(ctx.palette.ghost)
                    .text_center()
                    .child(SharedString::from(alt.to_owned())),
            )
        })
        .into_any_element()
}

/// A display formula on its own line. RaTeX typesets it at a slightly larger
/// size, centred; one that cannot be typeset (still streaming, or invalid)
/// shows its source as code so nothing silently disappears.
fn render_math_block(latex: &str, ctx: &Ctx) -> AnyElement {
    let key = ctx.next_key();
    let size = ctx.metrics.text_size * 1.25;
    match math::render(latex, MathMode::Display, size, rgb_of(ctx.palette.text)) {
        Some(formula) => {
            let id = SharedString::from(format!("math-{}-{}", key.row, key.index));
            div()
                .w_full()
                .min_w_0()
                .flex()
                .justify_center()
                .child(
                    img(formula.image.clone())
                        .id(id)
                        .w(px(formula.width))
                        .h(px(formula.height))
                        .max_w(relative(1.0))
                        .object_fit(gpui::ObjectFit::ScaleDown),
                )
                .into_any_element()
        }
        None => {
            let runs = [InlineRun {
                text: latex.trim().to_owned(),
                style: super::parser::InlineStyle {
                    code: true,
                    ..Default::default()
                },
            }];
            let flat = ctx.flat(key.index, || {
                flatten(
                    &runs,
                    ctx.palette,
                    FontWeight::NORMAL,
                    ctx.palette.text,
                    ctx.cwd.as_deref(),
                )
            });
            div()
                .w_full()
                .min_w_0()
                .text_size(px(ctx.metrics.text_size))
                .line_height(px(ctx.metrics.line_height))
                .child(text_element(&flat, key, ctx))
                .into_any_element()
        }
    }
}

const CODE_COPY_FEEDBACK_DURATION: Duration = Duration::from_secs(3);
type CodeCopyFeedback = Rc<RefCell<HashMap<usize, u64>>>;

fn begin_code_copy_feedback(feedback: &CodeCopyFeedback, ordinal: usize) -> u64 {
    let mut feedback = feedback.borrow_mut();
    let generation = feedback
        .get(&ordinal)
        .copied()
        .unwrap_or_default()
        .wrapping_add(1);
    feedback.insert(ordinal, generation);
    generation
}

fn clear_code_copy_feedback(feedback: &CodeCopyFeedback, ordinal: usize, generation: u64) -> bool {
    let mut feedback = feedback.borrow_mut();
    if feedback.get(&ordinal) != Some(&generation) {
        return false;
    }
    feedback.remove(&ordinal);
    true
}

fn show_code_copied(feedback: CodeCopyFeedback, ordinal: usize, cx: &mut gpui::App) {
    let generation = begin_code_copy_feedback(&feedback, ordinal);
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(CODE_COPY_FEEDBACK_DURATION)
            .await;
        if clear_code_copy_feedback(&feedback, ordinal, generation) {
            cx.refresh();
        }
    })
    .detach();
}

/// Decode a `data:` image URL. Shared with the transcript's tool-output images.
pub fn decode_data_url(url: &str) -> Option<std::sync::Arc<gpui::Image>> {
    crate::chat::image::cached_data_uri_image(url)
}

fn is_markdown_fence(language: Option<&str>) -> bool {
    language.is_some_and(|tag| {
        matches!(
            tag.trim().to_ascii_lowercase().as_str(),
            "markdown" | "md" | "mdx"
        )
    })
}

fn render_code_block(language: Option<&str>, code: &str, ctx: &Ctx) -> AnyElement {
    let key = ctx.next_key();
    // A fence still streaming is shown as source: half-parsed markdown would
    // reflow on every delta.
    let rendered_markdown = is_markdown_fence(language)
        && ctx.cache.is_some_and(|view| {
            !view.streaming.get() && !view.source_code_blocks.borrow().contains(&key.index)
        });
    let mode_toggle = is_markdown_fence(language)
        .then_some(ctx.cache)
        .flatten()
        .filter(|view| !view.streaming.get())
        .map(|view| (view.source_code_blocks.clone(), rendered_markdown));
    // Tokenizing is the most expensive flatten in the document, so a settled
    // code block is exactly the case the cache exists for.
    let flat = ctx.flat(key.index, || {
        let reg = syntax::LanguageRegistry::builtin();
        let lang = language.and_then(|tag| reg.for_name(tag).or_else(|| reg.for_extension(tag)));
        let mut code_font = font(MONO_FAMILY);
        code_font.weight = FontWeight::NORMAL;
        FlatText {
            text: SharedString::from(code.to_owned()),
            runs: code_runs(code, lang, &code_font, ctx.palette),
            links: Vec::new(),
            code_ranges: Vec::new(),
            icons: Vec::new(),
        }
    });
    let label = language
        .filter(|language| !language.is_empty())
        .map(|language| language.to_ascii_lowercase());
    // Reuse the cached shaped string. Settled code blocks render every frame,
    // so cloning the whole source here would turn the copy affordance into a
    // permanent O(code length) render cost; allocate only when it is invoked.
    let copy_content = flat.text.clone();
    let keyboard_copy_content = copy_content.clone();
    let copy_feedback = ctx.cache.map(|view| view.copied_code_blocks.clone());
    let copied = copy_feedback
        .as_ref()
        .is_some_and(|feedback| feedback.borrow().contains_key(&key.index));
    let keyboard_copy_feedback = copy_feedback.clone();
    let ordinal = key.index;
    let copy_button = div()
        .id(SharedString::from(format!(
            "copy-code-{}-{}",
            key.row, key.index
        )))
        .tab_index(0)
        .size(px(24.0))
        .flex_none()
        .rounded(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_default()
        .focus_visible(|style| style.border_1().border_color(ctx.palette.accent))
        .hover(|style| style.bg(ctx.palette.overlay))
        .child(crate::primitives::icon(
            if copied {
                "icons/check.svg"
            } else {
                "icons/copy.svg"
            },
            11.0,
            ctx.palette.ghost,
        ))
        .tooltip(Tooltip::text(if copied { "Copied!" } else { "Copy code" }))
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copy_content.to_string()));
            if let Some(feedback) = copy_feedback.clone() {
                show_code_copied(feedback, ordinal, cx);
            }
        })
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.write_to_clipboard(ClipboardItem::new_string(keyboard_copy_content.to_string()));
                if let Some(feedback) = keyboard_copy_feedback.clone() {
                    show_code_copied(feedback, ordinal, cx);
                }
                cx.stop_propagation();
            }
        });

    let nested_body = if rendered_markdown {
        ctx.cache.and_then(|view| {
            let nested = view.nested_view(key.index, code);
            let nested = nested.borrow();
            let palette = ctx.palette;
            let inner = Ctx::new(
                format!("{}/md{}", key.row, key.index),
                palette,
                ctx.metrics,
                ctx.selection.clone(),
            );
            let inner = inner.with_cwd(ctx.cwd.clone());
            let inner = match &ctx.link_handler {
                Some(handler) => inner.with_link_handler(handler.clone()),
                None => inner,
            };
            markdown(&nested, &inner)
        })
    } else {
        None
    };

    div()
        .id(SharedString::from(format!(
            "code-block-{}-{}",
            key.row, key.index
        )))
        .tab_group()
        .tab_stop(false)
        .w_full()
        .min_w_0()
        .rounded(px(8.0))
        .border_1()
        .border_color(ctx.palette.border)
        .bg(ctx.palette.inset)
        .overflow_hidden()
        .child(
            div()
                .w_full()
                .h(px(28.0))
                .pl(px(10.0))
                .pr(px(2.0))
                .flex()
                .items_center()
                .border_b_1()
                .border_color(ctx.palette.border)
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(10.0))
                        .line_height(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ctx.palette.ghost)
                        .when_some(label, |element, label| {
                            if let Some(icon_path) = file_icon_for_language(&label) {
                                element
                                    .child(file_icon(icon_path, 13.0))
                                    .child(SharedString::from(label))
                            } else {
                                element.child(SharedString::from(label))
                            }
                        }),
                )
                .when_some(mode_toggle, |header, (modes, rendered)| {
                    let ordinal = key.index;
                    header.child(
                        div()
                            .id(SharedString::from(format!(
                                "code-mode-{}-{}",
                                key.row, key.index
                            )))
                            .h(px(20.0))
                            .px(px(7.0))
                            .mr(px(4.0))
                            .flex()
                            .items_center()
                            .rounded(px(5.0))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ctx.palette.ghost)
                            .cursor_default()
                            .hover(|style| style.bg(ctx.palette.overlay))
                            .tooltip(Tooltip::text(if rendered {
                                "Show source"
                            } else {
                                "Show preview"
                            }))
                            .on_click(move |_, _, cx| {
                                let mut modes = modes.borrow_mut();
                                if !modes.remove(&ordinal) {
                                    modes.insert(ordinal);
                                }
                                drop(modes);
                                cx.refresh_windows();
                            })
                            .child(if rendered { "Source" } else { "Preview" }),
                    )
                })
                .child(copy_button),
        )
        .child(
            div()
                .id(SharedString::from(format!(
                    "code-{}-{}",
                    key.row, key.index
                )))
                .w_full()
                .min_w_0()
                .px(px(10.0))
                .py(px(8.0))
                .child(match nested_body {
                    Some(body) => body,
                    None => div()
                        .w_full()
                        .min_w_0()
                        .whitespace_normal()
                        .text_size(px(ctx.metrics.code_text_size))
                        .line_height(px(ctx.metrics.code_line_height))
                        .text_color(ctx.palette.secondary)
                        .child(text_element(&flat, key, ctx))
                        .into_any_element(),
                }),
        )
        .into_any_element()
}

/// `TextRun`s that tile `code` exactly, colored by tree-sitter/lumis syntax highlighting.
/// Every run shares one font, so the shaped width of a line is identical with or without
/// highlighting — the property that makes coloring safe to defer.
fn code_runs(
    code: &str,
    lang: Option<&'static syntax::Language>,
    code_font: &Font,
    palette: &Palette,
) -> Vec<TextRun> {
    let plain = palette.secondary;
    if code.is_empty() {
        return Vec::new();
    }

    let mut runs: Vec<TextRun> = Vec::new();
    let push = |runs: &mut Vec<TextRun>, len: usize, color: Hsla| {
        if len == 0 {
            return;
        }
        match runs.last_mut() {
            Some(last) if last.color == color => last.len += len,
            _ => runs.push(TextRun {
                len,
                font: code_font.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            }),
        }
    };

    let Some(lang) = lang else {
        push(&mut runs, code.len(), plain);
        return runs;
    };

    let theme_preset = if palette.is_dark {
        syntax::ThemePreset::GitHubDark
    } else {
        syntax::ThemePreset::GitHubLight
    };

    let highlighted = syntax::highlight_themed(code, Some(lang), 0, Some(theme_preset));

    let char_to_byte: Option<Vec<usize>> = if code.is_ascii() {
        None
    } else {
        let mut table: Vec<usize> = code.char_indices().map(|(b, _)| b).collect();
        table.push(code.len());
        Some(table)
    };

    let to_byte = |char_offset: usize| -> usize {
        if let Some(ref table) = char_to_byte {
            table.get(char_offset).copied().unwrap_or(code.len())
        } else {
            char_offset.min(code.len())
        }
    };

    let mut cursor = 0;
    for span in highlighted.spans {
        let byte_start = to_byte(span.start).min(code.len());
        let byte_end = to_byte(span.end).min(code.len());

        if byte_start > cursor {
            push(&mut runs, byte_start - cursor, plain);
            cursor = byte_start;
        }

        if byte_end > cursor {
            let color = span
                .color
                .map(|(r, g, b)| {
                    gpui::rgb(((r as u32) << 16) | ((g as u32) << 8) | (b as u32)).into()
                })
                .unwrap_or_else(|| palette.capture_color(span.capture));
            push(&mut runs, byte_end - cursor, color);
            cursor = byte_end;
        }
    }

    if cursor < code.len() {
        push(&mut runs, code.len() - cursor, plain);
    }

    runs
}

fn render_table(
    header: &[Vec<InlineRun>],
    rows: &[Vec<Vec<InlineRun>>],
    align: &[TableAlign],
    ctx: &Ctx,
) -> AnyElement {
    let columns = header
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    if columns == 0 {
        return div().into_any_element();
    }
    let widths = column_widths(header, rows, columns);
    let scroll_id = ctx.next_key();

    // A table wider than its container scrolls rather than crushing its
    // columns: each column keeps a readable minimum, so the content width can
    // exceed the viewport and the wrapper scrolls it. The wrapper needs an id
    // — scroll styling lives on stateful divs only.
    const MIN_COLUMN: f32 = 110.0;
    let mut table = div()
        .w_full()
        .min_w(px(columns as f32 * MIN_COLUMN))
        .rounded(px(8.0))
        .border_1()
        .border_color(ctx.palette.border)
        .overflow_hidden()
        .flex()
        .flex_col();

    if !header.is_empty() {
        table = table.child(
            table_row(header, &widths, align, ctx, FontWeight::SEMIBOLD, true)
                .bg(ctx.palette.overlay),
        );
    }
    for (index, row) in rows.iter().enumerate() {
        table = table.child(table_row(
            row,
            &widths,
            align,
            ctx,
            FontWeight::NORMAL,
            index + 1 < rows.len(),
        ));
    }
    div()
        .id(gpui::ElementId::Name(
            format!("table-scroll-{}-{}", scroll_id.row, scroll_id.index).into(),
        ))
        .w_full()
        .min_w_0()
        .overflow_x_scroll()
        .child(table)
        .into_any_element()
}

fn table_row(
    cells: &[Vec<InlineRun>],
    widths: &[f32],
    align: &[TableAlign],
    ctx: &Ctx,
    weight: FontWeight,
    divider: bool,
) -> gpui::Div {
    let mut row = div()
        .w_full()
        .min_w_0()
        .flex()
        .items_start()
        .when(divider, |element| {
            element.border_b_1().border_color(ctx.palette.border)
        });
    for (index, cell) in cells.iter().enumerate() {
        let key = ctx.next_key();
        let flat = ctx.flat(key.index, || {
            flatten_sized(
                cell,
                ctx.palette,
                weight,
                ctx.palette.text,
                ctx.metrics.text_size,
                ctx.cwd.as_deref(),
            )
        });
        let alignment = align.get(index).copied().unwrap_or_default();
        row = row.child(
            div()
                .w(relative(widths.get(index).copied().unwrap_or(0.0)))
                .min_w_0()
                .px(px(9.0))
                .py(px(6.0))
                .text_size(px(ctx.metrics.text_size - 0.5))
                .line_height(px(ctx.metrics.line_height - 2.0))
                .map(|element| match alignment {
                    TableAlign::Left => element,
                    TableAlign::Center => element.items_center().text_center(),
                    TableAlign::Right => element.items_end().text_right(),
                })
                .child(text_element(&flat, key, ctx)),
        );
    }
    row
}

/// Content-proportional column widths as fractions of the table, floored so a
/// narrow column stays readable.
fn column_widths(
    header: &[Vec<InlineRun>],
    rows: &[Vec<Vec<InlineRun>>],
    columns: usize,
) -> Vec<f32> {
    const MIN_FRACTION_SCALE: f32 = 0.55;

    let mut content = vec![0.0f32; columns];
    let mut note = |index: usize, cell: &Vec<InlineRun>| {
        if let Some(slot) = content.get_mut(index) {
            let length = cell
                .iter()
                .map(|run| run.text.chars().count())
                .sum::<usize>();
            *slot = slot.max(length as f32);
        }
    };

    for (index, cell) in header.iter().enumerate() {
        note(index, cell);
    }
    for row in rows {
        for (index, cell) in row.iter().enumerate() {
            note(index, cell);
        }
    }

    let sum = content.iter().sum::<f32>();
    if sum == 0.0 || columns == 0 {
        return vec![1.0 / columns.max(1) as f32; columns];
    }

    let even = 1.0 / columns as f32;
    let floor = even * MIN_FRACTION_SCALE;

    let mut widths = content
        .iter()
        .map(|&value| floor.max(value / sum))
        .collect::<Vec<_>>();

    let adjusted_sum = widths.iter().sum::<f32>();
    if adjusted_sum > 0.0 {
        for width in &mut widths {
            *width /= adjusted_sum;
        }
    }
    widths
}
