use super::*;
use crate::chat::toolcalls::ToolCallChange;

impl TranscriptView {
    /// Replace the session's recorded file changes and re-measure the rows
    /// whose chip rows appeared, changed or went away.
    pub fn set_session_changes(
        &mut self,
        changes: Rc<[SessionFileChange]>,
        cx: &mut Context<Self>,
    ) {
        let before: Vec<usize> = self.rows_with_turn_changes();
        self.session_changes = changes;
        self.turn_changes = crate::chat::turn_changes::group_turn_changes(&self.session_changes);
        self.index_tool_call_changes();
        let after: Vec<usize> = self.rows_with_turn_changes();
        if before.is_empty() && after.is_empty() {
            cx.notify();
            return;
        }
        let mut affected: Vec<usize> = before;
        affected.extend(after);
        affected.sort_unstable();
        affected.dedup();
        for index in affected {
            self.remeasure_turn(index);
        }
        cx.notify();
    }

    pub fn clear_session_changes(&mut self, cx: &mut Context<Self>) {
        let had_summary = self.file_change_summary.is_some();
        self.file_change_summary = None;
        if !self.session_changes.is_empty() || had_summary {
            self.set_session_changes(Rc::from([]), cx);
        }
    }

    /// Server totals for the pinned changes pill; never re-derived here.
    pub fn set_file_change_summary(
        &mut self,
        summary: Option<FileChangeSummary>,
        cx: &mut Context<Self>,
    ) {
        self.file_change_summary = summary;
        cx.notify();
    }

    /// Match recorded changes to their tool call ids so inline diffs use the
    /// server's path and counts instead of the call's arguments.
    fn index_tool_call_changes(&mut self) {
        let mut by_call: HashMap<String, Vec<ToolCallChange>> = HashMap::new();
        for change in self.session_changes.iter() {
            let call_id = change.tool_call_id.as_deref().unwrap_or("").trim();
            if call_id.is_empty() {
                continue;
            }
            by_call
                .entry(call_id.to_owned())
                .or_default()
                .push(ToolCallChange {
                    path: change.path.clone(),
                    turn_index: change.turn_index,
                    additions: change.additions,
                    deletions: change.deletions,
                    parsed_diff: None, // list rows carry no diff body; fetched on expand
                });
        }
        let mut state = self.tool_calls_state.borrow_mut();
        state.tool_call_changes = by_call;
        state.parsed_diffs.clear();
        state.editor_diffs.clear();
        state.loading_diffs.clear();
    }

    /// Fetch every missing diff body for an expanded tool call. The change
    /// list carries no diff bodies, so an expanded row loads its files'
    /// parsed diffs here; the rows' path and counts stay authoritative.
    pub(crate) fn fetch_tool_call_diff(&mut self, call_id: String, cx: &mut Context<Self>) {
        let Some(load) = self.load_diff.clone() else {
            return;
        };
        let missing: Vec<ToolCallChange> = {
            let state = self.tool_calls_state.borrow();
            let Some(changes) = state.tool_call_changes.get(&call_id) else {
                return;
            };
            if state.loading_diffs.contains(&call_id) {
                return;
            }
            changes
                .iter()
                .filter(|change| change.parsed_diff.is_none())
                .cloned()
                .collect()
        };
        if missing.is_empty() {
            return;
        }
        self.tool_calls_state
            .borrow_mut()
            .loading_diffs
            .insert(call_id.clone());

        let tasks: Vec<_> = missing
            .iter()
            .map(|change| load(&change.path, change.turn_index, cx))
            .collect();
        cx.spawn(async move |this, cx| {
            let total = missing.len();
            for (index, (change, task)) in missing.iter().zip(tasks).enumerate() {
                let fetched = task.await;
                let last = index + 1 == total;
                let _ = this.update(cx, |this, cx| {
                    let mut state = this.tool_calls_state.borrow_mut();
                    if last {
                        state.loading_diffs.remove(&call_id);
                    }
                    if let Some(changes) = state.tool_call_changes.get_mut(&call_id) {
                        for row in changes.iter_mut().filter(|row| {
                            row.path == change.path && row.turn_index == change.turn_index
                        }) {
                            if let Some(parsed) = &fetched {
                                row.parsed_diff = Some(parsed.clone());
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn rows_with_turn_changes(&self) -> Vec<usize> {
        crate::chat::turn_changes::rows_with_turn_changes(&self.turns, &self.turn_changes)
    }

    pub(crate) fn turn_changes_for_turn(&self, turn_index: usize) -> Option<Rc<TurnChanges>> {
        crate::chat::turn_changes::turn_changes_for_turn(
            &self.turns,
            &self.turn_changes,
            turn_index,
        )
    }
}
