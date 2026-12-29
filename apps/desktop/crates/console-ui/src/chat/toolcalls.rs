//! Grouped tool-call activity for the transcript.
//!
//! This is the GPUI equivalent of the desktop `RunActivity` component: one
//! collapsible run summary, consecutive calls grouped by tool name, and
//! independently expandable arguments/results. Results are always matched by
//! `tool_call_id`, never by their position in the transcript.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use console_core::{ActivityEvent, FileDiff, ToolCall, ToolCallEntry, ToolResult};
use console_shared::tool::argument_path as shared_argument_path;
use console_shared::tool::parse_read_file_output as shared_parse_read_file_output;
use console_shared::tool::result_text as shared_result_text;
use gpui::{
    AnyElement, App, ElementId, FontWeight, IntoElement, ParentElement, RenderOnce, Styled, Window,
    div, prelude::*, px, transparent_black,
};

use crate::chat::markdown_helpers::{assistant_ctx, compact_ctx, render_selectable_markdown};
use crate::chat::{ThinkingBlock, WorkingIndicator};
use crate::markdown::render as markdown_render;
use crate::markdown::render::{
    LinkHandler, MarkdownView, Palette, TranscriptSelection, plain_text,
};
use crate::primitives::{
    IconName, activity_icon_for_call, app_icon, file_icon, file_type_icon, icon, motion,
};
use crate::theme::Theme;
use crate::utils::time::{format_working_elapsed, normalize_unix_timestamp};
use crate::viewer::diff_viewer::{EditorDiff, build_editor_diff_from_parsed, file_diff_block};
// `format_elapsed` was unified into `format_working_elapsed` (C); kept
// re-exported so older imports keep resolving.
pub use crate::utils::time::format_working_elapsed as format_elapsed;

/// Tallest an edit row's diff grows before it scrolls inside the row.
const EDIT_DIFF_MAX_HEIGHT: f32 = 240.0;

/// One recorded file change of a tool call, as the server stored it. The
/// counts and diff text are authoritative; the call's arguments are never
/// re-diffed on the client.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCallChange {
    pub path: String,
    pub parsed_diff: Option<console_core::ParsedDiff>,
    pub turn_index: u32,
    pub additions: u32,
    pub deletions: u32,
}

/// Persistent disclosure state owned by a transcript entity.
#[derive(Clone, Default)]
pub struct ToolCallsState {
    pub expanded_runs: HashSet<String>,
    pub collapsed_runs: HashSet<String>,
    pub show_all_runs: HashSet<String>,
    pub expanded_calls: HashSet<String>,
    /// IDs of thinking blocks the user has expanded inside a run activity.
    /// Thinking is collapsed by default, like the desktop app.
    pub thinking_expanded: HashSet<String>,
    /// Markdown views for run-activity thinking/text events, keyed by event
    /// id. Owned by the transcript so virtualization does not reset a
    /// streaming render when a row remounts.
    pub markdown_views: HashMap<String, Rc<RefCell<MarkdownView>>>,
    /// Recorded file changes keyed by tool call id. One call can change
    /// several files, so each id owns a list of rows.
    pub tool_call_changes: HashMap<String, Vec<ToolCallChange>>,
    /// Parsed server diffs, memoized on the rows they came from.
    pub parsed_diffs: HashMap<String, (Vec<ToolCallChange>, Vec<FileDiff>)>,
    /// Editor diff views for open file tool calls, rebuilt only when the
    /// recorded changes change. Owned here so virtualization does not rebuild
    /// them (and reset their scroll) when a row remounts.
    pub editor_diffs: HashMap<String, (Vec<ToolCallChange>, Vec<EditorDiff>)>,
    /// Call ids whose diff body is being fetched from the server.
    pub loading_diffs: HashSet<String>,
}

impl ToolCallsState {
    pub fn clear(&mut self) {
        self.expanded_runs.clear();
        self.collapsed_runs.clear();
        self.show_all_runs.clear();
        self.expanded_calls.clear();
        self.thinking_expanded.clear();
        self.markdown_views.clear();
        self.tool_call_changes.clear();
        self.parsed_diffs.clear();
        self.editor_diffs.clear();
        self.loading_diffs.clear();
    }
}

/// Actions emitted by the component so the owning transcript can update its
/// entity and trigger a repaint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolCallsAction {
    ToggleRun { run_id: String, expanded: bool },
    ShowAllRun { run_id: String },
    ToggleCall { call_id: String, expanded: bool },
    ToggleThinking { id: String, expanded: bool },
    ViewSubagentInPanel { call_id: String },
}

#[derive(Clone)]
struct ToolGroup {
    name: String,
    entries: Vec<ToolCallEntry>,
}

/// A grouped, collapsible run activity surface.
#[derive(IntoElement)]
pub struct ToolCalls {
    run_id: String,
    events: Vec<ActivityEvent>,
    working: bool,
    started_at: Option<i64>,
    elapsed_seconds: u64,
    /// Session working directory, so absolute tool paths render relative.
    cwd: Option<String>,
    state: Rc<RefCell<ToolCallsState>>,
    /// Shared transcript selection so run-activity text, arguments, and
    /// results join the same selection state as the surrounding messages.
    selection: TranscriptSelection,
    on_action: Option<Rc<dyn Fn(ToolCallsAction, &mut Window, &mut App) + 'static>>,
    link_handler: Option<LinkHandler>,
    /// Visual, HTML, and MCP App cards keyed by the tool call that produced
    /// them, so each card renders at that call's place in the timeline.
    inline_cards: HashMap<String, Vec<AnyElement>>,
}

impl ToolCalls {
    pub fn new(
        run_id: impl Into<String>,
        events: Vec<ActivityEvent>,
        working: bool,
        started_at: Option<i64>,
        elapsed_seconds: u64,
        state: Rc<RefCell<ToolCallsState>>,
    ) -> Self {
        Self {
            run_id: run_id.into(),
            events,
            working,
            started_at,
            elapsed_seconds,
            cwd: None,
            state,
            selection: TranscriptSelection::default(),
            on_action: None,
            link_handler: None,
            inline_cards: HashMap::new(),
        }
    }

    pub fn selection(mut self, selection: TranscriptSelection) -> Self {
        self.selection = selection;
        self
    }

    /// The session working directory, for relative path display.
    pub fn cwd(mut self, cwd: Option<String>) -> Self {
        self.cwd = cwd.filter(|cwd| !cwd.is_empty());
        self
    }

    pub fn on_action(
        mut self,
        handler: impl Fn(ToolCallsAction, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_action = Some(Rc::new(handler));
        self
    }

    pub fn link_handler(mut self, handler: Option<LinkHandler>) -> Self {
        self.link_handler = handler;
        self
    }

    pub fn inline_cards(mut self, cards: HashMap<String, Vec<AnyElement>>) -> Self {
        self.inline_cards = cards;
        self
    }

    fn take_cards(cards: &mut HashMap<String, Vec<AnyElement>>, call_id: &str) -> Vec<AnyElement> {
        cards.remove(call_id).unwrap_or_default()
    }

    fn ordered_cards(&self, cards: &mut HashMap<String, Vec<AnyElement>>) -> Vec<AnyElement> {
        let mut children = Vec::new();
        for event in &self.events {
            if let ActivityEvent::ToolCall(entry) = event {
                children.extend(Self::take_cards(cards, &entry.call.id));
            }
        }
        children
    }

    fn groups(entries: &[ToolCallEntry]) -> Vec<ToolGroup> {
        let mut groups: Vec<ToolGroup> = Vec::new();
        for entry in entries {
            if let Some(group) = groups.last_mut()
                && group.name == entry.call.name
            {
                group.entries.push(entry.clone());
                continue;
            }
            groups.push(ToolGroup {
                name: entry.call.name.clone(),
                entries: vec![entry.clone()],
            });
        }
        groups
    }

    fn call_label(call: &ToolCall) -> String {
        call.display_label()
    }

    fn argument_summary(call: &ToolCall) -> Option<String> {
        call.summary.clone().filter(|value| !value.is_empty())
    }

    /// One-line header for a code script: its first call, plus a count.
    fn inner_calls_summary(entry: &ToolCallEntry) -> Option<String> {
        let calls = &entry.result.as_ref()?.calls;
        let first = calls.first()?;
        Some(match calls.len() {
            1 => first.summary.clone(),
            n => format!("{} +{} more", first.summary, n - 1),
        })
    }

    fn inner_calls_text(result: &ToolResult) -> String {
        result
            .calls
            .iter()
            .map(|call| format!("{} {}", if call.is_error { "✗" } else { "›" }, call.summary))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn status_icon(entry: &ToolCallEntry, theme: &Theme) -> (IconName, gpui::Hsla) {
        match entry.result.as_ref() {
            Some(result) if result.is_error.unwrap_or(false) => (IconName::Alert, theme.danger),
            Some(_) => (IconName::CircleCheck, theme.success),
            None => (IconName::LoaderCircle, theme.text_tertiary),
        }
    }

    /// Status glyph for a tool row. The pending loader rides the shared pulse
    /// clock (slow stride — the transcript is expensive to rebuild) so a
    /// running call reads as live, not stuck. Done/error stay static icons.
    fn status_element(icon: IconName, color: gpui::Hsla, pending: bool) -> AnyElement {
        if pending {
            motion::spin_slow(icon, 13.0, color)
        } else {
            app_icon(icon, 13.0, color).into_any_element()
        }
    }

    fn tool_glyph(call: &ToolCall, file_path: Option<&str>, theme: &Theme) -> AnyElement {
        if let Some(path) = file_path.filter(|_| call.is_file_target()) {
            file_type_icon(path, 13.0).into_any_element()
        } else if call.icon.as_deref() == Some("code") {
            file_icon(activity_icon_for_call(call), 13.0).into_any_element()
        } else {
            icon(activity_icon_for_call(call), 13.0, theme.text_tertiary).into_any_element()
        }
    }

    fn hover_chevron_icon(
        group_name: gpui::SharedString,
        glyph: AnyElement,
        open: bool,
        theme: &Theme,
    ) -> AnyElement {
        let chevron = if open {
            IconName::ChevronUp
        } else {
            IconName::ChevronRight
        };
        div()
            .relative()
            .size(px(13.0))
            .flex_none()
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .group_hover(group_name.clone(), |s| s.opacity(0.0))
                    .child(glyph),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(0.0)
                    .group_hover(group_name, |s| s.opacity(1.0))
                    .child(app_icon(chevron, 13.0, theme.text_tertiary)),
            )
            .into_any_element()
    }

    fn group_failed(group: &ToolGroup) -> bool {
        group.entries.iter().any(|entry| {
            entry
                .result
                .as_ref()
                .is_some_and(|result| result.is_error.unwrap_or(false))
        })
    }

    fn group_complete(group: &ToolGroup) -> bool {
        group.entries.iter().all(|entry| entry.result.is_some())
    }

    /// The editor diff views for a file call's recorded changes, built once
    /// per change set and reused while the row stays open.
    fn editor_diffs_for(
        &self,
        call_id: &str,
        changes: &[ToolCallChange],
        diffs: &[FileDiff],
        theme: &Theme,
        cx: &mut App,
    ) -> Vec<EditorDiff> {
        if let Some((cached_changes, cached)) = self.state.borrow().editor_diffs.get(call_id)
            && cached_changes == changes
            && cached.len() == diffs.len()
        {
            return cached.clone();
        }
        let built: Vec<EditorDiff> = diffs
            .iter()
            .map(|file_diff| {
                build_editor_diff_from_parsed(&file_diff.diff, &file_diff.path, theme, cx)
            })
            .collect();
        self.state
            .borrow_mut()
            .editor_diffs
            .insert(call_id.to_string(), (changes.to_vec(), built.clone()));
        built
    }

    /// Parse the server's diff text and use the change row's own counts for the
    /// badge. Rows without diff text still carry the authoritative counts; the
    /// transcript fetches the body when the row is expanded.
    fn diffs_for_changes(&self, call_id: &str, changes: &[ToolCallChange]) -> Vec<FileDiff> {
        if changes.is_empty() {
            return Vec::new();
        }
        let state = self.state.borrow();
        if let Some((cached_changes, cached)) = state.parsed_diffs.get(call_id)
            && cached_changes == changes
        {
            return cached.clone();
        }
        drop(state);

        let diffs: Vec<FileDiff> = changes
            .iter()
            .map(|change| {
                let mut diff = match &change.parsed_diff {
                    Some(parsed) => console_core::utils::diff_result_from_proto(parsed),
                    None => Default::default(),
                };
                diff.added = change.additions as usize;
                diff.removed = change.deletions as usize;
                FileDiff::new(change.path.clone(), diff)
            })
            .collect();
        self.state
            .borrow_mut()
            .parsed_diffs
            .insert(call_id.to_string(), (changes.to_vec(), diffs.clone()));
        diffs
    }

    fn call_row(
        &self,
        entry: ToolCallEntry,
        theme: Theme,
        first: bool,
        on_action: Option<Rc<dyn Fn(ToolCallsAction, &mut Window, &mut App) + 'static>>,
        _window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let call_id = entry.call.id.clone();
        let open = self.state.borrow().expanded_calls.contains(&call_id);
        let label = Self::call_label(&entry.call);
        let summary = Self::inner_calls_summary(&entry)
            .or_else(|| Self::argument_summary(&entry.call))
            .filter(|s| s != &label);
        let (status_icon, status_color) = Self::status_icon(&entry, &theme);
        let call_id_for_action = call_id.clone();
        let is_edit = entry.call.is_edit();
        let is_write = entry.call.is_write();
        // The change row is authoritative for the path and counts; arguments
        // are only a label source for calls with no recorded change.
        let changes = self
            .state
            .borrow()
            .tool_call_changes
            .get(&call_id)
            .cloned()
            .unwrap_or_default();
        let file_path = changes
            .first()
            .map(|change| change.path.clone())
            .or_else(|| shared_argument_path(&entry.call.arguments).map(str::to_owned));
        // A whole-file write records one change per written file, so this is a
        // per-file list — rendering only the first would misreport a batch.
        let diffs: Vec<FileDiff> = if is_edit || is_write {
            self.diffs_for_changes(&call_id, &changes)
        } else {
            Vec::new()
        };
        let has_diff = !diffs.is_empty();
        let inner_calls_present = entry.result.as_ref().is_some_and(|r| !r.calls.is_empty());
        let total_added: usize = diffs.iter().map(|d| d.diff.added).sum();
        let total_removed: usize = diffs.iter().map(|d| d.diff.removed).sum();
        let header_action = on_action.clone();
        let hover_group: gpui::SharedString = format!("tool-call-hover-{call_id}").into();
        let glyph = Self::tool_glyph(&entry.call, file_path.as_deref(), &theme);
        let mut row = div()
            .id(ElementId::Name(format!("tool-call-{call_id}").into()))
            .w_full()
            .flex()
            .flex_col()
            .when(!first, |element| {
                element.border_t_1().border_color(transparent_black())
            })
            .child(
                div()
                    .group(hover_group.clone())
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(2.0))
                    .py(px(5.0))
                    .cursor_pointer()
                    .id(ElementId::Name(
                        format!("tool-call-header-{call_id}").into(),
                    ))
                    .on_click(move |_, window, cx| {
                        if let Some(on_action) = &header_action {
                            on_action(
                                ToolCallsAction::ToggleCall {
                                    call_id: call_id_for_action.clone(),
                                    expanded: !open,
                                },
                                window,
                                cx,
                            );
                        }
                    })
                    .child(Self::hover_chevron_icon(hover_group, glyph, open, &theme))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_secondary)
                            .child(label),
                    )
                    .when_some(summary, |element, summary| {
                        element.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(markdown_render::MONO_FAMILY)
                                .text_size(px(11.5))
                                .text_color(theme.text_tertiary)
                                .child(summary),
                        )
                    })
                    .when(has_diff, |element| {
                        element.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(
                                    div()
                                        .text_color(theme.success)
                                        .child(format!("+{}", total_added)),
                                )
                                .child(
                                    div()
                                        .text_color(theme.danger)
                                        .child(format!("-{}", total_removed)),
                                ),
                        )
                    })
                    .when(entry.call.name == "subagent", |element| {
                        let on_action = on_action.clone();
                        let call_id = call_id.clone();
                        element.child(
                            div()
                                .id(format!("view-subagent-btn-{}", call_id))
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(theme.overlay)
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.overlay_strong))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    if let Some(on_action) = &on_action {
                                        on_action(
                                            ToolCallsAction::ViewSubagentInPanel {
                                                call_id: call_id.clone(),
                                            },
                                            window,
                                            cx,
                                        );
                                    }
                                })
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.accent)
                                        .child("View in Panel →"),
                                ),
                        )
                    })
                    .child(
                        div()
                            .ml_auto()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(Self::status_element(
                                status_icon,
                                status_color,
                                entry.result.is_none(),
                            )),
                    ),
            );

        if open {
            let editor_diffs = if has_diff {
                self.editor_diffs_for(&call_id, &changes, &diffs, &theme, cx)
            } else {
                Vec::new()
            };
            row = row.child(
                div()
                    .ml(px(8.0))
                    .pl(px(10.0))
                    .my(px(2.0))
                    .pb(px(6.0))
                    .border_l_2()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(diffs.iter().zip(editor_diffs).map(|(file_diff, editor)| {
                        file_diff_block(
                            &file_diff.path,
                            file_diff.diff.added,
                            file_diff.diff.removed,
                            editor,
                            EDIT_DIFF_MAX_HEIGHT,
                            &theme,
                        )
                    }))
                    .when(!has_diff && !inner_calls_present, |element| {
                        let arguments = if entry.call.arguments_message_id.is_some() {
                            "Loading…".to_owned()
                        } else {
                            serde_json::to_string_pretty(&entry.call.arguments)
                                .unwrap_or_else(|_| entry.call.arguments.to_string())
                        };
                        element.child(self.section(&call_id, "Arguments", arguments, theme))
                    })
                    .when_some(entry.result, |element, result| {
                        let raw = if result.omitted_size > 0 && result.content.is_null() {
                            let placeholder = if result.result_message_id.is_some() {
                                "Loading…".to_owned()
                            } else {
                                format!("Result omitted ({} bytes)", result.omitted_size)
                            };
                            return element.child(self.section(
                                &call_id,
                                "Result",
                                placeholder,
                                theme,
                            ));
                        } else {
                            shared_result_text(&result.content)
                        };
                        if !result.calls.is_empty() {
                            element
                                .child(self.section(
                                    &format!("{call_id}:calls"),
                                    "Calls",
                                    Self::inner_calls_text(&result),
                                    theme.clone(),
                                ))
                                .child(self.section(&call_id, "Output", raw, theme))
                        } else if entry.call.is_read() {
                            element.child(self.read_file_section(
                                &call_id,
                                raw,
                                file_path.as_deref(),
                                theme,
                            ))
                        } else if entry.call.is_subagent() {
                            element.child(self.subagent_result_section(&call_id, raw, theme))
                        } else {
                            element.child(self.section(&call_id, "Result", raw, theme))
                        }
                    }),
            );
        }
        row.into_any_element()
    }

    fn group_row(
        &self,
        group: ToolGroup,
        theme: Theme,
        on_action: Option<Rc<dyn Fn(ToolCallsAction, &mut Window, &mut App) + 'static>>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let group_key = format!("group:{}", group.entries[0].call.id);
        let open = self.state.borrow().expanded_calls.contains(&group_key);
        let failed = Self::group_failed(&group);
        let complete = Self::group_complete(&group);
        let label = Self::call_label(&group.entries[0].call);
        let action_id = group_key.clone();
        let header_action = on_action.clone();
        let status = if failed {
            (IconName::Alert, theme.danger)
        } else if complete {
            (IconName::CircleCheck, theme.success)
        } else {
            (IconName::LoaderCircle, theme.text_tertiary)
        };
        let hover_group: gpui::SharedString = format!("tool-group-hover-{group_key}").into();
        let glyph = Self::tool_glyph(&group.entries[0].call, None, &theme);
        let mut row = div()
            .id(ElementId::Name(format!("tool-group-{group_key}").into()))
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .group(hover_group.clone())
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(2.0))
                    .py(px(5.0))
                    .cursor_pointer()
                    .id(ElementId::Name(
                        format!("tool-group-header-{group_key}").into(),
                    ))
                    .on_click(move |_, window, cx| {
                        if let Some(on_action) = &header_action {
                            on_action(
                                ToolCallsAction::ToggleCall {
                                    call_id: action_id.clone(),
                                    expanded: !open,
                                },
                                window,
                                cx,
                            );
                        }
                    })
                    .child(Self::hover_chevron_icon(hover_group, glyph, open, &theme))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_secondary)
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.text_tertiary)
                            .child(format!("· {} calls", group.entries.len())),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(Self::status_element(
                                status.0,
                                status.1,
                                !complete && !failed,
                            )),
                    ),
            );

        if open {
            row = row.child(div().pl(px(10.0)).children(
                group.entries.into_iter().enumerate().map(|(index, entry)| {
                    self.call_row(entry, theme, index == 0, on_action.clone(), window, cx)
                }),
            ));
        }
        row.into_any_element()
    }

    fn thinking_row(&self, id: &str, text: &str, _theme: Theme, is_streaming: bool) -> AnyElement {
        let open = self.state.borrow().thinking_expanded.contains(id);
        let view = self.markdown_view_for(id);
        let on_action = self.on_action.clone();
        let link_handler = self.link_handler.clone();
        let id = id.to_owned();
        div()
            .py(px(6.0))
            .child(
                ThinkingBlock::new(id.clone(), text.to_owned(), !open)
                    .markdown_view(view)
                    .selection(self.selection.clone())
                    .streaming(is_streaming)
                    .link_handler(link_handler)
                    .on_toggle(move |expanded, window, cx| {
                        if let Some(on_action) = &on_action {
                            on_action(
                                ToolCallsAction::ToggleThinking {
                                    id: id.clone(),
                                    expanded,
                                },
                                window,
                                cx,
                            );
                        }
                    }),
            )
            .into_any_element()
    }

    fn text_row(&self, id: &str, text: &str, theme: Theme, is_streaming: bool) -> AnyElement {
        let view = self.markdown_view_for(id);
        let palette = Palette::from_theme(&theme);
        let ctx = assistant_ctx(
            id.to_owned(),
            &palette,
            self.selection.clone(),
            self.link_handler.clone(),
            self.cwd.clone(),
        );
        div()
            .py(px(6.0))
            .child(render_selectable_markdown(
                text,
                Some(&view),
                &ctx,
                is_streaming,
            ))
            .into_any_element()
    }

    fn markdown_view_for(&self, id: &str) -> Rc<RefCell<MarkdownView>> {
        self.state
            .borrow_mut()
            .markdown_views
            .entry(id.to_owned())
            .or_insert_with(|| Rc::new(RefCell::new(MarkdownView::new())))
            .clone()
    }

    /// Build the expanded timeline: thinking/text events render individually,
    /// and consecutive tool calls of the same name collapse into one group.
    fn timeline_children(
        &self,
        cards: &mut HashMap<String, Vec<AnyElement>>,
        theme: Theme,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let is_streaming = self.working;
        let mut children: Vec<AnyElement> = Vec::new();
        let mut pending: Vec<ToolCallEntry> = Vec::new();
        for event in &self.events {
            match event {
                ActivityEvent::Thinking { id, text } => {
                    if !pending.is_empty() {
                        children.extend(self.flush_tool_groups(&mut pending, theme, window, cx));
                    }
                    children.push(self.thinking_row(id, text, theme, is_streaming));
                }
                ActivityEvent::Text { id, text } => {
                    if !pending.is_empty() {
                        children.extend(self.flush_tool_groups(&mut pending, theme, window, cx));
                    }
                    children.push(self.text_row(id, text, theme, is_streaming));
                }
                ActivityEvent::ToolCall(entry) => {
                    pending.push((**entry).clone());
                    let cards_for_call = Self::take_cards(cards, &entry.call.id);
                    if !cards_for_call.is_empty() {
                        children.extend(self.flush_tool_groups(&mut pending, theme, window, cx));
                        children.extend(cards_for_call);
                    }
                }
            }
        }
        children.extend(self.flush_tool_groups(&mut pending, theme, window, cx));
        children
    }

    fn flush_tool_groups(
        &self,
        pending: &mut Vec<ToolCallEntry>,
        theme: Theme,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        if pending.is_empty() {
            return Vec::new();
        }
        let groups = Self::groups(pending);
        let children = groups
            .into_iter()
            .map(|group| {
                if group.entries.len() == 1 {
                    self.call_row(
                        group.entries.into_iter().next().unwrap(),
                        theme,
                        true,
                        self.on_action.clone(),
                        window,
                        cx,
                    )
                } else {
                    self.group_row(group, theme, self.on_action.clone(), window, cx)
                }
            })
            .collect::<Vec<_>>();
        pending.clear();
        children
    }
}

impl RenderOnce for ToolCalls {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.events.is_empty() {
            return div().into_any_element();
        }

        let theme = Theme::current(cx);
        let run_id = self.run_id.clone();
        let state = self.state.borrow();
        let expanded = if self.working && !state.collapsed_runs.contains(&run_id) {
            true
        } else {
            state.expanded_runs.contains(&run_id)
        };
        let show_all = state.show_all_runs.contains(&run_id);
        drop(state);
        let action_id = run_id.clone();
        let on_action = self.on_action.clone();
        let elapsed = format_working_elapsed(self.elapsed_seconds);
        let tool_count = self
            .events
            .iter()
            .filter(|event| matches!(event, ActivityEvent::ToolCall(_)))
            .count();
        let tool_count_label = (tool_count > 0).then(|| {
            format!(
                "· {tool_count} {}",
                if tool_count == 1 {
                    "tool call"
                } else {
                    "tool calls"
                }
            )
        });
        let summary = if self.working {
            None
        } else {
            // Tool call errors are already shown per-row with the alert icon.
            // The run-level summary should reflect the run's overall duration,
            // not declare failure just because one tool errored — the agent may
            // have recovered and completed successfully.
            Some(format!("Worked for {elapsed}"))
        };

        let mut header = div()
            .id(ElementId::Name(format!("tool-run-{run_id}").into()))
            .w_full()
            .flex()
            .items_center()
            .gap(px(7.0))
            .px(px(2.0))
            .py(px(5.0))
            .cursor_pointer()
            .rounded(px(6.0))
            .border_1()
            .border_color(transparent_black())
            .on_click(move |_, window, cx| {
                if let Some(on_action) = &on_action {
                    on_action(
                        ToolCallsAction::ToggleRun {
                            run_id: action_id.clone(),
                            expanded: !expanded,
                        },
                        window,
                        cx,
                    );
                }
            });

        if self.working {
            header = header
                .child(WorkingIndicator::new(
                    self.started_at
                        .unwrap_or_else(|| chrono::Utc::now().timestamp()),
                    theme,
                ))
                .when_some(tool_count_label, |element, label| {
                    element.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.text_ghost)
                            .child(label),
                    )
                });
        } else if let Some(summary) = summary {
            header = header
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme.text_tertiary)
                        .child(summary),
                )
                .when_some(tool_count_label, |element, label| {
                    element.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.text_ghost)
                            .child(label),
                    )
                })
                .child(app_icon(
                    if expanded {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronRight
                    },
                    12.0,
                    theme.text_ghost,
                ))
                .child(div().ml_auto());
        } else {
            header = header.child(div().ml_auto());
        }

        let working = self.working;
        let mut cards = std::mem::take(&mut self.inline_cards);
        let mut container = div().w_full();
        if !working {
            container = container.child(header.into_any_element());
        }
        if expanded {
            const VISIBLE_TAIL: usize = 40;
            let mut children = self.timeline_children(&mut cards, theme, window, cx);
            let hidden_count = if !show_all && children.len() > VISIBLE_TAIL {
                let cut = children.len() - VISIBLE_TAIL;
                children.drain(0..cut);
                cut
            } else {
                0
            };
            let show_all_action = self.on_action.clone();
            let show_all_run_id = run_id;
            container = container.child(
                div()
                    .overflow_hidden()
                    .when(hidden_count > 0, |el| {
                        el.child(
                            div()
                                .id(ElementId::Name(
                                    format!("show-all-run-{show_all_run_id}").into(),
                                ))
                                .px(px(2.0))
                                .py(px(4.0))
                                .text_size(px(11.5))
                                .text_color(theme.accent)
                                .cursor_pointer()
                                .on_click(move |_, window, cx| {
                                    if let Some(on_action) = &show_all_action {
                                        on_action(
                                            ToolCallsAction::ShowAllRun {
                                                run_id: show_all_run_id.clone(),
                                            },
                                            window,
                                            cx,
                                        );
                                    }
                                })
                                .child(format!("Show {hidden_count} earlier steps")),
                        )
                    })
                    .children(children),
            );
        }

        let leftover = self.ordered_cards(&mut cards);
        if !leftover.is_empty() {
            container = container.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(leftover),
            );
        }
        container.into_any_element()
    }
}

impl ToolCalls {
    /// The Result block for readFile calls: the file's code, syntax
    /// highlighted through the markdown lexer with aligned line numbers in the gutter.
    fn read_file_section(
        &self,
        call_id: &str,
        raw: String,
        path: Option<&str>,
        theme: Theme,
    ) -> AnyElement {
        let lang_tag = path.and_then(|p| {
            syntax::LanguageRegistry::for_path(std::path::Path::new(p)).map(|l| l.name)
        });
        let Some(lang_tag) = lang_tag else {
            return self
                .section(call_id, "Result", raw, theme)
                .into_any_element();
        };

        let palette = Palette::from_theme(&theme);
        let ctx = crate::chat::markdown_helpers::compact_ctx(
            format!("tool-{call_id}-result"),
            &palette,
            self.selection.clone(),
            None,
            self.cwd.clone(),
        );
        let (line_numbers, code_body) = shared_parse_read_file_output(&raw);

        div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(
                div()
                    .text_size(px(10.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_ghost)
                    .child("Result"),
            )
            .child(
                div()
                    .id(ElementId::Name(
                        format!("tool-output-{call_id}-result").into(),
                    ))
                    .max_h(px(240.0))
                    .overflow_y_scroll()
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .rounded(px(5.0))
                    .bg(theme.inset)
                    .px(px(8.0))
                    .py(px(6.0))
                    .flex()
                    .flex_row()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_none()
                            .text_align(gpui::TextAlign::Right)
                            .text_color(theme.text_ghost)
                            .font_family(markdown_render::MONO_FAMILY)
                            .text_size(px(12.0))
                            .line_height(px(17.0))
                            .child(line_numbers),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(markdown_render::MONO_FAMILY)
                            .text_size(px(12.0))
                            .line_height(px(17.0))
                            .text_color(theme.text_tertiary)
                            .child(markdown_render::highlighted_code(code_body, lang_tag, &ctx)),
                    ),
            )
            .into_any_element()
    }

    /// Renders a subagent result as formatted markdown — the same treatment the
    /// inspector panel's summary block uses — instead of raw monospace text.
    /// A `MarkdownView` is stored in `state.markdown_views` keyed by call id so
    /// the rendered AST survives transcript virtualisation without re-parsing on
    /// every frame.
    fn subagent_result_section(&self, call_id: &str, raw: String, theme: Theme) -> AnyElement {
        let palette = Palette::from_theme(&theme);
        let ctx = compact_ctx(
            format!("tool-{call_id}-subagent-result"),
            &palette,
            self.selection.clone(),
            self.link_handler.clone(),
            self.cwd.clone(),
        );

        // Reuse or create the MarkdownView for this call so streaming repaints
        // don't restart parsing from scratch every frame.
        let md_view = {
            let mut state = self.state.borrow_mut();
            state
                .markdown_views
                .entry(format!("subagent-result-{call_id}"))
                .or_insert_with(|| Rc::new(RefCell::new(MarkdownView::new())))
                .clone()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(
                div()
                    .text_size(px(10.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_ghost)
                    .child("Result"),
            )
            .child(
                div()
                    .id(ElementId::Name(
                        format!("tool-output-{call_id}-subagent-result").into(),
                    ))
                    .max_h(px(320.0))
                    .overflow_y_scroll()
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .rounded(px(5.0))
                    .bg(theme.inset)
                    .px(px(8.0))
                    .py(px(6.0))
                    .child(render_selectable_markdown(
                        &raw,
                        Some(&md_view),
                        &ctx,
                        false,
                    )),
            )
            .into_any_element()
    }

    /// A labelled, scrollable, selectable block of tool output (arguments or
    /// results). The `call_id` namespaces the selection row so each call's
    /// Arguments/Result get distinct registry keys instead of colliding with
    /// every other call's Arguments/Result in the same frame.
    fn section(
        &self,
        call_id: &str,
        label: &'static str,
        content: String,
        theme: Theme,
    ) -> impl IntoElement {
        let row = format!("tool-{call_id}-{label}");
        let palette = Palette::from_theme(&theme);
        let ctx = crate::chat::markdown_helpers::compact_ctx(
            row,
            &palette,
            self.selection.clone(),
            None,
            self.cwd.clone(),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(
                div()
                    .text_size(px(10.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_ghost)
                    .child(label),
            )
            .child(
                div()
                    .id(ElementId::Name(
                        format!("tool-output-{call_id}-{label}").into(),
                    ))
                    .max_h(px(160.0))
                    .overflow_y_scroll()
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .rounded(px(5.0))
                    .bg(theme.inset)
                    .px(px(8.0))
                    .py(px(6.0))
                    .font_family(markdown_render::MONO_FAMILY)
                    .text_size(px(12.0))
                    .line_height(px(17.0))
                    .text_color(theme.text_tertiary)
                    .child(plain_text(
                        content,
                        markdown_render::MONO_FAMILY,
                        FontWeight::NORMAL,
                        theme.text_tertiary,
                        &ctx,
                    )),
            )
    }
}

pub fn elapsed_seconds(started_at: Option<i64>, ended_at: Option<i64>) -> u64 {
    let Some(started_at) = started_at.and_then(normalize_unix_timestamp) else {
        return 0;
    };
    let Some(ended_at) = ended_at.and_then(normalize_unix_timestamp) else {
        return 0;
    };
    ended_at.saturating_sub(started_at) as u64
}
