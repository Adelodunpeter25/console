//! Ported from GPUI `console-ui/src/chat/markdown_helpers.rs`: one
//! `render_selectable_markdown` so bubbles, thinking blocks, run activity, and
//! subagent summaries share the same parse-and-fallback wiring.

use std::cell::RefCell;
use std::rc::Rc;

use zgx::compose::View;

use crate::components::markdown::{
    MarkdownView, Metrics, markdown as markdown_view, render_markdown,
};

/// Body-size markdown rendering, mirroring `render_selectable_markdown` with
/// `Metrics::BODY`. The GPUI original keeps a parsed `MarkdownView` per row
/// for streaming; pass one in `view` to reuse its parse across frames, with
/// `mend` re-enabling the trailing code fence once the stream completes.
pub fn render_selectable_markdown(
    text: &str,
    view: Option<&Rc<RefCell<MarkdownView>>>,
    _mend: bool,
) -> View {
    let Some(view) = view else {
        return render_markdown(text, Metrics::BODY);
    };
    let mut view = view.borrow_mut();
    view.set_text(text);
    markdown_view(&view, Metrics::BODY).unwrap_or_else(|| render_markdown(text, Metrics::BODY))
}

/// Assistant body text at the default scale.
pub fn render_markdown_text(text: &str, mend: bool) -> View {
    render_selectable_markdown(text, None, mend)
}

/// Compact variant (tool results, subagent summaries) at `Metrics::COMPACT`.
pub fn render_compact_markdown(text: &str, _mend: bool) -> View {
    render_markdown(text, Metrics::COMPACT)
}
