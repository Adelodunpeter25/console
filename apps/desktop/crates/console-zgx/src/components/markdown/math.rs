//! Formulas. The GPUI `math.rs` typesets LaTeX with RaTeX and rasterizes it;
//! this crate has no typesetter, so the renderer's own readable fallback is
//! what renders carry.

//
// Math fallback (from the GPUI `math.rs`): the readable rendering used when
// there is no typesetter. Ported verbatim.
//

/// Readable fallback for a formula RaTeX cannot typeset (typically one still
/// streaming in): common symbols swapped for Unicode, the rest left as source.
pub fn format_math(text: &str) -> String {
    let mut out = text.to_string();
    let replacements = [
        (r"\rightarrow", "→"),
        (r"\leftarrow", "←"),
        (r"\Rightarrow", "⇒"),
        (r"\Leftarrow", "⇐"),
        (r"\leftrightarrow", "↔"),
        (r"\Leftrightarrow", "⇔"),
        (r"\to", "→"),
        (r"\le", "≤"),
        (r"\ge", "≥"),
        (r"\leq", "≤"),
        (r"\geq", "≥"),
        (r"\neq", "≠"),
        (r"\ne", "≠"),
        (r"\approx", "≈"),
        (r"\times", "×"),
        (r"\cdot", "·"),
        (r"\pm", "±"),
        (r"\mp", "∓"),
        (r"\dots", "…"),
        (r"\cdots", "…"),
        (r"\in", "∈"),
        (r"\notin", "∉"),
        (r"\forall", "∀"),
        (r"\exists", "∃"),
        (r"\infty", "∞"),
    ];
    for (tex, rep) in replacements {
        out = out.replace(tex, rep);
    }
    out
}
