use super::*;

impl TranscriptView {
    /// Extend the selection with a shift+arrow press. Returns true when the
    /// key was handled.
    ///
    /// The first press anchors at the selection's head — or, with no
    /// selection, at the visible edge the user presses away from — and moves
    /// a caret one step. When the caret reaches the visible registry's edge,
    /// the list scrolls one line and one deferred retry rides the newly
    /// revealed text in the same press.
    pub fn extend_selection_keyboard(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let direction = match key {
            "left" => render::CaretDirection::Left,
            "right" => render::CaretDirection::Right,
            "up" => render::CaretDirection::Up,
            "down" => render::CaretDirection::Down,
            _ => return false,
        };
        self.keyboard_step(direction, true, window, cx)
    }

    /// One step of the keyboard selection driver. `allow_edge_scroll` is set
    /// for a real keypress; the deferred retry runs with it clear so a chain
    /// of edge hits cannot keep scrolling on its own.
    fn keyboard_step(
        &mut self,
        direction: render::CaretDirection,
        allow_edge_scroll: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let registry = self.selection.registry.borrow();
        let entries = registry.entries();
        if entries.is_empty() {
            return false;
        }
        let mut selection = self.selection.selection.borrow_mut();

        // Anchor and caret: an ongoing keyboard selection keeps both; a
        // selection made by mouse anchors at its head; with no selection the
        // caret starts at the visible edge opposite the press direction.
        let (anchor, caret) = if let Some(caret) = selection.caret() {
            (
                selection.keyboard_anchor().unwrap_or_else(|| caret.clone()),
                caret,
            )
        } else if let Some(head) = selection.head_span().cloned() {
            let caret = (head.key.clone(), head.range.end);
            (caret.clone(), caret)
        } else {
            let caret = match direction {
                render::CaretDirection::Down | render::CaretDirection::Right => {
                    (entries[0].key.clone(), 0usize)
                }
                render::CaretDirection::Up | render::CaretDirection::Left => {
                    let last = entries.last().unwrap();
                    (last.key.clone(), last.text.len())
                }
            };
            (caret.clone(), caret)
        };

        // Both ends may have scrolled out of the registry since the last
        // press. Clamp each to the visible extreme on its own side: when
        // extending up/left the anchor must lie below the caret, and vice
        // versa.
        let clamp_below = |index: Option<usize>| match index {
            Some(index) => index,
            None => entries.len() - 1,
        };
        let clamp_above = |index: Option<usize>| index.unwrap_or(0);
        let anchor_ix = match direction {
            render::CaretDirection::Down | render::CaretDirection::Right => {
                clamp_above(registry.position(&anchor.0))
            }
            render::CaretDirection::Up | render::CaretDirection::Left => {
                clamp_below(registry.position(&anchor.0))
            }
        };
        let caret_ix = match direction {
            render::CaretDirection::Down | render::CaretDirection::Right => {
                clamp_below(registry.position(&caret.0))
            }
            render::CaretDirection::Up | render::CaretDirection::Left => {
                clamp_above(registry.position(&caret.0))
            }
        };

        let Some((new_ix, new_offset)) =
            render::move_caret(&registry, (caret_ix, caret.1), direction)
        else {
            drop(selection);
            drop(registry);
            if !allow_edge_scroll {
                return true;
            }
            // At the visible edge: scroll one line so the caret can ride the
            // newly revealed text, then retry once next frame.
            let dy = match direction {
                render::CaretDirection::Up | render::CaretDirection::Left => -20.0,
                _ => 20.0,
            };
            if let Some(scroller) = self.selection.scroller.borrow().clone() {
                scroller(dy, window, cx);
            }
            window.refresh();
            let entity = cx.entity().downgrade();
            let window_handle = window.window_handle();
            cx.spawn(async move |_, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
                let _ = cx.update_window(window_handle, |_, window, cx| {
                    if let Some(entity) = entity.upgrade() {
                        entity.update(cx, |this, cx| {
                            this.keyboard_step(direction, false, window, cx);
                        });
                    }
                });
            })
            .detach();
            return true;
        };

        let spans = registry.resolve((anchor_ix, anchor.1), (new_ix, new_offset));
        let caret_key = entries[new_ix].key.clone();
        selection.begin_keyboard((anchor.0, anchor.1), (caret_key, new_offset));
        selection.set_spans(spans);
        drop(selection);
        drop(registry);
        window.refresh();
        true
    }

    pub fn has_active_cite_popup(&self) -> bool {
        let state = self.selection.selection.borrow();
        if state.is_empty() || state.is_dragging() {
            return false;
        }
        let Some(head) = state.head_span() else {
            return false;
        };
        if head.key.row.starts_with("user-") {
            return false;
        }
        self.selection.cite_handler().is_some()
    }

    pub fn clear_selection(&mut self, window: &mut Window) {
        self.selection.selection.borrow_mut().clear();
        window.refresh();
    }

    pub fn drop_selection(&mut self, cx: &mut Context<Self>) {
        if self.selected_text().is_some() {
            self.selection.selection.borrow_mut().clear();
            cx.notify();
        }
    }

    pub fn trigger_cite(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.has_active_cite_popup() {
            return false;
        }
        let text = self.selected_text();
        self.clear_selection(window);
        if let Some(text) = text
            && let Some(quote) = crate::markdown::selection::format_cite_quote(&text)
            && let Some(cite) = self.selection.cite_handler()
        {
            cite(quote, window, cx);
            return true;
        }
        false
    }

    pub fn trigger_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.has_active_cite_popup() {
            return false;
        }
        let text = self.selected_text();
        self.clear_selection(window);
        if let Some(text) = text {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            return true;
        }
        false
    }

    /// The currently selected transcript text, if the user has a selection.
    pub fn selected_text(&self) -> Option<String> {
        self.selection.selection.borrow().selected_text()
    }
}
