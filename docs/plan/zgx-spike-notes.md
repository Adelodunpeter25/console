# zgx spike notes

Status: first two plan spikes complete; proof code removed from the branch.
Full write-up with screenshots: https://ampcode.com/artifacts/zgx-spike-notes-823d4df0-4194-4da0-bf9b-a3af1629dde0

## EditorHandle file viewer

An `EditorHandle` proof opened a real Rust file with line numbers, read-only selection and our GitHub Dark token colours. A generated 100,000-line document scrolled to line 100,000.

The syntax adapter made the deep jump take 23.1 s because zgx replays the highlighter from line 1 to carry its `u32` state. A cheap pure scanner for the generated file made the same jump take 574 ms. Real files kept the syntax adapter.

Decision for Wave 5: do not pay per-line tree-sitter replay on deep jumps into huge files. Keep the syntax adapter for normal files and choose a state strategy for large ones before porting `file_viewer.rs`.

## Markdown selection

A fake 200-block transcript used one `.selectable(true)` root around a virtual list. Every block was a `rich_text` paragraph with coloured token spans and an inline code background.

| Run | Selected bytes | Highlighted text nodes | Highlight rects | Shaped pieces |
| --- | ---: | ---: | ---: | ---: |
| Programmatic selection | 437 | 5 | 5 | 5 |
| Pointer drag | 434 | 5 | 5 | 5 |

`scene.text_highlight(node)` returned rectangles for each selected text node, and `TextHighlight::pieces(x, y, scale)` shaped them without re-laying out text. Selected glyphs recoloured in place. This de-risks plan §10 R1.

Implementation direction for Wave 2: build each block from `rich_text_signal` spans, put selection colours and radius on the transcript root, use zgx's own selection painting, and read scene highlights only for custom washes and citation overlays.

The remaining work is matching `markdown/render.rs` block structure and colours, not inventing a selection mechanism.
