//! Ported from GPUI `console-ui/src/chat/toolcalls.rs`: grouped tool-call
//! activity for the transcript — one collapsible run summary, consecutive
//! calls grouped by tool name, and independently expandable
//! arguments/results. Results are always matched by `tool_call_id`, never by
//! their position in the transcript.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use console_core::{ActivityEvent, ToolCall, ToolCallEntry, ToolResult};
use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

use crate::icons::{IconName, app_icon};

use super::markdown_helpers::{render_compact_markdown, render_markdown_text};
use super::thinking_block::ThinkingBlock;
use super::working_indicator::WorkingIndicator;
use super::{
    ACCENT, BORDER, DANGER, FONT_MONO, OVERLAY, OVERLAY_STRONG, SUCCESS, SURFACE, TEXT, TEXT_GHOST,
    TEXT_SECONDARY, TEXT_TERTIARY, base_name, file_type_icon, format_working_elapsed,
    normalize_unix_timestamp,
};

/// Tallest an edit row's diff grows before it clips. The GPUI version scrolls
/// inside the row; compose has no nested viewport here, so it just clips.
const EDIT_DIFF_MAX_HEIGHT: f32 = 240.0;

/// Recover a result's display body from its content payload, which may be a
/// plain string, a nested envelope, or a list of content parts.
fn result_display_text(content: &serde_json::Value) -> String {
    let mut content = content;
    while let Some(inner) = content.as_object().and_then(|object| object.get("content")) {
        content = inner;
    }
    if let Some(text) = content.as_str() {
        text.to_owned()
    } else if let Some(text) = content
        .as_object()
        .and_then(|object| object.get("text"))
        .and_then(serde_json::Value::as_str)
    {
        text.to_owned()
    } else if let Some(items) = content.as_array() {
        items
            .iter()
            .filter_map(|item| {
                item.as_str().map(str::to_owned).or_else(|| {
                    item.as_object()
                        .and_then(|object| object.get("text"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                })
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        serde_json::to_string_pretty(content).unwrap_or_else(|_| content.to_string())
    }
}

/// One recorded file change of a tool call, as the server stored it. The
/// counts and diff text are authoritative; the call's arguments are never
/// re-diffed on the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCallChange {
    pub path: String,
    pub turn_index: u32,
    pub additions: u32,
    pub deletions: u32,
    pub diff_text: Option<String>,
}

/// Persistent disclosure state owned by the transcript.
#[derive(Clone, Default)]
pub struct ToolCallsState {
    pub expanded_runs: HashSet<String>,
    pub collapsed_runs: HashSet<String>,
    pub show_all_runs: HashSet<String>,
    pub expanded_calls: HashSet<String>,
    /// IDs of thinking blocks the user has expanded inside a run activity.
    pub thinking_expanded: HashSet<String>,
    /// Recorded file changes keyed by tool call id. One call can change
    /// several files, so each id owns a list of rows.
    pub tool_call_changes: HashMap<String, Vec<ToolCallChange>>,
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
        self.tool_call_changes.clear();
        self.loading_diffs.clear();
    }
}

/// Actions emitted by the component so the owning transcript can update its
/// state and trigger a repaint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolCallsAction {
    ToggleRun { run_id: String, expanded: bool },
    ShowAllRun { run_id: String },
    ToggleCall { call_id: String, expanded: bool },
    ToggleThinking { id: String, expanded: bool },
    ViewSubagentInPanel { call_id: String },
}

/// Handler receiving [`ToolCallsAction`]s. The GPUI version passes
/// `&mut Window, &mut App`; compose handlers are plain closures.
pub type OnToolCallsAction = Rc<dyn Fn(ToolCallsAction)>;

#[derive(Clone)]
struct ToolGroup {
    name: String,
    entries: Vec<ToolCallEntry>,
}

/// A grouped, collapsible run activity surface.
pub struct ToolCalls {
    run_id: String,
    events: Vec<ActivityEvent>,
    working: bool,
    started_at: Option<i64>,
    elapsed_seconds: u64,
    /// Session working directory, so absolute tool paths render relative.
    cwd: Option<String>,
    state: Rc<RefCell<ToolCallsState>>,
    on_action: Option<OnToolCallsAction>,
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
            on_action: None,
        }
    }

    /// The session working directory, for relative path display.
    pub fn cwd(mut self, cwd: Option<String>) -> Self {
        self.cwd = cwd.filter(|cwd| !cwd.is_empty());
        self
    }

    pub fn on_action(mut self, handler: impl Fn(ToolCallsAction) + 'static) -> Self {
        self.on_action = Some(Rc::new(handler));
        self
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

    fn status_icon(entry: &ToolCallEntry) -> (IconName, &'static str) {
        match entry.result.as_ref() {
            Some(result) if result.is_error.unwrap_or(false) => (IconName::Alert, DANGER),
            Some(_) => (IconName::CircleCheck, SUCCESS),
            None => (IconName::LoaderCircle, TEXT_TERTIARY),
        }
    }

    fn tool_glyph(call: &ToolCall, file_path: Option<&str>) -> View {
        if let Some(path) = file_path.filter(|_| call.is_file_target()) {
            file_type_icon(path, 13.)
        } else {
            app_icon(IconName::Terminal, 13.)
        }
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

    fn call_row(
        &self,
        entry: ToolCallEntry,
        first: bool,
        on_action: Option<OnToolCallsAction>,
    ) -> View {
        let call_id = entry.call.id.clone();
        let open = self.state.borrow().expanded_calls.contains(&call_id);
        let label = entry.call.display_label();
        let summary = Self::inner_calls_summary(&entry)
            .or_else(|| Self::argument_summary(&entry.call))
            .filter(|summary| summary != &label);
        let (status_icon, status_color) = Self::status_icon(&entry);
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
        let file_path = changes.first().map(|change| change.path.clone());
        // The GPUI version renders the editor diff views here; without the
        // shared diff parser this build only counts the recorded changes.
        let has_diff = (is_edit || is_write) && !changes.is_empty();
        let total_added: u32 = changes.iter().map(|change| change.additions).sum();
        let total_removed: u32 = changes.iter().map(|change| change.deletions).sum();
        let inner_calls_present = entry.result.as_ref().is_some_and(|r| !r.calls.is_empty());
        let header_action = on_action.clone();
        let glyph = Self::tool_glyph(&entry.call, file_path.as_deref());
        let open_chevron = app_icon(
            if open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            },
            13.,
        );

        let mut header = row()
            .id(format!("tool-call-header-{call_id}"))
            .gap(8.)
            .px(2.)
            .py(5.)
            .hover(|style| style.bg(token(OVERLAY)))
            .on_click(move || {
                if let Some(on_action) = &header_action {
                    on_action(ToolCallsAction::ToggleCall {
                        call_id: call_id_for_action.clone(),
                        expanded: !open,
                    });
                }
            })
            .child(
                row()
                    .w(13.)
                    .shrink_0()
                    .items_center()
                    .justify_center()
                    .child(if open { open_chevron } else { glyph }),
            )
            .child(
                text(label)
                    .min_w(0.)
                    .truncate()
                    .text_size(12.)
                    .font_weight(500)
                    .text_color(token(TEXT_SECONDARY)),
            );

        if let Some(summary) = summary {
            header = header.child(
                text(summary)
                    .min_w(0.)
                    .truncate()
                    .font_family(FONT_MONO)
                    .text_size(11.5)
                    .text_color(token(TEXT_TERTIARY)),
            );
        }
        if has_diff {
            header = header.child(
                row()
                    .gap(4.)
                    .text_size(10.)
                    .font_weight(600)
                    .child(text(format!("+{total_added}")).text_color(token(SUCCESS)))
                    .child(text(format!("-{total_removed}")).text_color(token(DANGER))),
            );
        }
        if entry.call.name == "subagent" {
            let on_action = on_action.clone();
            let call_id = call_id.clone();
            header = header.child(
                row()
                    .id(format!("view-subagent-btn-{call_id}"))
                    .gap(4.)
                    .px(6.)
                    .py(2.)
                    .rounded(4.)
                    .bg(token(OVERLAY))
                    .hover(|style| style.bg(token(OVERLAY_STRONG)))
                    .on_click(move || {
                        if let Some(on_action) = &on_action {
                            on_action(ToolCallsAction::ViewSubagentInPanel {
                                call_id: call_id.clone(),
                            });
                        }
                    })
                    .child(
                        text("View in Panel →")
                            .text_size(10.5)
                            .font_weight(500)
                            .text_color(token(ACCENT)),
                    ),
            );
        }
        header = header.child(
            row()
                .ml_auto()
                .shrink_0()
                .gap(6.)
                .child(app_icon(status_icon, 13.).text_color(token(status_color))),
        );

        let mut row_view = column()
            .id(format!("tool-call-{call_id}"))
            .w_full()
            .child(header);
        let _ = first;

        if open {
            let mut body = column()
                .grow()
                .min_w(0.)
                .pl(10.)
                .pb(6.)
                .gap(6.);
            if has_diff {
                for change in &changes {
                    body = body.child(
                        column()
                            .w_full()
                            .min_w(0.)
                            .gap(3.)
                            .child(
                                row()
                                    .gap(6.)
                                    .child(file_type_icon(&change.path, 12.))
                                    .child(
                                        text(base_name(&change.path))
                                            .min_w(0.)
                                            .truncate()
                                            .text_size(11.)
                                            .text_color(token(TEXT_SECONDARY)),
                                    )
                                    .child(
                                        text(format!(
                                            "+{} -{}",
                                            change.additions, change.deletions
                                        ))
                                        .text_size(10.)
                                        .font_weight(600),
                                    ),
                            )
                            .child(self.diff_text_block(&call_id, change)),
                    );
                }
            }
            if !has_diff && !inner_calls_present {
                let arguments = serde_json::to_string_pretty(&entry.call.arguments)
                    .unwrap_or_else(|_| entry.call.arguments.to_string());
                body = body.child(self.section(&call_id, "Arguments", arguments));
            }
            if let Some(result) = entry.result {
                let raw = if result.omitted_size > 0 && result.content.is_null() {
                    if result.result_message_id.is_some() {
                        "Loading…".to_owned()
                    } else {
                        format!("Result omitted ({} bytes)", result.omitted_size)
                    }
                } else {
                    result_display_text(&result.content)
                };
                if !result.calls.is_empty() {
                    body = body
                        .child(self.section(
                            &format!("{call_id}:calls"),
                            "Calls",
                            Self::inner_calls_text(&result),
                        ))
                        .child(self.section(&call_id, "Output", raw));
                } else if entry.call.is_subagent() {
                    body = body.child(self.subagent_result_section(&call_id, raw));
                } else if entry.call.is_read() {
                    body = body.child(self.read_file_section(&call_id, raw));
                } else {
                    body = body.child(self.section(&call_id, "Result", raw));
                }
            }
            row_view = row_view.child(
                row()
                    .w_full()
                    .ml(8.)
                    .my(2.)
                    .child(div().w(2.).shrink_0().bg(token(BORDER)))
                    .child(body),
            );
        }
        row_view
    }

    /// The recorded diff body of one change, clipped to [`EDIT_DIFF_MAX_HEIGHT`].
    fn diff_text_block(&self, call_id: &str, change: &ToolCallChange) -> View {
        let loading = self.state.borrow().loading_diffs.contains(call_id);
        let diff_body = if loading && change.diff_text.is_none() {
            "Loading…".to_owned()
        } else {
            change.diff_text.clone().unwrap_or_default()
        };
        div()
            .id(format!("tool-diff-{call_id}-{}", change.path))
            .w_full()
            .min_w(0.)
            .max_h(EDIT_DIFF_MAX_HEIGHT)
            .overflow_hidden()
            .rounded(5.)
            .bg(token(SURFACE))
            .px(8.)
            .py(6.)
            .font_family(FONT_MONO)
            .text_size(11.)
            .line_height(16.)
            .text_color(token(TEXT_SECONDARY))
            .child(text(diff_body).text_wrap(false))
    }

    fn group_row(&self, group: ToolGroup, on_action: Option<OnToolCallsAction>) -> View {
        let group_key = format!("group:{}", group.entries[0].call.id);
        let open = self.state.borrow().expanded_calls.contains(&group_key);
        let failed = Self::group_failed(&group);
        let complete = Self::group_complete(&group);
        let label = group.entries[0].call.display_label();
        let action_id = group_key.clone();
        let header_action = on_action.clone();
        let (status_icon, status_color) = if failed {
            (IconName::Alert, DANGER)
        } else if complete {
            (IconName::CircleCheck, SUCCESS)
        } else {
            (IconName::LoaderCircle, TEXT_TERTIARY)
        };
        let glyph = Self::tool_glyph(&group.entries[0].call, None);
        let open_chevron = app_icon(
            if open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            },
            13.,
        );

        let mut row_view = column()
            .id(format!("tool-group-{group_key}"))
            .w_full()
            .child(
                row()
                    .id(format!("tool-group-header-{group_key}"))
                    .gap(8.)
                    .px(2.)
                    .py(5.)
                    .hover(|style| style.bg(token(OVERLAY)))
                    .on_click(move || {
                        if let Some(on_action) = &header_action {
                            on_action(ToolCallsAction::ToggleCall {
                                call_id: action_id.clone(),
                                expanded: !open,
                            });
                        }
                    })
                    .child(
                        row()
                            .w(13.)
                            .shrink_0()
                            .items_center()
                            .justify_center()
                            .child(if open { open_chevron } else { glyph }),
                    )
                    .child(
                        text(label)
                            .min_w(0.)
                            .truncate()
                            .text_size(12.)
                            .font_weight(500)
                            .text_color(token(TEXT_SECONDARY)),
                    )
                    .child(
                        text(format!("· {} calls", group.entries.len()))
                            .text_size(11.5)
                            .text_color(token(TEXT_TERTIARY)),
                    )
                    .child(
                        row()
                            .ml_auto()
                            .shrink_0()
                            .gap(6.)
                            .child(app_icon(status_icon, 13.).text_color(token(status_color))),
                    ),
            );

        if open {
            row_view =
                row_view.child(
                    column().pl(10.).children(
                        group.entries.into_iter().enumerate().map(|(index, entry)| {
                            self.call_row(entry, index == 0, on_action.clone())
                        }),
                    ),
                );
        }
        row_view
    }

    fn thinking_row(&self, id: &str, text: &str, is_streaming: bool) -> View {
        let open = self.state.borrow().thinking_expanded.contains(id);
        let on_action = self.on_action.clone();
        let id = id.to_owned();
        div().py(6.).child(
            ThinkingBlock::new(id.clone(), text.to_owned(), !open)
                .streaming(is_streaming)
                .on_toggle(move |expanded| {
                    if let Some(on_action) = &on_action {
                        on_action(ToolCallsAction::ToggleThinking {
                            id: id.clone(),
                            expanded,
                        });
                    }
                })
                .view(),
        )
    }

    fn text_row(&self, _id: &str, text: &str, _is_streaming: bool) -> View {
        div()
            .py(6.)
            .w_full()
            .min_w(0.)
            .child(render_markdown_text(text, _is_streaming))
    }

    /// Build the expanded timeline: thinking/text events render individually,
    /// and consecutive tool calls of the same name collapse into one group.
    fn timeline_children(&self, is_streaming: bool) -> Vec<View> {
        let mut children: Vec<View> = Vec::new();
        let mut pending: Vec<ToolCallEntry> = Vec::new();
        for event in &self.events {
            match event {
                ActivityEvent::Thinking { id, text } => {
                    if !pending.is_empty() {
                        children.extend(self.flush_tool_groups(&mut pending));
                    }
                    children.push(self.thinking_row(id, text, is_streaming));
                }
                ActivityEvent::Text { id, text } => {
                    if !pending.is_empty() {
                        children.extend(self.flush_tool_groups(&mut pending));
                    }
                    children.push(self.text_row(id, text, is_streaming));
                }
                ActivityEvent::ToolCall(entry) => pending.push((**entry).clone()),
            }
        }
        children.extend(self.flush_tool_groups(&mut pending));
        children
    }

    fn flush_tool_groups(&self, pending: &mut Vec<ToolCallEntry>) -> Vec<View> {
        if pending.is_empty() {
            return Vec::new();
        }
        let groups = Self::groups(pending);
        let children = groups
            .into_iter()
            .map(|group| {
                if group.entries.len() == 1 {
                    self.call_row(
                        group.entries.into_iter().next().expect("one entry"),
                        true,
                        self.on_action.clone(),
                    )
                } else {
                    self.group_row(group, self.on_action.clone())
                }
            })
            .collect::<Vec<_>>();
        pending.clear();
        children
    }

    /// The Result block for readFile calls: the file's code with aligned line
    /// numbers in the gutter. The GPUI version highlights through the markdown
    /// lexer; this build renders plain monospace.
    fn read_file_section(&self, call_id: &str, raw: String) -> View {
        let (line_numbers, code_body) = shared_parse_read_file_output(&raw);
        column()
            .w_full()
            .min_w(0.)
            .gap(3.)
            .child(
                text("Result")
                    .text_size(10.)
                    .font_weight(600)
                    .text_color(token(TEXT_GHOST)),
            )
            .child(
                row()
                    .id(format!("tool-output-{call_id}-result"))
                    .max_h(240.)
                    .overflow_hidden()
                    .rounded(5.)
                    .bg(token(SURFACE))
                    .px(8.)
                    .py(6.)
                    .gap(10.)
                    .child(
                        text(line_numbers)
                            .shrink_0()
                            .text_align(TextAlign::Right)
                            .font_family(FONT_MONO)
                            .text_size(12.)
                            .line_height(17.)
                            .text_color(token(TEXT_GHOST)),
                    )
                    .child(
                        text(code_body)
                            .grow()
                            .min_w(0.)
                            .font_family(FONT_MONO)
                            .text_size(12.)
                            .line_height(17.)
                            .text_color(token(TEXT_TERTIARY)),
                    ),
            )
    }

    /// Renders a subagent result as markdown — the same treatment the
    /// inspector panel's summary block uses — instead of raw monospace text.
    fn subagent_result_section(&self, call_id: &str, raw: String) -> View {
        column()
            .w_full()
            .min_w(0.)
            .gap(3.)
            .child(
                text("Result")
                    .text_size(10.)
                    .font_weight(600)
                    .text_color(token(TEXT_GHOST)),
            )
            .child(
                div()
                    .id(format!("tool-output-{call_id}-subagent-result"))
                    .max_h(320.)
                    .overflow_hidden()
                    .rounded(5.)
                    .bg(token(SURFACE))
                    .px(8.)
                    .py(6.)
                    .child(render_compact_markdown(&raw, false)),
            )
    }

    /// A labelled, clipped block of tool output (arguments or results).
    fn section(&self, call_id: &str, label: &str, content: String) -> View {
        column()
            .id(format!("tool-output-{call_id}-{label}"))
            .w_full()
            .min_w(0.)
            .gap(3.)
            .child(
                text(label.to_owned())
                    .text_size(10.)
                    .font_weight(600)
                    .text_color(token(TEXT_GHOST)),
            )
            .child(
                div()
                    .max_h(160.)
                    .overflow_hidden()
                    .rounded(5.)
                    .bg(token(SURFACE))
                    .px(8.)
                    .py(6.)
                    .font_family(FONT_MONO)
                    .text_size(12.)
                    .line_height(17.)
                    .text_color(token(TEXT_TERTIARY))
                    .child(text(content).text_wrap(false)),
            )
    }

    pub fn view(self) -> View {
        if self.events.is_empty() {
            return div();
        }

        let run_id = self.run_id.clone();
        let expanded = {
            let state = self.state.borrow();
            if self.working && !state.collapsed_runs.contains(&run_id) {
                true
            } else {
                state.expanded_runs.contains(&run_id)
            }
        };
        let show_all = self.state.borrow().show_all_runs.contains(&run_id);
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
        // Tool call errors are already shown per-row with the alert icon. The
        // run-level summary reflects the run's overall duration, not failure.
        let summary = (!self.working).then(|| format!("Worked for {elapsed}"));

        let mut container = column().w_full();
        if !self.working {
            let mut header = row()
                .id(format!("tool-run-{run_id}"))
                .w_full()
                .gap(7.)
                .px(2.)
                .py(5.)
                .rounded(6.)
                .on_click(move || {
                    if let Some(on_action) = &on_action {
                        on_action(ToolCallsAction::ToggleRun {
                            run_id: action_id.clone(),
                            expanded: !expanded,
                        });
                    }
                });
            if let Some(summary) = summary {
                header = header
                    .child(
                        text(summary)
                            .text_size(11.5)
                            .text_color(token(TEXT_TERTIARY)),
                    )
                    .child(app_icon(
                        if expanded {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronRight
                        },
                        12.,
                    ));
            }
            if let Some(label) = tool_count_label.clone() {
                header = header.child(text(label).text_size(11.5).text_color(token(TEXT_GHOST)));
            }
            container = container.child(header);
        } else if let Some(started_at) = self.started_at {
            let mut header = row()
                .id(format!("tool-run-{run_id}"))
                .w_full()
                .gap(7.)
                .px(2.)
                .py(5.)
                .on_click(|| {});
            header = header.child(WorkingIndicator::new(started_at).view());
            if let Some(label) = tool_count_label {
                header = header.child(text(label).text_size(11.5).text_color(token(TEXT_GHOST)));
            }
            container = container.child(header);
        }

        if expanded {
            const VISIBLE_TAIL: usize = 40;
            let mut children = self.timeline_children(self.working);
            let hidden_count = if !show_all && children.len() > VISIBLE_TAIL {
                let cut = children.len() - VISIBLE_TAIL;
                children.drain(0..cut);
                cut
            } else {
                0
            };
            let show_all_action = self.on_action.clone();
            let show_all_run_id = run_id.clone();
            let mut body = column().w_full().overflow_hidden();
            if hidden_count > 0 {
                body = body.child(
                    text(format!("Show {hidden_count} earlier steps"))
                        .id(format!("show-all-run-{show_all_run_id}"))
                        .px(2.)
                        .py(4.)
                        .text_size(11.5)
                        .text_color(token(ACCENT))
                        .hover(|style| style.text_color(token(TEXT)))
                        .on_click(move || {
                            if let Some(on_action) = &show_all_action {
                                on_action(ToolCallsAction::ShowAllRun {
                                    run_id: show_all_run_id.clone(),
                                });
                            }
                        }),
                );
            }
            container = container.child(body.children(children));
        }

        container
    }
}

/// Recover a `readFile` result's aligned line-number gutter and code body.
fn shared_parse_read_file_output(raw: &str) -> (String, String) {
    let numbered: Vec<String> = raw
        .lines()
        .enumerate()
        .map(|(index, _)| format!("{:>4}", index + 1))
        .collect();
    (numbered.join("\n"), raw.to_owned())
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
