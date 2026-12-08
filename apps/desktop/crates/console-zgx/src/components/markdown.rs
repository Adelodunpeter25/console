//! Markdown for the zgx transcript, ported from the GPUI renderer in
//! `console-ui/src/markdown/` onto the zgx compose API: one module per source
//! file there, plus `helpers.rs` for the previous module's simple prefix
//! parser.
//!
//! Port adaptations, forced by console-zgx's dependency set:
//! - pulldown-cmark, `regex`, `base64`, `image` and the RaTeX engines are not
//!   dependencies here, so the block/inline grammar is hand-rolled to cover the
//!   same CommonMark + GFM subset (headings, fenced code, quotes, lists with
//!   task markers, tables, rules, emphasis, links, images, math), and bare-URL
//!   linkifying is a character scanner instead of a regex.
//! - Formulas render through [`format_math`], the renderer's own readable
//!   fallback; there is no image-producing typesetter in this crate.
//! - The transcript-wide selection registry and streaming veil are GPUI
//!   internals with no zgx counterpart; zgx's native `selectable` on the
//!   rich-text roots takes their place.

#![allow(dead_code)] // Not wired up yet; ported ahead of its call sites.

pub mod helpers;
pub mod highlight;
pub mod math;
pub mod parser;
pub mod render;
pub mod selection;
pub mod veil;

#[allow(unused_imports)]
// The facade keeps the whole ported API; callers arrive as wiring lands.
pub use helpers::{MarkdownBlock, MarkdownBlockKind, parse_blocks, render_blocks};
#[allow(unused_imports)]
pub use highlight::{Token, TokenClass};
#[allow(unused_imports)]
pub use math::format_math;
#[allow(unused_imports)]
pub use parser::{
    Block, BlockTree, IncrementalParser, InlineRun, InlineStyle, ListItem, TableAlign, TopBlock,
    parse,
};
#[allow(unused_imports)]
pub use render::{
    Ctx, MarkdownView, Metrics, Palette, markdown, render_markdown, render_markdown_block,
};
