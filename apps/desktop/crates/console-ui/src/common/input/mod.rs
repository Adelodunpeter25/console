pub mod actions;
pub mod boundaries;
pub mod element;
pub mod history;
pub mod ime;
pub use console_shared::composer::mentions;
use console_shared::composer::paste::is_large_paste;
pub mod native_menu;
pub mod text_runs;

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub use actions::*;
pub use boundaries::*;
use element::{InputElement, visual_row_count, visual_row_offset_for_x};
pub use history::*;
pub use mentions::*;
use native_menu::{
    NativeContextMenuAction, NativeContextMenuParams, NativeContextMenuResult,
    execute_native_action, prepare,
};
pub use text_runs::*;

use crate::primitives::menu::{ContextMenuHandle, MenuItem, context_menu};
use crate::primitives::scrollbar::{self, ScrollbarState};
use crate::theme::Theme;
use gpui::{
    App, ClipboardEntry, ClipboardItem, Context, CursorStyle, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, ScrollHandle, SharedString, Subscription,
    Task, TextLayout, Window, div, prelude::*, px,
};

const CURSOR_BLINK_INTERVAL: Duration = Duration::from_millis(500);
const CURSOR_BLINK_PAUSE: Duration = Duration::from_millis(300);

/// Tallest a composer-mode field grows before its text scrolls under an
/// overlay scrollbar instead of growing the card: six prompt lines.
pub(crate) const COMPOSER_MAX_HEIGHT: Pixels = px(132.);

pub(crate) struct BlinkCursor {
    pub(crate) visible: bool,
    pub(crate) paused: bool,
    pub(crate) epoch: usize,
    pub(crate) _task: Task<()>,
}

impl BlinkCursor {
    pub(crate) fn new() -> Self {
        Self {
            visible: false,
            paused: false,
            epoch: 0,
            _task: Task::ready(()),
        }
    }

    pub(crate) fn start(&mut self, cx: &mut Context<Self>) {
        self.blink(self.epoch, cx);
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        self.epoch = 0;
        cx.notify();
    }

    pub(crate) fn visible(&self) -> bool {
        self.paused || self.visible
    }

    pub(crate) fn pause(&mut self, cx: &mut Context<Self>) {
        self.paused = true;
        self.visible = true;
        cx.notify();

        let epoch = self.next_epoch();
        self._task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CURSOR_BLINK_PAUSE).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |this, cx| {
                    this.paused = false;
                    this.blink(epoch, cx);
                });
            }
        });
    }

    fn next_epoch(&mut self) -> usize {
        self.epoch += 1;
        self.epoch
    }

    fn blink(&mut self, epoch: usize, cx: &mut Context<Self>) {
        if self.paused || epoch != self.epoch {
            self.visible = true;
            cx.notify();
            return;
        }

        self.visible = !self.visible;
        cx.notify();

        let epoch = self.next_epoch();
        self._task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CURSOR_BLINK_INTERVAL).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |this, cx| this.blink(epoch, cx));
            }
        });
    }
}

#[derive(Clone)]
pub enum ComposerEvent {
    /// Prompt text plus the full paths of any inline file mentions,
    /// captured before the composer clears so subscribers always see them.
    Submit(String, Vec<String>),
    /// Primary modifier + Enter: deliver the message into the running turn instead of queueing
    /// it behind the turn. Only composer-mode fields emit this.
    SubmitSteer(String, Vec<String>),
    /// The field took focus. A code editor uses this to re-read its file, so
    /// clicking back into it picks up changes made on disk meanwhile.
    Focus,
    /// The text content actually changed. Parents that derive UI from the
    /// content — filter lists, draft state, dirty markers — react to this,
    /// never to raw notifies: the field also notifies for caret blinks and
    /// selection changes, and re-rendering an owner twice a second for a
    /// blinking caret is exactly the per-frame waste the field exists to
    /// contain.
    Edited,
    /// Backspace in an already-empty composer. The chat idiom for "remove
    /// the last staged attachment"; owners without attachments ignore it.
    BackspaceOnEmpty,
    /// Up/Down recalled an earlier prompt. The field owns text and mention
    /// chips but never sees attachment bytes — those live in the owning app —
    /// so it reports which user message was recalled and lets the app
    /// re-stage that message's images. `message_id` is `None` when the
    /// composer stepped forward past the newest entry and restored the
    /// uncommitted draft, signalled by `is_draft`.
    HistoryRecalled {
        message_id: Option<String>,
        is_draft: bool,
    },
}

/// Image chips that an edit removed, by their 1-based number. The owner drops
/// the matching attachments and renumbers the chips left behind.
#[derive(Clone)]
pub struct ComposerImagesRemoved(pub Vec<usize>);

/// A click on an image chip, by its 1-based number: the owner opens the preview.
#[derive(Clone)]
pub struct ComposerImagePreview(pub usize);

/// Clipboard payloads whose primary representation is an image or file list.
/// The owning composer persists them and presents them as attachment chips;
/// code/search fields continue using their ordinary text paste behavior.
#[derive(Clone)]
pub struct ComposerAttachmentPaste(pub Vec<ClipboardEntry>);

/// A clipboard text paste too large to inline. The composer inserts nothing
/// when this fires; the owning app uploads the text and inserts a paste
/// mention chip over `range` when the server responds. `range` is where the
/// text would have gone (the current selection, or the caret when it is
/// empty), so the chip lands where the user pasted.
#[derive(Clone)]
pub struct ComposerLargePaste {
    pub text: String,
    pub range: Range<usize>,
}

/// Blank space a chip insert reserves around its label: room for the icon on
/// the left, and a visible gap past the pill's overhang on the right. The lead
/// is one breakable space plus the bytes [`element::glue_mention_leads`] swaps
/// for its icon slot.
const MENTION_LEAD: &str = "          ";
const MENTION_TRAIL: &str = "  ";

/// Thousands-grouped number for chip labels: `5214` → `5,214`, `273` → `273`.
/// The first group is 1–3 digits — exactly `len % 3` when that is nonzero,
/// otherwise a full three.
pub fn thousands(n: usize) -> String {
    let raw = n.to_string();
    let mut out = String::with_capacity(raw.len() + raw.len() / 3);
    let first = if raw.len().is_multiple_of(3) {
        3
    } else {
        raw.len() % 3
    };
    let (head, rest) = raw.split_at(first);
    out.push_str(head);
    for chunk in rest.as_bytes().chunks(3) {
        out.push(',');
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
    }
    out
}

/// Respect any image or file representation in the clipboard, regardless of
/// entry order. Finder puts paths first (and a text fallback second), while
/// screenshots put an image first — but browsers and other apps often lead
/// with text/HTML and carry the image second. Only pure-text clipboards
/// remain ordinary text paste.
fn attachment_paste_entries(clipboard: &ClipboardItem) -> Option<Vec<ClipboardEntry>> {
    let entries = clipboard
        .entries()
        .iter()
        .filter(|entry| {
            matches!(
                entry,
                ClipboardEntry::Image(_) | ClipboardEntry::ExternalPaths(_)
            )
        })
        .cloned()
        .collect::<Vec<_>>();
    (!entries.is_empty()).then_some(entries)
}

/// What the field is for. The difference is small but load-bearing: Enter
/// submits a prompt, inserts a newline in code, and in a search field submits
/// while keeping the query.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FieldMode {
    #[default]
    Composer,
    Code,
    Search,
}

#[derive(Clone, Copy)]
pub(crate) struct VerticalNavigation {
    /// Desired horizontal position within a visual row. This survives a
    /// shorter intermediate row so moving again can return to the old column.
    pub(crate) goal_x: Pixels,
    /// The visual row carrying the caret, including soft-wrapped rows.
    pub(crate) visual_row: usize,
    /// Actual caret x within `visual_row`, which can be less than `goal_x`
    /// when that row is shorter.
    pub(crate) cursor_x: Pixels,
    pub(crate) cursor_offset: usize,
    pub(crate) layout_width: Pixels,
}

pub struct ComposerInput {
    pub(crate) focus_handle: FocusHandle,
    pub(crate) mode: FieldMode,
    /// Whether this field collapses large pastes into a mention chip. Opt-in
    /// because the event has no subscriber on most compose fields — settings
    /// inputs, dialogs, the launcher card — and an unhandled event would drop
    /// the pasted text entirely. Only chat composers turn it on.
    pub(crate) large_paste_chip: bool,
    pub(crate) read_only: bool,
    /// Paints one `*` per byte of content and refuses copy and cut. One star
    /// per byte keeps every offset into the content valid in the painted text.
    pub(crate) masked: bool,
    /// Tallest this composer-mode field grows before its text scrolls under an
    /// overlay scrollbar. Defaults to [`COMPOSER_MAX_HEIGHT`]; a surface may
    /// lower it (the floating composer caps its prompt at ten lines).
    pub(crate) composer_max_height: Pixels,
    /// A composer whose message can be carried entirely by staged comments
    /// (or another out-of-band payload) may submit with an empty text field.
    pub(crate) allow_empty_submit: bool,
    /// The focusing click selects the whole content on release, the way a
    /// browser address bar arms its URL for retyping.
    pub(crate) select_all_on_focus_click: bool,
    /// A plain click landed while the field was unfocused; unless it grows
    /// into a drag-selection first, the release selects everything.
    pub(crate) focus_click_select_all: bool,
    /// The release that ran the focusing select-all. The next mouse down
    /// collapses to a caret instead of continuing the click chain, the way a
    /// native address bar behaves after its select-all click.
    pub(crate) focus_click_selected_all: bool,
    /// A plain click inside the selection, waiting to become either a
    /// drag-to-move of the selected text (pointer leaves a small threshold)
    /// or a caret placement (release without moving).
    pub(crate) pending_drag_move: Option<(Range<usize>, Point<Pixels>)>,
    pub(crate) drag_move_active: bool,
    /// Where the drag-to-move would drop the selection, as a byte offset.
    pub(crate) drag_move_target: Option<usize>,
    /// Language for paint-only syntax colouring, in code mode.
    pub(crate) language: Option<&'static syntax::Language>,
    /// Cached token spans over `content`, as absolute byte ranges. Recomputed
    /// only when the content changes, so painting a large file is free.
    pub(crate) highlight: Vec<(Range<usize>, syntax::Capture)>,
    /// Find-in-file match ranges painted as washes under the text, sorted and
    /// non-overlapping. Owned by the find bar, which recomputes them whenever
    /// the content or the query changes; the field only paints them.
    pub(crate) search_matches: Vec<Range<usize>>,
    /// Index into `search_matches` of the match navigation is on, painted
    /// stronger than its siblings.
    pub(crate) active_search_match: Option<usize>,
    pub(crate) content: SharedString,
    pub(crate) placeholder: SharedString,
    pub(crate) selected_range: Range<usize>,
    pub(crate) selection_reversed: bool,
    pub(crate) marked_range: Option<Range<usize>>,
    /// How far a single-line (search-mode) field's text is slid left of its
    /// clipped viewport, in pixels. Reconciled every prepaint to keep the
    /// caret in view; pinned to zero while the field is unfocused so the
    /// address bar's page echo shows the start of the URL.
    pub(crate) scroll_offset: Pixels,
    /// Vertical scroll state for a composer-mode field, whose height is
    /// capped at [`COMPOSER_MAX_HEIGHT`].
    pub(crate) scroll_handle: ScrollHandle,
    pub(crate) scrollbar_state: Rc<ScrollbarState>,
    /// Horizontal inset a composer-mode embedder moves inside the field, so
    /// the scroll viewport — and the overlay scrollbar pinned to its edge —
    /// runs to the card's edge while the text keeps the inset.
    pub(crate) padding_x: Pixels,
    /// The `(caret, content length, wrap width)` the capped viewport last
    /// followed. Prepaint scrolls the caret back into view only when this
    /// changes, so a manual wheel scroll away from the caret holds until the
    /// caret itself next moves.
    pub(crate) caret_reconciled: Option<(usize, usize, Pixels)>,
    pub(crate) last_layout: Option<TextLayout>,
    /// Horizontal goal and soft-wrap affinity for consecutive Up/Down
    /// presses. A byte offset at a wrap boundary can mean either the end of
    /// one visual row or the start of the next, so the offset alone is not
    /// enough to reproduce native textarea movement or paint its caret.
    pub(crate) vertical_navigation: Option<VerticalNavigation>,
    pub(crate) is_selecting: bool,
    pub(crate) hovered_mention: Option<usize>,
    /// Hover state of the `[Image N]` chips: delay, card and picture cache.
    pub(crate) image_hover: Entity<crate::common::image_hover::ImageChipHover>,
    pub(crate) text_hover: Entity<crate::common::text_hover::TextChipHover>,
    pub(crate) selected_word_range: Option<Range<usize>>,
    pub(crate) history: EditHistory,
    pub(crate) prompt_history: PromptHistory,
    pub(crate) external_context_menu_focus_holds: usize,
    pub(crate) context_menu: ContextMenuHandle,
    pub(crate) mentions: Vec<ComposerMention>,
    /// Chips whose uploads are in flight or failed, keyed by the mention's
    /// placeholder path. They paint differently and stay out of submissions.
    pub(crate) mention_statuses: HashMap<String, MentionChipStatus>,
    pub(crate) context_files: Vec<String>,
    /// The owner's staged images, so a hovered image chip can show its picture.
    pub(crate) image_attachments: Rc<[console_core::ImageAttachment]>,
    /// Image numbers whose chips an edit dropped, until the edit's owner is told.
    pub(crate) pending_removed_images: Vec<usize>,
    /// Whether the field held focus when it last rendered, so an image added
    /// from outside (picker, drop) lands at the caret only if you were typing.
    pub(crate) rendered_focused: bool,
    /// Tracks `window.is_window_active()` at the last activation change, so
    /// focus handling can skip starting the blink loop for a backgrounded
    /// window whose caret is never painted.
    pub(crate) window_active_for_blink: bool,
    pub(crate) blink_cursor: Entity<BlinkCursor>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

impl ComposerInput {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let blink_cursor = cx.new(|_| BlinkCursor::new());
        let _subscriptions = vec![
            cx.observe(&blink_cursor, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |input, window, cx| {
                input.window_active_for_blink = window.is_window_active();
                if window.is_window_active()
                    && (input.focus_handle.is_focused(window)
                        || input.context_menu_preserves_visual_focus())
                {
                    input.blink_cursor.update(cx, |cursor, cx| cursor.start(cx));
                } else if !window.is_window_active() {
                    input.blink_cursor.update(cx, |cursor, cx| cursor.stop(cx));
                }
            }),
            cx.on_focus(&focus_handle, window, Self::on_focus),
            cx.on_blur(&focus_handle, window, Self::on_blur),
        ];
        Self {
            focus_handle,
            mode: FieldMode::Composer,
            large_paste_chip: false,
            read_only: false,
            masked: false,
            composer_max_height: COMPOSER_MAX_HEIGHT,
            select_all_on_focus_click: false,
            focus_click_select_all: false,
            focus_click_selected_all: false,
            pending_drag_move: None,
            drag_move_active: false,
            drag_move_target: None,
            allow_empty_submit: false,
            language: None,
            highlight: Vec::new(),
            search_matches: Vec::new(),
            active_search_match: None,
            content: "".into(),
            placeholder: "Message...".into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            scroll_offset: px(0.),
            scroll_handle: ScrollHandle::new(),
            scrollbar_state: ScrollbarState::new(),
            padding_x: px(0.),
            caret_reconciled: None,
            last_layout: None,
            vertical_navigation: None,
            is_selecting: false,
            hovered_mention: None,
            image_hover: cx.new(|_| crate::common::image_hover::ImageChipHover::default()),
            text_hover: cx.new(|_| crate::common::text_hover::TextChipHover::default()),
            selected_word_range: None,
            history: EditHistory::default(),
            prompt_history: PromptHistory::default(),
            external_context_menu_focus_holds: 0,
            context_menu: {
                // The menu takes real focus while open, so the composer holds
                // its caret visible for the duration — otherwise right-clicking
                // the input looks like it defocused.
                let composer = cx.entity().downgrade();
                ContextMenuHandle::new(cx).on_toggle(move |open, window, cx| {
                    let _ = composer.update(cx, |composer: &mut Self, cx| {
                        if open {
                            composer.preserve_visual_focus_for_context_menu(window, cx);
                        } else {
                            composer.release_visual_focus_for_context_menu(window, cx);
                        }
                    });
                })
            },
            mentions: Vec::new(),
            mention_statuses: HashMap::new(),
            context_files: Vec::new(),
            image_attachments: Rc::from([]),
            pending_removed_images: Vec::new(),
            rendered_focused: false,
            window_active_for_blink: window.is_window_active(),
            blink_cursor,
            _subscriptions,
        }
    }

    pub fn focus(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    pub fn is_visually_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window) || self.context_menu_preserves_visual_focus()
    }

    pub fn preserve_visual_focus_for_context_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_visually_focused(window) {
            return false;
        }
        self.external_context_menu_focus_holds += 1;
        cx.notify();
        true
    }

    pub fn release_visual_focus_for_context_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.external_context_menu_focus_holds =
            self.external_context_menu_focus_holds.saturating_sub(1);
        if !self.is_visually_focused(window) {
            self.blink_cursor.update(cx, |cursor, cx| cursor.stop(cx));
        }
        cx.notify();
    }

    /// Whether this field's right-click menu is open. The browser surface
    /// treats that as an overlay above its native webview.
    pub fn context_menu_open(&self) -> bool {
        self.context_menu.is_open()
    }

    pub(crate) fn context_menu_preserves_visual_focus(&self) -> bool {
        self.external_context_menu_focus_holds > 0
    }

    /// Placeholder shown while the field is empty.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Replace the placeholder after construction. Picker fields use this to
    /// name the workspace they are searching without recreating the focused
    /// input entity whenever the selected project changes.
    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let placeholder = placeholder.into();
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            cx.notify();
        }
    }

    /// Horizontal inset kept inside the field's scroll viewport rather than
    /// on the embedding card, so the overlay scrollbar sits at the card's
    /// edge instead of floating next to the text.
    pub fn padding_x(mut self, padding: Pixels) -> Self {
        self.padding_x = padding;
        self
    }

    /// Turn the field into a code editor: Enter inserts a newline instead of
    /// submitting, and `language` (when recognised) colours the text.
    pub fn code_editor(mut self, language: Option<&str>) -> Self {
        self.mode = FieldMode::Code;
        let reg = syntax::LanguageRegistry::builtin();
        self.language =
            language.and_then(|tag| reg.for_name(tag).or_else(|| reg.for_extension(tag)));
        self
    }

    /// A chip's range widened over the blank padding its insert reserved, so
    /// removing it never strands that padding as plain spaces. Capped at the
    /// reserved counts: spaces beyond them are the user's own, or belong to a
    /// neighboring chip.
    fn mention_atom_range(&self, mention: &ComposerMention) -> Range<usize> {
        let bytes = self.content.as_bytes();
        let Range { start, end } = mention.range;
        let lead = bytes[..start]
            .iter()
            .rev()
            .take(MENTION_LEAD.len())
            .take_while(|&&b| b == b' ')
            .count();
        let trail = bytes[end..]
            .iter()
            .take(MENTION_TRAIL.len())
            .take_while(|&&b| b == b' ')
            .count();
        start - lead..end + trail
    }

    /// Delete a mention chip with its reserved padding. When that would leave
    /// the user's spaces from both sides touching (or one at the start of a
    /// line), one goes too, unless it is the next chip's own padding.
    fn remove_mention_atom(&mut self, mention: ComposerMention, cx: &mut Context<Self>) {
        let mut range = self.mention_atom_range(&mention);
        let after = &self.content[range.end..];
        let next_text = range.end + (after.len() - after.trim_start_matches(' ').len());
        let boundary_before = self.content[..range.start]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        if boundary_before
            && next_text > range.end
            && !self.mentions.iter().any(|m| m.range.start == next_text)
        {
            range.end += 1;
        }
        self.replace_range(range, "", cx);
    }

    /// Backspace with the caret on or just past a chip removes the whole chip.
    fn remove_mention_before_caret(&mut self, cx: &mut Context<Self>) -> bool {
        if self.mode != FieldMode::Composer || !self.selected_range.is_empty() {
            return false;
        }
        let cursor = self.cursor_offset();
        let hit = self
            .mentions
            .iter()
            .find(|m| m.range.end <= cursor && cursor <= self.mention_atom_range(m).end)
            .cloned();
        let found = hit.is_some();
        if let Some(mention) = hit {
            self.remove_mention_atom(mention, cx);
        }
        found
    }

    /// Forward delete with the caret on or just before a chip removes the
    /// whole chip.
    fn remove_mention_after_caret(&mut self, cx: &mut Context<Self>) -> bool {
        if self.mode != FieldMode::Composer || !self.selected_range.is_empty() {
            return false;
        }
        let cursor = self.cursor_offset();
        let hit = self
            .mentions
            .iter()
            .find(|m| self.mention_atom_range(m).start <= cursor && cursor <= m.range.start)
            .cloned();
        let found = hit.is_some();
        if let Some(mention) = hit {
            self.remove_mention_atom(mention, cx);
        }
        found
    }

    /// Give every chip its reserved padding back. Sent prompts are trimmed (and
    /// other clients pad differently), so a recalled one can start with a bare
    /// label that has no room for its icon.
    fn restore_mention_padding(&mut self) {
        for index in (0..self.mentions.len()).rev() {
            let Range { start, end } = self.mentions[index].range;
            let before = &self.content[..start];
            let text_before = before.trim_end_matches(' ');
            let separator = usize::from(!text_before.is_empty() && !text_before.ends_with('\n'));
            let lead =
                (MENTION_LEAD.len() + separator).saturating_sub(before.len() - text_before.len());
            let after = &self.content[end..];
            let trail = MENTION_TRAIL
                .len()
                .saturating_sub(after.len() - after.trim_start_matches(' ').len());
            for (at, missing) in [(end, trail), (start, lead)] {
                self.apply_text_splice(&(at..at), &" ".repeat(missing));
            }
        }
    }

    /// Step the caret over a chip's icon slot, which is blank text only the
    /// buffer knows about.
    fn skip_mention_lead(&self, offset: usize, forward: bool) -> usize {
        self.mentions
            .iter()
            .find_map(|m| {
                let lead = self.mention_atom_range(m).start;
                (lead < offset && offset < m.range.start).then_some(if forward {
                    m.range.start
                } else {
                    lead
                })
            })
            .unwrap_or(offset)
    }

    /// Turn the field into a search box: Enter submits without clearing, so
    /// "find next" keeps the query, and pasted line breaks become spaces.
    pub fn search_field(mut self) -> Self {
        self.mode = FieldMode::Search;
        self
    }

    /// Let this field collapse large pastes into a paste mention chip. Only
    /// fields with a subscriber wired for [`ComposerLargePaste`] — the chat
    /// composers — may turn this on; elsewhere the event would be emitted
    /// into thin air and the pasted text would be lost.
    pub fn enable_large_paste_chip(mut self) -> Self {
        self.large_paste_chip = true;
        self
    }

    /// Make the focusing click select the whole content on release, the way a
    /// browser address bar arms its URL for retyping. A drag from unfocused
    /// still selects the dragged range, and the next click places the caret.
    pub fn select_all_on_focus_click(mut self) -> Self {
        self.select_all_on_focus_click = true;
        self
    }

    /// Reject edits while still allowing selection and copy.
    /// Hide the text, for passwords. Copy and cut are refused.
    pub fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    pub fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        if self.masked != masked {
            self.masked = masked;
            cx.notify();
        }
    }

    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// Let Enter/Send submit even when the text field is empty. Chat composers
    /// use this when staged file comments can supply the message body.
    pub fn allow_empty_submit(mut self, allow: bool) -> Self {
        self.allow_empty_submit = allow;
        self
    }

    /// Toggle empty submission after construction without rebuilding the field.
    pub fn set_allow_empty_submit(&mut self, allow: bool) {
        self.allow_empty_submit = allow;
    }

    /// Cap how tall the composer-mode field grows, in pixels. The floating
    /// composer sets this to ten prompt lines; other surfaces keep the default.
    pub fn set_composer_max_height(&mut self, height: Pixels) {
        self.composer_max_height = height;
    }

    /// Flip read-only after construction. A file editor starts locked because
    /// its contents are still being read off the UI thread, and unlocks once
    /// the read lands and says the file is writable.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// Re-tokenize after a content change. Cheap for a composer (no language),
    /// one linear pass for a code editor.
    pub(crate) fn refresh_highlight(&mut self) {
        let Some(language) = self.language else {
            return;
        };
        self.highlight.clear();
        let highlighted = syntax::highlight_themed(&self.content, Some(language), 0, None);

        let char_to_byte: Option<Vec<usize>> = if self.content.is_ascii() {
            None
        } else {
            let mut table: Vec<usize> = self.content.char_indices().map(|(b, _)| b).collect();
            table.push(self.content.len());
            Some(table)
        };

        let to_byte = |char_offset: usize| -> usize {
            if let Some(ref table) = char_to_byte {
                table
                    .get(char_offset)
                    .copied()
                    .unwrap_or(self.content.len())
            } else {
                char_offset.min(self.content.len())
            }
        };

        for span in highlighted.spans {
            let start = to_byte(span.start).min(self.content.len());
            let end = to_byte(span.end).min(self.content.len());
            if start < end {
                self.highlight.push((start..end, span.capture));
            }
        }
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    /// The caret's byte offset into `content`.
    pub fn cursor(&self) -> usize {
        self.cursor_offset()
    }

    pub fn mentions(&self) -> &[ComposerMention] {
        &self.mentions
    }

    pub fn context_files(&self) -> &[String] {
        &self.context_files
    }

    pub fn set_context_files(&mut self, context_files: Vec<String>) {
        self.context_files = context_files;
    }

    pub fn remove_context_file(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.context_files.len() {
            self.context_files.remove(index);
            cx.notify();
        }
    }

    /// Insert an accepted file mention as an inline chip.
    /// Inserts the filename into the text buffer and tracks the full path in the mention.
    pub fn insert_file_mention(&mut self, range: Range<usize>, path: &str, cx: &mut Context<Self>) {
        let clean = path.trim_end_matches(['/', '\\']);
        let label = std::path::Path::new(clean)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(clean)
            .to_string();
        self.insert_mention_chip(range, label, path.to_string(), cx);
    }

    /// Insert an accepted skill as an inline chip. The buffer keeps the
    /// plain `/name` text, which is what the agent reads.
    pub fn insert_skill_mention(
        &mut self,
        range: Range<usize>,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        let chip = ComposerMention::skill(0..0, name);
        self.insert_mention_chip(range, chip.label, chip.path, cx);
    }

    /// Insert an accepted model reference as an inline chip. The buffer
    /// keeps the plain `#model-id` the server resolves against the catalog.
    pub fn insert_model_mention(
        &mut self,
        range: Range<usize>,
        provider: &str,
        model_id: &str,
        cx: &mut Context<Self>,
    ) {
        let chip = ComposerMention::model(0..0, Some(provider), model_id);
        self.insert_mention_chip(range, chip.label, chip.path, cx);
    }

    /// Insert an accepted chat reference as an inline chip. The buffer keeps
    /// the plain `$slug` text, which is what the server parses.
    pub fn insert_chat_mention(&mut self, range: Range<usize>, slug: &str, cx: &mut Context<Self>) {
        let chip = ComposerMention::chat(0..0, slug);
        self.insert_mention_chip(range, chip.label, chip.path, cx);
    }

    /// Insert a paste chip for an async-uploaded paste: explicit label
    /// (`pasted 5,000 lines`), server path as the mention target. The
    /// label — not the path — is what lands in the message text, so the
    /// bubble's mention matcher re-renders the pill unchanged. The chip
    /// lands at the caret: the original paste range may be stale by the
    /// time the upload returns, and replacing whatever the user selected
    /// since would eat their edits.
    pub fn insert_paste_mention(
        &mut self,
        _range: Range<usize>,
        path: &str,
        label: String,
        cx: &mut Context<Self>,
    ) {
        let caret = self.cursor();
        self.insert_mention_chip(caret..caret, label, path.to_string(), cx);
    }

    /// Mark a chip as an upload in flight or failed. The chip keeps its
    /// placeholder path until [`Self::rename_mention_path`] lands the server
    /// path, so status is keyed by that placeholder.
    pub fn set_mention_status(
        &mut self,
        path: &str,
        status: Option<MentionChipStatus>,
        cx: &mut Context<Self>,
    ) {
        match status {
            Some(status) => {
                self.mention_statuses.insert(path.to_string(), status);
            }
            None => {
                self.mention_statuses.remove(path);
            }
        }
        cx.notify();
    }

    /// Point an in-flight chip at the server path its upload landed on. The
    /// chip's label text stays as-is; the path is what the prompt sends.
    pub fn rename_mention_path(&mut self, from: &str, to: String, cx: &mut Context<Self>) {
        for mention in &mut self.mentions {
            if mention.path == from {
                mention.path = to.clone();
            }
        }
        self.history.rename_mention_path(from, &to);
        self.mention_statuses.remove(from);
        cx.notify();
    }

    /// The paths ready to ride a prompt: chips still uploading or failed hold
    /// placeholder paths that name no server file, so they stay out.
    pub fn ready_mention_paths(&self) -> Vec<String> {
        self.mentions
            .iter()
            .filter(|mention| !self.mention_statuses.contains_key(&mention.path))
            .map(|mention| mention.path.clone())
            .collect()
    }

    /// True while any chip is still uploading or failed: the prompt must not
    /// submit placeholder paths, and the send button says so.
    pub fn has_pending_uploads(&self) -> bool {
        self.mentions
            .iter()
            .any(|mention| self.mention_statuses.contains_key(&mention.path))
    }

    /// Hold a chip's text for its hover card, so it shows without a fetch.
    pub fn preload_hover(&mut self, path: &str, text: &str, cx: &mut Context<Self>) {
        self.text_hover
            .update(cx, |hover, _| hover.preload(path, text));
    }

    /// Swap one chip for plain text, for an upload that falls back to inline.
    pub fn replace_mention_with_text(&mut self, path: &str, text: &str, cx: &mut Context<Self>) {
        // Undo can bring the chip back, and its placeholder must not be sent.
        self.mention_statuses
            .insert(path.to_string(), MentionChipStatus::Failed);
        let range = self
            .mentions
            .iter()
            .find(|mention| mention.path == path)
            .map(|mention| self.mention_atom_range(mention));
        if let Some(range) = range {
            self.replace_range(range, text, cx);
        }
    }

    /// Show an upload's progress inside its chip: the label becomes
    /// `file · 42%`. Call again with a new percent; clear with
    /// [`Self::clear_mention_progress`].
    pub fn set_mention_progress(&mut self, path: &str, percent: u64, cx: &mut Context<Self>) {
        self.with_mention_label(path, |base| Some(format!("{base} · {percent}%")), cx);
    }

    /// Restore a chip's label to the bare filename once its upload resolves.
    pub fn clear_mention_progress(&mut self, path: &str, cx: &mut Context<Self>) {
        self.with_mention_label(path, |_| None, cx);
    }

    /// Rewrite one mention's label text in the buffer. `edit` returns the new
    /// label, or `None` to restore the base filename (strip a ` · N%` tail).
    fn with_mention_label(
        &mut self,
        path: &str,
        edit: impl Fn(&str) -> Option<String>,
        cx: &mut Context<Self>,
    ) {
        let found = self
            .mentions
            .iter()
            .find(|mention| mention.path == path)
            .map(|mention| (mention.range.clone(), mention.label.clone()));
        let Some((range, label)) = found else {
            return;
        };
        let base = label
            .split_once(" · ")
            .map_or(label.as_str(), |(base, _)| base)
            .to_string();
        let Some(new_label) = edit(&base) else {
            if label != base {
                self.replace_label_at(&range, path, &base, cx);
            }
            return;
        };
        if new_label != label {
            self.replace_label_at(&range, path, &new_label, cx);
        }
    }

    /// Swap one mention's label text in the buffer and keep its record in
    /// step: the splice drops any mention it overlaps (including this one),
    /// so the rewritten mention is re-recorded over the new text.
    fn replace_label_at(
        &mut self,
        range: &Range<usize>,
        path: &str,
        new_label: &str,
        cx: &mut Context<Self>,
    ) {
        self.apply_text_splice(range, new_label);
        // Progress ticks resize the label under a live caret; left alone it
        // would drift into the chip and the next keystroke would break it.
        let new_end = range.start + new_label.len();
        let shift = |offset: usize| {
            if offset >= range.end {
                offset - range.end + new_end
            } else {
                offset.min(new_end)
            }
        };
        self.selected_range = shift(self.selected_range.start)..shift(self.selected_range.end);
        self.marked_range = self
            .marked_range
            .take()
            .map(|marked| shift(marked.start)..shift(marked.end));
        self.mentions.push(ComposerMention {
            range: range.start..new_end,
            path: path.to_string(),
            label: new_label.to_string(),
        });
        self.reconcile_mentions();
        cx.notify();
    }

    /// Chip color overrides by placeholder path: an uploading chip reads as
    /// in-progress (muted), a failed chip as an error (danger).
    pub(crate) fn mention_styles(
        &self,
        theme: &Theme,
    ) -> HashMap<String, (gpui::Hsla, gpui::Hsla)> {
        self.mention_statuses
            .iter()
            .map(|(path, status)| {
                let colors = match status {
                    MentionChipStatus::Uploading => {
                        (theme.text_secondary, theme.text_secondary.opacity(0.10))
                    }
                    MentionChipStatus::Failed => (theme.danger, theme.danger_soft),
                };
                (path.clone(), colors)
            })
            .collect()
    }

    /// Shared body of the chip inserts: reserves room for the icon, writes
    /// the label, and records the mention so edits keep it in step.
    fn insert_mention_chip(
        &mut self,
        range: Range<usize>,
        label: String,
        path: String,
        cx: &mut Context<Self>,
    ) {
        // Caret offsets from selection state are char counts while `content`
        // is indexed by bytes; a multibyte char before the caret would land
        // the slice inside it, so clamp down to the nearest boundary.
        let clamp = |mut at: usize| {
            at = at.min(self.content.len());
            while at > 0 && !self.content.is_char_boundary(at) {
                at -= 1;
            }
            at
        };
        let start = clamp(range.start);
        let end = clamp(range.end).max(start);
        // A caret that lands inside another chip's text (its label or the
        // ` · N%` progress suffix) would split that chip apart; insert
        // just after it instead.
        if let Some(hit) = self
            .mentions
            .iter()
            .find(|m| m.range.start < start && start < m.range.end)
            .cloned()
        {
            let at = hit.range.end.min(self.content.len());
            return self.insert_mention_chip(at..at, label, path, cx);
        }
        let prev_is_whitespace = start > 0
            && self.content[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace());
        let separator = if start == 0 || prev_is_whitespace {
            ""
        } else {
            " "
        };
        let prefix = format!("{separator}{MENTION_LEAD}");
        // The pill's wash overhangs the label on the right, so one trailing
        // space leaves no visible gap before the next word; two do.
        let insert_text = format!("{prefix}{label}{MENTION_TRAIL}");
        let lead = prefix.len();
        let mention_len = label.len();
        self.replace_range(start..end, &insert_text, cx);
        let mention_range = (start + lead)..(start + lead + mention_len);
        self.mentions
            .retain(|m| m.range.end <= start || m.range.start >= start + insert_text.len());
        self.mentions.push(ComposerMention {
            range: mention_range,
            path,
            label,
        });
        self.reconcile_mentions();
        cx.notify();
    }

    fn adjust_mentions(&mut self, edit_range: &Range<usize>, new_text_len: usize) {
        mentions::adjust_mentions(&mut self.mentions, edit_range, new_text_len);
    }

    fn reconcile_mentions(&mut self) {
        mentions::reconcile_mentions(&mut self.mentions, &self.content);
    }

    /// Apply a text splice with mention bookkeeping. Every edit — typing,
    /// backspace, completion inserts, IME commits — must go through here so
    /// pill records can never drift from the text: `adjust_mentions` shifts
    /// or drops mentions touched by the edit, and `reconcile_mentions` is the
    /// final net that drops any mention whose text no longer matches.
    fn apply_text_splice(&mut self, range: &Range<usize>, text: &str) {
        let images_before = self.image_numbers();
        self.adjust_mentions(range, text.len());
        self.content =
            (self.content[..range.start].to_owned() + text + &self.content[range.end..]).into();
        self.reconcile_mentions();
        self.note_removed_images(images_before);
        self.refresh_highlight();
    }

    fn image_numbers(&self) -> Vec<usize> {
        self.mentions
            .iter()
            .filter_map(ComposerMention::image_number)
            .collect()
    }

    fn note_removed_images(&mut self, before: Vec<usize>) {
        let after = self.image_numbers();
        self.pending_removed_images
            .extend(before.into_iter().filter(|n| !after.contains(n)));
    }

    /// Tell the owner which image chips the last edit dropped, so it can drop
    /// their attachments and call [`Self::renumber_images`].
    pub(crate) fn flush_removed_images(&mut self, cx: &mut Context<Self>) {
        if self.pending_removed_images.is_empty() {
            return;
        }
        let mut removed = std::mem::take(&mut self.pending_removed_images);
        removed.sort_unstable();
        removed.dedup();
        cx.emit(ComposerImagesRemoved(removed));
    }

    /// Put an `[Image N]` chip in the prompt: at the caret when the field has
    /// focus (you are typing), at the end otherwise (picker, drop, screenshot).
    pub fn insert_image_chip(&mut self, number: usize, cx: &mut Context<Self>) {
        let at = if self.rendered_focused {
            self.cursor_offset().min(self.content.len())
        } else {
            self.content.len()
        };
        let chip = ComposerMention::image(0..0, number);
        self.insert_mention_chip(at..at, chip.label, chip.path, cx);
    }

    /// The staged images the hover card draws from.
    pub fn set_image_attachments(&mut self, attachments: Rc<[console_core::ImageAttachment]>) {
        if !Rc::ptr_eq(&self.image_attachments, &attachments) {
            self.image_attachments = attachments;
        }
    }

    /// After attachments `removed` (1-based) were dropped, rewrite each
    /// remaining chip to its new position so `[Image N]` keeps matching the
    /// Nth attachment.
    pub fn renumber_images(&mut self, removed: &[usize], cx: &mut Context<Self>) {
        // Undoing past this would bring back a marker whose image is gone.
        if !removed.is_empty() {
            self.history = EditHistory::default();
        }
        // (old range, new label) for every image chip, in text order.
        let mut swaps: Vec<(Range<usize>, String)> = self
            .mentions
            .iter()
            .filter_map(|m| {
                let number = m.image_number()?;
                let shifted = number - removed.iter().filter(|&&r| r < number).count();
                Some((m.range.clone(), ComposerMention::image(0..0, shifted).label))
            })
            .collect();
        swaps.sort_by_key(|(range, _)| range.start);
        if swaps.is_empty() {
            return;
        }
        let mut content = String::with_capacity(self.content.len());
        let mut copied = 0;
        for (range, label) in &swaps {
            content.push_str(&self.content[copied..range.start]);
            content.push_str(label);
            copied = range.end;
        }
        content.push_str(&self.content[copied..]);
        // Where an old offset lands once every earlier chip changed length.
        let map = |offset: usize| -> usize {
            let mut mapped = offset as isize;
            for (range, label) in &swaps {
                if range.end <= offset {
                    mapped += label.len() as isize - range.len() as isize;
                }
            }
            mapped.max(0) as usize
        };
        for mention in &mut self.mentions {
            let start = map(mention.range.start);
            let mut end = map(mention.range.end);
            if let Some(number) = mention.image_number() {
                let shifted = number - removed.iter().filter(|&&r| r < number).count();
                let chip = ComposerMention::image(0..0, shifted);
                end = start + chip.label.len();
                mention.label = chip.label;
                mention.path = chip.path;
            }
            mention.range = start..end;
        }
        let cursor = map(self.cursor_offset());
        self.content = content.into();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.history = EditHistory::default();
        self.refresh_highlight();
        cx.emit(ComposerEvent::Edited);
        cx.notify();
    }

    /// Splice `text` over `range` and put the caret after it. This is the
    /// autocompletion insert: unlike [`EntityInputHandler::replace_text_in_range`]
    /// it takes byte offsets and no window, so an action handler can call it.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let range = range.start.min(self.content.len())..range.end.min(self.content.len());
        if !self.content.is_char_boundary(range.start)
            || !self.content.is_char_boundary(range.end)
            || range.start > range.end
        {
            return;
        }
        // Editing a recalled prompt leaves history navigation mode; the next
        // Up starts a new navigation with this edited text as the draft.
        self.prompt_history.reset_navigation();
        // A discrete undo step: picking a completion or replacing a match
        // must not coalesce with the typing around it.
        self.history.seal();
        self.record_edit_history(&range, text, false);
        self.apply_text_splice(&range, text);
        let offset = range.start + text.len();
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.marked_range = None;
        self.vertical_navigation = None;
        self.history.seal();
        self.pause_blink_cursor(cx);
        cx.emit(ComposerEvent::Edited);
        self.flush_removed_images(cx);
        cx.notify();
    }

    /// Replace the painted find-match washes. Ranges must be sorted and
    /// non-overlapping; `active` indexes into `matches`. Purely visual — the
    /// content is untouched, so no [`ComposerEvent::Edited`] is emitted.
    pub fn set_search_matches(
        &mut self,
        matches: Vec<Range<usize>>,
        active: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if self.search_matches == matches && self.active_search_match == active {
            return;
        }
        self.search_matches = matches;
        self.active_search_match = active;
        cx.notify();
    }

    pub fn selected_range(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    /// Move the selection to `range`, as find-next does when it lands on a
    /// match. Ignored unless the range sits on character boundaries, so a
    /// selection computed against stale content cannot split a code point.
    pub fn select_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        if range.start > range.end
            || range.end > self.content.len()
            || !self.content.is_char_boundary(range.start)
            || !self.content.is_char_boundary(range.end)
        {
            return;
        }
        self.selected_range = range;
        self.selection_reversed = false;
        self.vertical_navigation = None;
        self.pause_blink_cursor(cx);
        cx.notify();
    }

    /// Select the whole content, the way reopening a find bar re-arms its
    /// query for retyping. Unlike the `SelectAll` action this needs no window.
    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        self.vertical_navigation = None;
        self.pause_blink_cursor(cx);
        cx.notify();
    }

    /// Where `offset` sits in the window as of the last paint, with the line
    /// height, so a find bar can scroll a match into view. `None` until the
    /// field has painted once.
    pub fn position_for_offset(&self, offset: usize) -> Option<(Point<Pixels>, Pixels)> {
        let layout = self.last_layout.as_ref()?;
        let position = layout.position_for_index(offset.min(self.content.len()))?;
        Some((position, layout.line_height()))
    }

    /// Height of each logical line as laid out, so a gutter can put one number
    /// per line even when soft wrap gives a line several visual rows.
    ///
    /// Read from the previous frame's layout — a gutter is therefore one frame
    /// behind a reflow, which is invisible next to the reflow itself.
    pub fn wrapped_line_heights(&self) -> Vec<Pixels> {
        let Some(layout) = self.last_layout.as_ref() else {
            return Vec::new();
        };
        let line_height = layout.line_height();
        layout
            .line_layouts()
            .iter()
            .map(|line| line_height * (line.wrap_boundaries().len() + 1) as f32)
            .collect()
    }

    /// Submit the field's current text as a composer message — the same path
    /// Enter takes: records prompt history, emits [`ComposerEvent::Submit`],
    /// and clears the field. No-op when empty or outside composer mode.
    /// Callers that are not the keyboard (the file-comment card's Send
    /// button) use this instead of synthesizing a keypress.
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        if self.mode != FieldMode::Composer {
            return;
        }
        let value = self.content.trim().to_owned();
        if value.is_empty() && !self.allow_empty_submit {
            return;
        }
        // Submitting now would send a placeholder path and clear the chip.
        if self.has_pending_uploads() {
            return;
        }
        let context_files: Vec<String> = self.mentions.iter().map(|m| m.path.clone()).collect();
        if !value.is_empty() {
            self.prompt_history
                .record(value.clone(), context_files.clone(), None);
        }
        cx.emit(ComposerEvent::Submit(value, context_files));
        self.clear(cx);
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.prompt_history.reset_navigation();
        let changed = !self.content.is_empty();
        self.content = "".into();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.vertical_navigation = None;
        self.highlight.clear();
        self.mentions.clear();
        self.context_files.clear();
        // A programmatic clear is a new baseline, not an edit to step back
        // over — a submitted prompt should not resurface via the undo shortcut.
        if changed {
            self.history = EditHistory::default();
        }
        self.pause_blink_cursor(cx);
        if changed {
            cx.emit(ComposerEvent::Edited);
        }
        cx.notify();
    }

    pub fn set_content(&mut self, content: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.set_content_with_mentions(content, Vec::new(), cx);
    }

    pub fn set_content_with_mentions(
        &mut self,
        content: impl Into<SharedString>,
        mentions: Vec<ComposerMention>,
        cx: &mut Context<Self>,
    ) {
        self.prompt_history.reset_navigation();
        let content = content.into();
        let changed = self.content != content;
        self.content = content;
        let offset = self.content.len();
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.marked_range = None;
        self.vertical_navigation = None;
        self.mentions = mentions;
        self.reconcile_mentions();
        // A load or reload from disk is a new baseline: undoing into text
        // from before an external change would silently revert that change.
        // An unchanged reload keeps the history alive.
        if changed {
            self.history = EditHistory::default();
        }
        self.refresh_highlight();
        self.pause_blink_cursor(cx);
        if changed {
            cx.emit(ComposerEvent::Edited);
        }
        cx.notify();
    }

    /// Restore a queued prompt together with its structured file mentions.
    /// Queued prompts persist paths but not editor ranges, so recover the
    /// visible basename tokens before the composer becomes editable again.
    pub fn set_content_with_context_files(
        &mut self,
        content: impl Into<SharedString>,
        context_files: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let content = content.into();
        let mentions = mentions_from_context_files(&content, &context_files);
        self.context_files = context_files;
        self.set_content_with_mentions(content, mentions, cx);
        self.restore_mention_padding();
        let offset = self.content.len();
        self.selected_range = offset..offset;
    }

    fn on_focus(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        // Regaining focus is a gesture boundary — Zed finalizes its last
        // transaction here too — so edits from separate visits never merge
        // into one undo step.
        self.history.seal();
        // A fresh reconcile scrolls the caret into view on the next paint;
        // without it, refocusing on a long prompt leaves the caret offscreen.
        self.caret_reconciled = None;
        cx.notify();
        // Programmatic focus can land while the window is backgrounded (async
        // session restore, draft refocus). The paint path hides the caret in
        // inactive windows, so starting the blink loop here would only burn
        // repaints; `observe_window_activation` starts it on real activation.
        if self.window_active_for_blink {
            self.blink_cursor.update(cx, |cursor, cx| cursor.start(cx));
        }
        cx.emit(ComposerEvent::Focus);
    }

    fn on_blur(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        // An armed focusing click dies with the focus it was tied to.
        self.focus_click_select_all = false;
        if self.context_menu_preserves_visual_focus() {
            cx.notify();
            return;
        }
        self.blink_cursor.update(cx, |cursor, cx| cursor.stop(cx));
    }

    pub(crate) fn pause_blink_cursor(&mut self, cx: &mut Context<Self>) {
        self.blink_cursor.update(cx, |cursor, cx| cursor.pause(cx));
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let offset = self.previous_boundary(self.cursor_offset());
            self.move_to(self.skip_mention_lead(offset, false), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let offset = self.next_boundary(self.cursor_offset());
            self.move_to(self.skip_mention_lead(offset, true), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if self.mode == FieldMode::Composer
            && (self.prompt_history.is_navigating() || self.is_at_visual_boundary(false))
            && self.navigate_prompt_history(false, cx)
        {
            return;
        }
        self.move_vertically(false, cx);
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if self.mode == FieldMode::Composer
            && self.prompt_history.is_navigating()
            && self.navigate_prompt_history(true, cx)
        {
            return;
        }
        self.move_vertically(true, cx);
    }

    fn is_at_visual_boundary(&self, first: bool) -> bool {
        if !self.selected_range.is_empty() {
            return false;
        }
        let Some(layout) = self
            .last_layout
            .as_ref()
            .filter(|layout| layout.len() == self.content.len())
        else {
            return !self.content.contains('\n');
        };
        let Some(position) = layout.position_for_index(self.cursor_offset()) else {
            return false;
        };
        let row = ((position.y - layout.bounds().top()) / layout.line_height()) as usize;
        let row_count = visual_row_count(layout);
        if first {
            row == 0
        } else {
            row + 1 >= row_count
        }
    }

    fn navigate_prompt_history(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let current_context_files: Vec<String> =
            self.mentions.iter().map(|m| m.path.clone()).collect();
        let Some(entry) = self
            .prompt_history
            .navigate(down, &self.content, &current_context_files)
        else {
            return false;
        };
        // After a successful navigate, a cleared index means the forward step
        // ran off the end of the list and restored the saved draft. Stepping
        // back always sets an index, so this is unambiguous.
        let is_draft = !self.prompt_history.is_navigating();
        let message_id = entry.message_id.clone();
        self.content = entry.text.into();
        self.mentions = mentions_from_context_files(&self.content, &entry.context_files);
        self.restore_mention_padding();
        let offset = self.content.len();
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.marked_range = None;
        self.vertical_navigation = None;
        self.refresh_highlight();
        self.pause_blink_cursor(cx);
        cx.emit(ComposerEvent::Edited);
        // The app owns staged attachments, so tell it which message was
        // recalled and let it swap the chips to match.
        cx.emit(ComposerEvent::HistoryRecalled {
            message_id,
            is_draft,
        });
        cx.notify();
        true
    }

    /// Replace the current composer prompt with one of the submitted user
    /// prompts. Moving down past the newest entry restores the draft captured
    /// when history navigation began.
    pub fn set_prompt_history(&mut self, entries: Vec<PromptHistoryEntry>, cx: &mut Context<Self>) {
        self.prompt_history.set_entries(entries);
        cx.notify();
    }

    /// Record a prompt submitted by the owning app. Consecutive duplicates are
    /// collapsed, while older repeated prompts remain valid history entries.
    /// `context_files` are the full paths of any inline file mentions the
    /// prompt carried, so recalling it later can rebuild its mention chips.
    /// `message_id` is the id the server assigned to the resulting user
    /// message, when it is already known — pass `None` at submit time and let
    /// the later `set_prompt_history` rebuild from the transcript fill it in.
    pub fn record_prompt_history(
        &mut self,
        prompt: impl Into<String>,
        context_files: Vec<String>,
        message_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.prompt_history
            .record(prompt.into(), context_files, message_id);
        cx.notify();
    }

    /// Move by one rendered row, not merely one newline-delimited line. This
    /// is the textarea convention: soft wraps count, and the original x goal
    /// survives a shorter row between two longer ones.
    fn move_vertically(&mut self, down: bool, cx: &mut Context<Self>) {
        if self.mode == FieldMode::Search {
            self.vertical_navigation = None;
            cx.propagate();
            return;
        }

        let anchor = if down {
            self.selected_range.end
        } else {
            self.selected_range.start
        };
        let Some(layout) = self
            .last_layout
            .as_ref()
            .filter(|layout| layout.len() == self.content.len())
        else {
            // The field normally has a current layout whenever it can receive
            // a key. If an edit and this action race the next paint, let an
            // enclosing surface handle the arrow rather than navigating with
            // stale geometry.
            self.vertical_navigation = None;
            cx.propagate();
            return;
        };
        let row_count = visual_row_count(layout);
        if row_count == 0 {
            cx.propagate();
            return;
        }

        let bounds = layout.bounds();
        let layout_width = bounds.size.width;
        let continuing = if self.selected_range.is_empty() {
            self.vertical_navigation.filter(|navigation| {
                navigation.cursor_offset == anchor
                    && navigation.layout_width == layout_width
                    && navigation.visual_row < row_count
            })
        } else {
            None
        };
        let (current_row, goal_x) = if let Some(navigation) = continuing {
            (navigation.visual_row, navigation.goal_x)
        } else {
            let Some(position) = layout.position_for_index(anchor) else {
                self.vertical_navigation = None;
                cx.propagate();
                return;
            };
            let row = ((position.y - bounds.top()) / layout.line_height()) as usize;
            (row.min(row_count - 1), position.x - bounds.left())
        };
        let target_row = if down {
            (current_row + 1).min(row_count - 1)
        } else {
            current_row.saturating_sub(1)
        };
        let Some((offset, cursor_x)) = visual_row_offset_for_x(layout, target_row, goal_x) else {
            self.vertical_navigation = None;
            cx.propagate();
            return;
        };

        let previous_range = self.selected_range.clone();
        let previous_row = continuing.map(|navigation| navigation.visual_row);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.vertical_navigation = Some(VerticalNavigation {
            goal_x,
            visual_row: target_row,
            cursor_x,
            cursor_offset: offset,
            layout_width,
        });
        self.pause_blink_cursor(cx);
        cx.notify();

        // Match Zed/native controls at the boundary: if neither the text
        // selection nor its soft-wrap affinity moved, an enclosing surface
        // gets a chance to use the arrow.
        if previous_range == self.selected_range && previous_row == Some(target_row) {
            cx.propagate();
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    /// The newline-delimited line containing `offset`: the unit triple-click
    /// selects and Home/End move within, the way native text fields treat
    /// wrapped text.
    fn line_range_at(&self, offset: usize) -> Range<usize> {
        let offset = offset.min(self.content.len());
        let start = self.content[..offset].rfind('\n').map_or(0, |i| i + 1);
        let end = self.content[offset..]
            .find('\n')
            .map_or(self.content.len(), |i| offset + i);
        start..end
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_range_at(self.cursor_offset()).start, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_range_at(self.cursor_offset()).end, cx);
    }

    fn move_to_document_start(
        &mut self,
        _: &MoveToDocumentStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(0, cx);
    }

    fn move_to_document_end(
        &mut self,
        _: &MoveToDocumentEnd,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(self.content.len(), cx);
    }

    fn move_to_previous_word(
        &mut self,
        _: &MoveToPreviousWord,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = if self.selected_range.is_empty() {
            previous_word_boundary(&self.content, self.cursor_offset())
        } else {
            self.selected_range.start
        };
        self.move_to(offset, cx);
    }

    fn move_to_next_word(&mut self, _: &MoveToNextWord, _: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.selected_range.is_empty() {
            next_word_boundary(&self.content, self.cursor_offset())
        } else {
            self.selected_range.end
        };
        self.move_to(offset, cx);
    }

    fn select_to_start(&mut self, _: &SelectToStart, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_range_at(self.cursor_offset()).start, cx);
    }

    fn select_to_end(&mut self, _: &SelectToEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_range_at(self.cursor_offset()).end, cx);
    }

    fn select_to_document_start(
        &mut self,
        _: &SelectToDocumentStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(0, cx);
    }

    fn select_to_document_end(
        &mut self,
        _: &SelectToDocumentEnd,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.content.len(), cx);
    }

    fn select_to_previous_word(
        &mut self,
        _: &SelectToPreviousWord,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(
            previous_word_boundary(&self.content, self.cursor_offset()),
            cx,
        );
    }

    fn select_to_next_word(
        &mut self,
        _: &SelectToNextWord,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(next_word_boundary(&self.content, self.cursor_offset()), cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if (matches!(self.mode, FieldMode::Composer) || matches!(self.mode, FieldMode::Search))
            && self.content.is_empty()
        {
            cx.emit(ComposerEvent::BackspaceOnEmpty);
            return;
        }
        if self.remove_mention_before_caret(cx) {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.remove_mention_after_caret(cx) {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete_to_start(&mut self, _: &DeleteToStart, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.line_range_at(self.cursor_offset()).start, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete_to_end(&mut self, _: &DeleteToEnd, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.line_range_at(self.cursor_offset()).end, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete_to_previous_word(
        &mut self,
        _: &DeleteToPreviousWord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.remove_mention_before_caret(cx) {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(
                previous_word_boundary(&self.content, self.cursor_offset()),
                cx,
            );
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete_to_next_word(
        &mut self,
        _: &DeleteToNextWord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.remove_mention_after_caret(cx) {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(next_word_boundary(&self.content, self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            FieldMode::Code => {
                self.replace_text_in_range(None, "\n", window, cx);
            }
            // A search query survives its own submission — Enter means "find
            // next", not "send" — and stays untrimmed because leading or
            // trailing spaces are part of what is searched for.
            FieldMode::Search => {
                cx.emit(ComposerEvent::Submit(self.content.to_string(), vec![]));
            }
            FieldMode::Composer => {
                self.submit(cx);
            }
        }
    }

    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == FieldMode::Search {
            // Find bars and picker fields assign Shift+Enter their own meaning.
            cx.propagate();
            return;
        }
        self.replace_text_in_range(None, "\n", window, cx);
    }

    fn submit_steer(&mut self, _: &SubmitSteer, _: &mut Window, cx: &mut Context<Self>) {
        if self.mode != FieldMode::Composer {
            // Search and code fields have no running turn to steer; let an
            // outer handler claim the primary-modifier Enter shortcut instead of swallowing it.
            cx.propagate();
            return;
        }
        let value = self.content.trim().to_owned();
        if value.is_empty() && !self.allow_empty_submit {
            return;
        }
        let context_files: Vec<String> = self
            .mentions
            .iter()
            .map(|mention| mention.path.clone())
            .collect();
        if !value.is_empty() {
            self.prompt_history
                .record(value.clone(), context_files.clone(), None);
        }
        cx.emit(ComposerEvent::SubmitSteer(value, context_files));
        self.clear(cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(clipboard) = cx.read_from_clipboard() else {
            return;
        };
        if self.mode == FieldMode::Composer
            && let Some(entries) = attachment_paste_entries(&clipboard)
        {
            cx.emit(ComposerAttachmentPaste(entries));
            return;
        }
        let Some(text) = clipboard.text() else {
            return;
        };
        self.insert_pasted_text(&text, window, cx);
    }

    /// Insert clipboard text with the mode's line-break handling and the
    /// large-paste chip detour. Shared by Ctrl/Cmd+V and Linux middle-click
    /// primary-selection paste.
    fn insert_pasted_text(&mut self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = match self.mode {
            // A search box is a single line — collapse all line breaks to spaces.
            FieldMode::Search => raw.replace(['\n', '\r'], " "),
            // The composer supports multiple lines (Shift+Enter), so preserve
            // them when pasting. Only normalize Windows-style \r\n → \n and
            // strip any bare \r that the clipboard may carry.
            FieldMode::Composer => raw.replace("\r\n", "\n").replace('\r', ""),
            FieldMode::Code => raw.replace('\r', ""),
        };
        // A paste is its own undo step, never part of the typing around it —
        // the native NSTextView boundary, stricter than Zed's time grouping.
        self.history.seal();
        if self.large_paste_chip && is_large_paste(&text) {
            cx.emit(ComposerLargePaste {
                text,
                range: self.selected_range.clone(),
            });
            return;
        }
        self.replace_text_in_range(None, &text, window, cx);
        self.history.seal();
    }

    /// Linux primary-selection paste on middle click, the way every native
    /// toolkit pastes: the caret lands where the user clicked, then the
    /// primary selection's text is inserted there.
    #[cfg(target_os = "linux")]
    fn on_middle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let Some(text) = cx.read_from_primary().and_then(|item| item.text()) else {
            return;
        };
        self.move_to(self.index_for_mouse_position(event.position), cx);
        self.insert_pasted_text(&text, window, cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if self.masked {
            return;
        }
        if self.selected_range.is_empty() {
            // Nothing here to copy. The composer holds focus almost all the
            // time, so propagating lets an outer handler — the transcript's
            // text selection — answer the keystroke instead of swallowing it.
            cx.propagate();
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(
            self.content[self.selected_range.clone()].to_string(),
        ));
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.masked {
            return;
        }
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            // Like paste, a cut never coalesces with surrounding deletions.
            self.history.seal();
            self.replace_text_in_range(None, "", window, cx);
            self.history.seal();
        }
    }

    /// Route a splice into the history before it is applied: composition
    /// splices amend the open composition step, everything else records —
    /// and possibly coalesces — normally.
    pub(crate) fn record_edit_history(
        &mut self,
        range: &Range<usize>,
        new_text: &str,
        composing: bool,
    ) {
        if composing {
            self.history.record_composition(
                &self.content,
                range,
                new_text,
                self.selected_range.clone(),
                self.selection_reversed,
                &self.mentions,
                Instant::now(),
            );
        } else {
            self.history.record(
                &self.content,
                range,
                new_text,
                self.selected_range.clone(),
                self.selection_reversed,
                &self.mentions,
                Instant::now(),
            );
        }
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        // While text is marked the IME owns the field; undoing under an
        // active composition would desync it.
        if self.read_only || self.marked_range.is_some() {
            return;
        }
        let images_before = self.image_numbers();
        let Some((content, selection, selection_reversed)) =
            self.history.undo(&self.content, &mut self.mentions)
        else {
            return;
        };
        self.apply_history_step(content, selection, selection_reversed, images_before, cx);
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only || self.marked_range.is_some() {
            return;
        }
        let images_before = self.image_numbers();
        let Some((content, selection, selection_reversed)) =
            self.history.redo(&self.content, &mut self.mentions)
        else {
            return;
        };
        self.apply_history_step(content, selection, selection_reversed, images_before, cx);
    }

    fn apply_history_step(
        &mut self,
        content: String,
        selection: Range<usize>,
        selection_reversed: bool,
        images_before: Vec<usize>,
        cx: &mut Context<Self>,
    ) {
        self.content = content.into();
        self.selected_range = selection;
        self.selection_reversed = selection_reversed;
        self.marked_range = None;
        self.vertical_navigation = None;
        self.refresh_highlight();
        self.reconcile_mentions();
        self.note_removed_images(images_before);
        // A chip deleted mid-upload comes back with the percentage it had; the
        // upload may have finished without it.
        let settled: Vec<String> = self
            .mentions
            .iter()
            .filter(|m| m.label.contains(" · ") && m.label.ends_with('%'))
            .filter(|m| self.mention_statuses.get(&m.path) != Some(&MentionChipStatus::Uploading))
            .map(|m| m.path.clone())
            .collect();
        for path in settled {
            self.clear_mention_progress(&path, cx);
        }
        self.pause_blink_cursor(cx);
        cx.emit(ComposerEvent::Edited);
        self.flush_removed_images(cx);
        cx.notify();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.click_count == 1
            && let Some((index, on_icon)) = self.mention_chip_at(event.position)
            && let Some(mention) = self.mentions.get(index).cloned()
        {
            if on_icon {
                self.hovered_mention = None;
                self.remove_mention_atom(mention, cx);
                return;
            }
            if let Some(number) = mention.image_number() {
                self.image_hover.update(cx, |hover, cx| hover.dismiss(cx));
                cx.emit(ComposerImagePreview(number));
                return;
            }
        }
        self.vertical_navigation = None;
        self.is_selecting = true;
        self.selected_word_range = None;
        // A plain click that is also the focusing click arms select-all for
        // its release. This handler runs before gpui's focus-on-mouse-down
        // transfer (user listeners dispatch first in the bubble phase), so
        // the pre-click focus is still observable here.
        self.focus_click_select_all = self.select_all_on_focus_click
            && event.click_count == 1
            && !event.modifiers.shift
            && !self.is_visually_focused(window);
        let offset = self.index_for_mouse_position(event.position);

        // The release that selected everything was a focusing click, not part
        // of this click chain: a native address bar collapses its select-all
        // to a caret on the next click instead of reading it as a double or
        // triple click.
        if std::mem::take(&mut self.focus_click_selected_all)
            && event.click_count > 1
            && !event.modifiers.shift
        {
            self.move_to(offset, cx);
            return;
        }

        if event.click_count >= 3 {
            let range = self.line_range_at(offset);
            self.selected_range = range.clone();
            self.selection_reversed = false;
            self.selected_word_range = Some(range);
            self.pause_blink_cursor(cx);
            cx.notify();
            return;
        }

        if event.click_count == 2 {
            let range = word_range_at(&self.content, offset);
            self.selected_range = range.clone();
            self.selection_reversed = false;
            self.selected_word_range = (!range.is_empty()).then_some(range);
            self.pause_blink_cursor(cx);
            cx.notify();
            return;
        }

        if event.modifiers.shift {
            self.select_to(offset, cx);
            return;
        }

        // A plain click inside the selection waits: it either drags the text
        // somewhere else or, released in place, places the caret — native
        // text views never collapse the caret before knowing which. Selections
        // spanning a mention chip stay put; splicing around a chip would
        // orphan its record.
        let selection = self.selected_range.clone();
        if event.click_count == 1
            && !self.read_only
            && self.marked_range.is_none()
            && !selection.is_empty()
            && selection.contains(&offset)
            && !self
                .mentions
                .iter()
                .any(|m| m.range.start < selection.end && selection.start < m.range.end)
        {
            self.pending_drag_move = Some((selection, event.position));
            self.is_selecting = false;
        } else {
            self.move_to(offset, cx);
        }
    }

    fn on_context_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let click_offset = self.index_for_mouse_position(event.position);
        if self.selected_range.is_empty() || !self.selected_range.contains(&click_offset) {
            self.move_to(click_offset, cx);
        }
        window.focus(&self.focus_handle, cx);

        let has_selection = !self.selected_range.is_empty() && !self.masked;
        let selected_text = if has_selection {
            Some(self.content[self.selected_range.clone()].to_string())
        } else {
            None
        };
        let has_content = !self.content.is_empty();
        let all_selected = has_content
            && self.selected_range.start == 0
            && self.selected_range.end == self.content.len();

        let can_paste = cx
            .read_from_clipboard()
            .is_some_and(|item| item.text().is_some() || attachment_paste_entries(&item).is_some());

        let params = NativeContextMenuParams {
            has_selection,
            selected_text,
            can_cut: has_selection && !self.read_only,
            can_copy: has_selection,
            can_paste: can_paste && !self.read_only,
            can_select_all: has_content && !all_selected,
            total_text: if self.masked {
                String::new()
            } else {
                self.content.to_string()
            },
        };

        // Only the cheap half runs here. Showing the menu blocks inside AppKit's
        // nested run loop, which drains the main dispatch queue and re-enters
        // GPUI while this handler still holds the `App` borrow — see
        // `native_menu`'s header for the crash that causes. `prepare` captures
        // the event and view now, while they are valid; `show` runs from the
        // spawned task below, whose first poll happens once no borrow is held.
        let Some(prepared) = prepare(params) else {
            // Not on macOS: let the event bubble to GPUI's `context_menu` wrapper.
            return;
        };

        cx.stop_propagation();
        window.prevent_default();

        let this = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                let result = prepared.show();
                let _ = cx.update(|window, cx| {
                    this.update(cx, |this, cx| {
                        this.apply_native_menu_result(result, window, cx)
                    })
                });
            })
            .detach();
    }

    /// Act on the menu entry the user picked. Runs on its own task, so the
    /// entity and the window are re-entered freely here.
    fn apply_native_menu_result(
        &mut self,
        result: NativeContextMenuResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let NativeContextMenuResult::Action(action) = result else {
            return;
        };
        match action {
            NativeContextMenuAction::Cut => self.cut(&Cut, window, cx),
            NativeContextMenuAction::Copy => self.copy(&Copy, window, cx),
            NativeContextMenuAction::Paste => self.paste(&Paste, window, cx),
            NativeContextMenuAction::SelectAll => self.select_all(&SelectAll, window, cx),
            ref action @ (NativeContextMenuAction::LookUp(_)
            | NativeContextMenuAction::SearchGoogle(_)
            | NativeContextMenuAction::Speak(_)
            | NativeContextMenuAction::StopSpeaking) => {
                execute_native_action(action);
            }
        }
    }

    /// The picture card shown above a hovered `[Image N]` chip.
    fn image_hover_card(
        &mut self,
        cx: &mut Context<Self>,
        theme: Theme,
    ) -> Option<gpui::AnyElement> {
        if self.mode != FieldMode::Composer {
            return None;
        }
        let layout = self.last_layout.as_ref()?;
        let mentions = &self.mentions;
        let attachments = self.image_attachments.clone();
        let card = self.image_hover.clone().update(cx, |hover, _| {
            hover.card(
                &attachments,
                |number| {
                    let mention = mentions.iter().find(|m| m.image_number() == Some(number))?;
                    crate::markdown::render::range_rects(layout, &mention.range, 3.0, 1.0)
                        .first()
                        .copied()
                },
                theme,
            )
        })?;
        Some(gpui::deferred(card).with_priority(100).into_any_element())
    }

    /// The text card shown above a hovered pasted-text or file chip.
    fn text_hover_card(
        &mut self,
        cx: &mut Context<Self>,
        theme: Theme,
    ) -> Option<gpui::AnyElement> {
        if self.mode != FieldMode::Composer {
            return None;
        }
        let layout = self.last_layout.as_ref()?;
        let mentions = &self.mentions;
        let state = self.text_hover.clone();
        let card = crate::common::text_hover::open_card(
            &state,
            |path| {
                let mention = mentions.iter().find(|m| m.path == path)?;
                crate::markdown::render::range_rects(layout, &mention.range, 3.0, 1.0)
                    .first()
                    .copied()
            },
            theme,
            cx,
        )?;
        Some(gpui::deferred(card).with_priority(100).into_any_element())
    }

    /// The mention chip under `position`, and whether the point is on its
    /// leading icon cell (the close button shown on hover).
    pub(crate) fn mention_chip_at(
        &self,
        position: gpui::Point<gpui::Pixels>,
    ) -> Option<(usize, bool)> {
        if self.mode != FieldMode::Composer {
            return None;
        }
        let layout = self.last_layout.as_ref()?;
        for (index, mention) in self.mentions.iter().enumerate() {
            if mention.range.end > self.content.len() {
                continue;
            }
            let (rects, cell) = element::mention_chip_rects(layout, &mention.range);
            if rects.iter().any(|rect| rect.contains(&position)) {
                return Some((index, cell.is_some_and(|c| c.contains(&position))));
            }
        }
        None
    }

    /// Escape collapses a selection to its caret without claiming the key —
    /// no stop_propagation — so a parent still answers Escape as usual (the
    /// address bar reverts its URL, the floating card cancels).
    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape"
            && !self.selected_range.is_empty()
            && self.marked_range.is_none()
        {
            self.move_to(self.cursor_offset(), cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.is_selecting = false;
        self.selected_word_range = None;
        if self.focus_click_select_all {
            self.focus_click_select_all = false;
            self.select_all_text(cx);
            self.focus_click_selected_all = true;
        }
        if self.drag_move_active {
            self.drag_move_active = false;
            self.drag_move_target = None;
            if let Some((range, _)) = self.pending_drag_move.take() {
                self.finish_drag_move(range, cx);
            }
        } else if let Some((_, origin)) = self.pending_drag_move.take() {
            // Released in place: a plain click inside the selection places the
            // caret, it did not want to drag.
            self.move_to(self.index_for_mouse_position(origin), cx);
        }
        #[cfg(target_os = "linux")]
        if !self.selected_range.is_empty() {
            // Publish the selection to the primary selection buffer, so a
            // middle-click paste elsewhere offers what this field shows.
            cx.write_to_primary(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    /// Move the selected text to where the drag ended: delete it from its
    /// source and reinsert it at the drop offset, caret after the inserted
    /// text. A drop inside the source range is a no-op caret placement.
    fn finish_drag_move(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let Some(target) = self.drag_move_target.take() else {
            return;
        };
        if target >= range.start && target <= range.end {
            self.move_to(target, cx);
            return;
        }
        let to = if target > range.end {
            target - (range.end - range.start)
        } else {
            target
        };
        let text = self.content[range.clone()].to_string();
        if !self.content.is_char_boundary(to) {
            self.move_to(range.start, cx);
            return;
        }
        self.replace_range(range, "", cx);
        self.replace_range(to..to, &text, cx);
    }

    pub(crate) fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), cx);
            // Growing a real drag-selection turns the focusing click into a
            // range selection; releasing must keep it.
            if !self.selected_range.is_empty() {
                self.focus_click_select_all = false;
            }
            return;
        }
        if let Some((_, origin)) = self.pending_drag_move {
            // A pressed drag inside the selection becomes a move once the
            // pointer leaves a small threshold; before that it could still be
            // a plain click placing the caret.
            let moved = (event.position - origin).magnitude() > 4.;
            if moved && !self.drag_move_active {
                self.drag_move_active = true;
            }
            if self.drag_move_active {
                self.drag_move_target = Some(self.index_for_mouse_position(event.position));
                cx.notify();
            }
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.vertical_navigation = None;
        self.pause_blink_cursor(cx);
        cx.notify();
    }

    pub(crate) fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let Some(layout) = self.last_layout.as_ref() else {
            return 0;
        };
        layout
            .index_for_position(position)
            .unwrap_or_else(|index| index)
            .min(self.content.len())
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.vertical_navigation = None;
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        if let Some(word_range) = self.selected_word_range.as_ref() {
            self.selected_range.start = self.selected_range.start.min(word_range.start);
            self.selected_range.end = self.selected_range.end.max(word_range.end);
        }
        self.pause_blink_cursor(cx);
        cx.notify();
    }

    pub(crate) fn offset_to_utf16(&self, offset: usize) -> usize {
        boundaries::offset_to_utf16(&self.content, offset)
    }

    pub(crate) fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        boundaries::range_to_utf16(&self.content, range)
    }

    pub(crate) fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        boundaries::range_from_utf16(&self.content, range)
    }

    pub(crate) fn range_from_relative_utf16(
        &self,
        base: usize,
        range: &Range<usize>,
    ) -> Range<usize> {
        boundaries::range_from_relative_utf16(&self.content, base, range)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        previous_grapheme_boundary(&self.content, offset)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        next_grapheme_boundary(&self.content, offset)
    }
}

impl EventEmitter<ComposerEvent> for ComposerInput {}
impl EventEmitter<ComposerAttachmentPaste> for ComposerInput {}
impl EventEmitter<ComposerImagesRemoved> for ComposerInput {}
impl EventEmitter<ComposerImagePreview> for ComposerInput {}
impl EventEmitter<ComposerLargePaste> for ComposerInput {}

impl Render for ComposerInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        self.rendered_focused = self.focus_handle.is_focused(window);
        let image_hover_card = self.image_hover_card(cx, theme);
        let text_hover_card = self.text_hover_card(cx, theme);
        let input = cx.entity();
        let context_menu_input = input.clone();
        let scroll_handle = self.scroll_handle.clone();
        let padding_x = self.padding_x;
        let scrollbar = (self.mode == FieldMode::Composer)
            .then(|| scrollbar::vertical(&self.scroll_handle, &self.scrollbar_state));
        let field = div()
            .key_context("ComposerInput")
            .id("composer-field")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::move_to_document_start))
            .on_action(cx.listener(Self::move_to_document_end))
            .on_action(cx.listener(Self::select_to_document_start))
            .on_action(cx.listener(Self::select_to_document_end))
            .on_action(cx.listener(Self::move_to_previous_word))
            .on_action(cx.listener(Self::move_to_next_word))
            .on_action(cx.listener(Self::select_to_start))
            .on_action(cx.listener(Self::select_to_end))
            .on_action(cx.listener(Self::select_to_previous_word))
            .on_action(cx.listener(Self::select_to_next_word))
            .on_action(cx.listener(Self::delete_to_start))
            .on_action(cx.listener(Self::delete_to_end))
            .on_action(cx.listener(Self::delete_to_previous_word))
            .on_action(cx.listener(Self::delete_to_next_word))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::submit_steer))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_context_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_key_down(cx.listener(Self::on_key_down));
        // Linux primary-selection paste: read_from_primary only exists on the
        // Linux platform, so the listener is attached there alone.
        #[cfg(target_os = "linux")]
        let field =
            field.on_mouse_down(MouseButton::Middle, cx.listener(Self::on_middle_mouse_down));
        let field = field
            .w_full()
            .text_color(theme.text)
            // A composer owns its own metrics; a code editor inherits the
            // caller's, so a gutter beside it can rely on the same line height.
            .when(self.mode == FieldMode::Composer, |field| {
                field
                    .min_h(px(24.0))
                    .max_h(self.composer_max_height)
                    .overflow_y_scroll()
                    .track_scroll(&scroll_handle)
                    .px(padding_x)
                    .line_height(px(22.0))
                    .text_size(px(13.5))
                    // Explicitly allow text to wrap at the container width.
                    // Without this the inherited text style is Nowrap and
                    // long lines paint past the right edge of the composer.
                    .whitespace_normal()
            })
            // A search-mode field is visually one line: the text never wraps,
            // and the overlong remainder slides horizontally under this
            // clipped viewport to follow the caret — no scrollbar.
            .when(self.mode == FieldMode::Search, |field| {
                field.whitespace_nowrap().overflow_hidden()
            })
            .child(InputElement { input });

        context_menu(
            div()
                .w_full()
                .child(field)
                .children(scrollbar)
                .children(image_hover_card)
                .children(text_hover_card),
            "composer-context-menu",
            &self.context_menu,
            move |cx| {
                let (has_selection, has_content, all_selected) = {
                    let input = context_menu_input.read(cx);
                    let has_selection = !input.selected_range.is_empty();
                    let has_content = !input.content.is_empty();
                    let all_selected = has_content
                        && input.selected_range.start == 0
                        && input.selected_range.end == input.content.len();
                    (has_selection, has_content, all_selected)
                };
                // Paste is available for text or for image/file payloads the
                // composer stages as attachment chips (e.g. screenshots carry
                // no text representation, so a text-only check would disable
                // the item even though paste would work).
                let can_paste = cx.read_from_clipboard().is_some_and(|item| {
                    item.text().is_some() || attachment_paste_entries(&item).is_some()
                });

                // Call the editing methods directly rather than dispatching the
                // actions: by the time an item runs, focus is still unwinding
                // from the menu card, so a dispatch would have nowhere to land.
                let run = |input: &Entity<ComposerInput>,
                           action: fn(
                    &mut ComposerInput,
                    &mut Window,
                    &mut Context<ComposerInput>,
                )| {
                    let input = input.clone();
                    move |window: &mut Window, cx: &mut App| {
                        let focus = input.read(cx).focus_handle.clone();
                        window.focus(&focus, cx);
                        input.update(cx, |input, cx| action(input, window, cx));
                    }
                };

                vec![
                    MenuItem::new(
                        "Cut",
                        run(&context_menu_input, |input, window, cx| {
                            input.cut(&Cut, window, cx)
                        }),
                    )
                    .disabled(!has_selection),
                    MenuItem::new(
                        "Copy",
                        run(&context_menu_input, |input, window, cx| {
                            input.copy(&Copy, window, cx)
                        }),
                    )
                    .disabled(!has_selection),
                    MenuItem::new(
                        "Paste",
                        run(&context_menu_input, |input, window, cx| {
                            input.paste(&Paste, window, cx)
                        }),
                    )
                    .disabled(!can_paste),
                    MenuItem::Separator,
                    MenuItem::new(
                        "Select All",
                        run(&context_menu_input, |input, window, cx| {
                            input.select_all(&SelectAll, window, cx)
                        }),
                    )
                    .disabled(!has_content || all_selected),
                ]
            },
        )
    }
}

impl Focusable for ComposerInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
