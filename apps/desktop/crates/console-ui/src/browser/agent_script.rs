//! Caps the result of agent-supplied JavaScript before it is shown.

/// Largest result (in characters) kept for one script run.
pub const MAX_RESULT_CHARS: usize = 30_000;

/// Cap `text` at `MAX_RESULT_CHARS` characters, marking the cut.
pub fn cap_result(text: String) -> String {
    let total = text.chars().count();
    if total <= MAX_RESULT_CHARS {
        return text;
    }
    let mut cut: String = text.chars().take(MAX_RESULT_CHARS).collect();
    cut.push_str(&format!("\n...[truncated: {total} chars total]"));
    cut
}
