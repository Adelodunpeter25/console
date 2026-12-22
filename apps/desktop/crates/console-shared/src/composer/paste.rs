//! Clipboard text too large to paste inline. The composer collapses these into
//! an uploaded file mention; desktop and Android share this rule so they agree.

/// Paste sizes that collapse into a chip instead of filling the composer.
/// A 5,000-line log is far over both; ordinary code snippets fit under both.
const LARGE_PASTE_MAX_LINES: usize = 25;
const LARGE_PASTE_MAX_BYTES: usize = 4 * 1024;

/// True when `text` would fill the composer as an inline paste.
///
/// Line count matches a text editor: a trailing newline closes the last
/// line rather than opening an empty one.
pub fn is_large_paste(text: &str) -> bool {
    if text.len() > LARGE_PASTE_MAX_BYTES {
        return true;
    }
    let mut lines: usize = text.bytes().filter(|b| *b == b'\n').count() + 1;
    if text.ends_with('\n') {
        lines -= 1;
    }
    lines > LARGE_PASTE_MAX_LINES
}
