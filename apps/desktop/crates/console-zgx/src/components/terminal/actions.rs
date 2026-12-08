//! Paste and file-drop input helpers for the terminal, ported from
//! `console-ui/src/terminal/input.rs`. Keyboard encoding and the Tab
//! keybindings are owned by the zgx `Terminal` itself, so the GPUI
//! `actions.rs` keymap has no counterpart here.

/// Quote a path for pasting into a shell: `'...'` with embedded quotes
/// escaped. Ported from `console-ui/src/terminal/input.rs`.
#[must_use]
pub fn shell_quote_path(path: &std::path::Path) -> String {
    let s = path.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Dropped files become space-joined quoted paths plus a trailing space,
/// ready to type at the prompt. Send the result with [`Terminal::input`].
#[must_use]
pub fn dropped_paths_input(paths: &[std::path::PathBuf]) -> Option<String> {
    if paths.is_empty() {
        return None;
    }
    let mut text = paths
        .iter()
        .map(|p| shell_quote_path(p))
        .collect::<Vec<_>>()
        .join(" ");
    text.push(' ');
    Some(text)
}

/// Bracketed-paste framing for plain text, when the shell opted in. Send the
/// result with [`Terminal::paste`], which already frames when the program
/// asked for it; this helper is for hosts that bypass it.
#[must_use]
pub fn bracketed_paste(text: &str) -> String {
    format!("\x1b[200~{text}\x1b[201~")
}
