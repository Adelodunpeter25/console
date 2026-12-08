//! Selection node names.
//!
//! The GPUI transcript keeps a cross-element selection registry here; zgx has
//! native selection, so the only part that survives the port is the naming
//! convention for selectable roots: every block's text root is named
//! `md-text-{index}`, which a caller can hand back to zgx to read highlights.

/// Name of the selectable text node for block `index`.
pub fn text_node_id(index: usize) -> String {
    format!("md-text-{index}")
}

/// Name of the root of code block `index`.
pub fn code_node_id(index: usize) -> String {
    format!("md-code-{index}")
}

/// Name of line `line` of code block `block`.
pub fn code_line_node_id(block: usize, line: usize) -> String {
    format!("md-code-{block}-line-{line}")
}

/// Name of the display formula in block `index`.
pub fn math_node_id(index: usize) -> String {
    format!("md-math-{index}")
}

/// Name of the list in block `index`.
pub fn list_node_id(index: usize) -> String {
    format!("md-list-{index}")
}

/// Name of the image placeholder in block `index`.
pub fn image_node_id(index: usize) -> String {
    format!("md-image-{index}")
}
