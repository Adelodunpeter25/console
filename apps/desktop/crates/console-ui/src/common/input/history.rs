use std::ops::Range;
use std::time::{Duration, Instant};

use super::boundaries::trimmed_splice;
use super::mentions::{ComposerMention, adjust_mentions};

/// How long after the previous edit a new one may still coalesce into the
/// same undo step — Zed's transaction group interval.
pub const UNDO_GROUP_INTERVAL: Duration = Duration::from_millis(300);

/// Undo steps kept before the oldest fall off. Steps are whole coalesced
/// gestures, so this is far more editing than anyone steps back through.
pub const UNDO_HISTORY_CAP: usize = 1000;

/// One undo step: the text at `start` was `old` and is now `new`. Undoing
/// splices `old` back over `new`; redoing reverses that. A step grows in
/// place while a run of typing or deleting coalesces into it, so the stack
/// stays proportional to gestures, not keystrokes.
pub struct EditRecord {
    pub start: usize,
    pub old: String,
    pub new: String,
    /// Selection to restore when the step is undone.
    pub selection_before: Range<usize>,
    pub selection_reversed_before: bool,
    /// Every chip as it stood before the step, and (once undone) after it, so
    /// a chip the step removed or added comes back with its text.
    pub mentions_before: Vec<ComposerMention>,
    pub mentions_after: Vec<ComposerMention>,
    /// When the newest coalesced edit landed, bounding the group interval.
    pub edited_at: Instant,
    /// A sealed step never coalesces with later edits. Set at gesture
    /// boundaries: cut, paste, a completion insert, a finished composition.
    pub sealed: bool,
    /// An IME composition still underway, amended in place as the marked
    /// text changes so the whole entry undoes as one step.
    pub composing: bool,
}

#[derive(Default)]
pub struct EditHistory {
    pub undo: Vec<EditRecord>,
    pub redo: Vec<EditRecord>,
}

impl EditHistory {
    /// Record a splice of `new_text` over `range`, called with the content
    /// the splice has not yet been applied to. Coalesces with the newest
    /// step where the pair reads as one gesture: an insertion continuing at
    /// the end of an insertion, or a deletion extending a deletion run in
    /// either direction.
    pub fn record(
        &mut self,
        content: &str,
        range: &Range<usize>,
        new_text: &str,
        selection: Range<usize>,
        selection_reversed: bool,
        mentions: &[ComposerMention],
        now: Instant,
    ) {
        // A whole-content replace (Replace All) arrives as one huge splice;
        // trimming the shared affixes stores only the span that changed.
        let (trimmed_range, old, new) = trimmed_splice(content, range, new_text);
        let start = trimmed_range.start;
        if old.is_empty() && new.is_empty() {
            return;
        }
        self.redo.clear();
        if let Some(last) = self.undo.last_mut()
            && !last.sealed
            && !last.composing
            && now.duration_since(last.edited_at) < UNDO_GROUP_INTERVAL
        {
            // Typing run: this insertion continues where the last edit's text
            // ended, which also lets typing extend a replaced selection.
            if old.is_empty() && !last.new.is_empty() && start == last.start + last.new.len() {
                last.new.push_str(&new);
                last.edited_at = now;
                return;
            }
            if new.is_empty() && last.new.is_empty() && !last.old.is_empty() {
                // Backspace run: this deletion ends where the last one started.
                if start + old.len() == last.start {
                    last.start = start;
                    last.old.insert_str(0, &old);
                    last.edited_at = now;
                    return;
                }
                // Forward-delete run: this deletion starts where the last did.
                if start == last.start {
                    last.old.push_str(&old);
                    last.edited_at = now;
                    return;
                }
            }
        }
        self.push(EditRecord {
            start,
            old,
            new,
            selection_before: selection,
            selection_reversed_before: selection_reversed,
            mentions_before: mentions.to_vec(),
            mentions_after: Vec::new(),
            edited_at: now,
            sealed: false,
            composing: false,
        });
    }

    /// Record an IME splice. The whole composition — every marked-text
    /// revision and the final commit — stays one step, amended in place.
    pub fn record_composition(
        &mut self,
        content: &str,
        range: &Range<usize>,
        new_text: &str,
        selection: Range<usize>,
        selection_reversed: bool,
        mentions: &[ComposerMention],
        now: Instant,
    ) {
        self.redo.clear();
        if let Some(last) = self.undo.last_mut()
            && last.composing
        {
            let span = last.start..last.start + last.new.len();
            if range.start >= span.start && range.end <= span.end {
                last.new
                    .replace_range(range.start - last.start..range.end - last.start, new_text);
                last.edited_at = now;
                return;
            }
            // A splice outside the open composition should not happen; close
            // the step rather than corrupt it.
            last.composing = false;
            last.sealed = true;
        }
        self.push(EditRecord {
            start: range.start,
            old: content[range.clone()].to_owned(),
            new: new_text.to_owned(),
            selection_before: selection,
            selection_reversed_before: selection_reversed,
            mentions_before: mentions.to_vec(),
            mentions_after: Vec::new(),
            edited_at: now,
            sealed: false,
            composing: true,
        });
    }

    /// Close the open composition step, if any. A canceled composition that
    /// nets no change records nothing.
    pub fn finalize_composition(&mut self) {
        if let Some(last) = self.undo.last_mut()
            && last.composing
        {
            last.composing = false;
            last.sealed = true;
            if last.old == last.new {
                self.undo.pop();
            }
        }
    }

    /// Stop later edits from coalescing into the newest step — a gesture
    /// boundary such as cut, paste, or a completion insert.
    pub fn seal(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.sealed = true;
        }
    }

    pub fn push(&mut self, record: EditRecord) {
        self.undo.push(record);
        if self.undo.len() > UNDO_HISTORY_CAP {
            let excess = self.undo.len() - UNDO_HISTORY_CAP;
            self.undo.drain(..excess);
        }
    }

    /// Apply the newest undo step to `content`, returning the restored
    /// content and the selection to show. The step must still verifiably
    /// describe `content`; on any mismatch the history is corrupt and is
    /// dropped whole rather than applied wrong. `mentions` is brought along;
    /// the caller reconciles it against the returned content.
    pub fn undo(
        &mut self,
        content: &str,
        mentions: &mut Vec<ComposerMention>,
    ) -> Option<(String, Range<usize>, bool)> {
        let mut record = self.undo.pop()?;
        let span = record.start..record.start + record.new.len();
        if content.get(span.clone()) != Some(record.new.as_str()) {
            self.undo.clear();
            self.redo.clear();
            return None;
        }
        let restored = [&content[..span.start], &record.old, &content[span.end..]].concat();
        let selection = record.selection_before.start.min(restored.len())
            ..record.selection_before.end.min(restored.len());
        let selection_reversed = record.selection_reversed_before;
        record.mentions_after = mentions.clone();
        restore_mentions(mentions, &record.mentions_before, &span, record.old.len());
        self.redo.push(record);
        Some((restored, selection, selection_reversed))
    }

    /// Reapply the newest undone step, with the caret after the re-applied
    /// text — where the original edit left it.
    pub fn redo(
        &mut self,
        content: &str,
        mentions: &mut Vec<ComposerMention>,
    ) -> Option<(String, Range<usize>, bool)> {
        let record = self.redo.pop()?;
        let span = record.start..record.start + record.old.len();
        if content.get(span.clone()) != Some(record.old.as_str()) {
            self.undo.clear();
            self.redo.clear();
            return None;
        }
        let applied = [&content[..span.start], &record.new, &content[span.end..]].concat();
        let caret = record.start + record.new.len();
        restore_mentions(mentions, &record.mentions_after, &span, record.new.len());
        self.undo.push(record);
        Some((applied, caret..caret, false))
    }

    /// Follow an upload that landed while its chip was deleted, so undoing the
    /// deletion brings back the server path rather than the placeholder.
    pub fn rename_mention_path(&mut self, from: &str, to: &str) {
        for record in self.undo.iter_mut().chain(&mut self.redo) {
            for mention in record
                .mentions_before
                .iter_mut()
                .chain(&mut record.mentions_after)
            {
                if mention.path == from {
                    mention.path = to.to_owned();
                }
            }
        }
    }
}

/// Carry `mentions` across a history splice of `span` to `new_len` bytes, then
/// add back the chips from `snapshot` that sat in the respliced text. Chips
/// outside it keep their live records: an upload may have relabeled them since.
fn restore_mentions(
    mentions: &mut Vec<ComposerMention>,
    snapshot: &[ComposerMention],
    span: &Range<usize>,
    new_len: usize,
) {
    adjust_mentions(mentions, span, new_len);
    let restored = span.start..span.start + new_len;
    for mention in snapshot {
        let touches = mention.range.start <= restored.end && restored.start <= mention.range.end;
        let taken = mentions
            .iter()
            .any(|m| m.range.start < mention.range.end && mention.range.start < m.range.end);
        if touches && !taken {
            mentions.push(mention.clone());
        }
    }
}

/// One submitted prompt, as recalled by Up/Down in the composer.
///
/// The text is what the field shows; `context_files` are the inline @-mention
/// paths, kept so a recall can rebuild mention chips instead of leaving bare
/// filenames in the text. `message_id` points back at the user message this
/// prompt became, which is how a recall re-stages the image attachments that
/// message carried — the composer itself never sees attachment bytes, so it
/// hands the id to the owning app and reads them back out of the transcript.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptHistoryEntry {
    pub text: String,
    pub context_files: Vec<String>,
    pub message_id: Option<String>,
}

impl PromptHistoryEntry {
    pub fn new(text: String, context_files: Vec<String>, message_id: Option<String>) -> Self {
        Self {
            text,
            context_files,
            message_id,
        }
    }
}

/// Prompt submission history, recalled with Up/Down while the caret is at the
/// top/bottom of the composer.
#[derive(Default)]
pub struct PromptHistory {
    pub entries: Vec<PromptHistoryEntry>,
    /// Uncommitted draft saved when starting history navigation, restored
    /// when stepping forward past the newest entry.
    pub draft: Option<PromptHistoryEntry>,
    /// Index into `entries` of the entry currently showing. `None` while
    /// editing the draft.
    pub index: Option<usize>,
}

impl PromptHistory {
    pub fn set_entries(&mut self, entries: Vec<PromptHistoryEntry>) {
        self.entries.clear();
        for entry in entries
            .into_iter()
            .filter(|entry| !entry.text.trim().is_empty())
        {
            if self.entries.last().map(|last| &last.text) != Some(&entry.text) {
                self.entries.push(entry);
            }
        }
        self.reset_navigation();
    }

    pub fn is_navigating(&self) -> bool {
        self.index.is_some()
    }

    pub fn record(&mut self, text: String, context_files: Vec<String>, message_id: Option<String>) {
        if text.trim().is_empty() {
            return;
        }
        let entry = PromptHistoryEntry::new(text, context_files, message_id);
        if self.entries.last().map(|last| &last.text) == Some(&entry.text) {
            return;
        }
        self.entries.push(entry);
        self.index = None;
        self.draft = None;
    }

    pub fn reset_navigation(&mut self) {
        self.index = None;
        self.draft = None;
    }

    /// Move up (older, `next = false`) or down (newer, `next = true`) through
    /// history. Returns the entry to display.
    pub fn navigate(
        &mut self,
        next: bool,
        current: &str,
        current_context_files: &[String],
    ) -> Option<PromptHistoryEntry> {
        if self.entries.is_empty() {
            return None;
        }
        if next {
            let index = self.index?;
            if index + 1 < self.entries.len() {
                let next = index + 1;
                self.index = Some(next);
                return Some(self.entries[next].clone());
            }
            self.index = None;
            return Some(self.draft.clone().unwrap_or_default());
        }

        let next = match self.index {
            Some(index) => index.saturating_sub(1),
            None => {
                self.draft = Some(PromptHistoryEntry::new(
                    current.to_owned(),
                    current_context_files.to_vec(),
                    None,
                ));
                self.entries.len() - 1
            }
        };
        self.index = Some(next);
        Some(self.entries[next].clone())
    }
}
