//! Terminal components ported from GPUI `console-ui/src/terminal/`.

mod actions;
mod pane;
mod theme;

pub use actions::{bracketed_paste, dropped_paths_input, shell_quote_path};
pub use pane::{TerminalPane, estimate_size};
pub use theme::TerminalPalette;
