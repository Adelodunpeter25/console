//! Composer autocomplete for slash commands and `@` file references.
//!
//! This module owns only trigger detection, filtering, keyboard bindings, and
//! popup presentation. The desktop app owns the backend requests and keeps the
//! results scoped to each workspace pane/session.

use console_core::{FileSearchResult, Model, SessionListItem, SlashCommandInfo};
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Anchor, App, Bounds, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Pixels, RenderOnce, ScrollHandle, StatefulInteractiveElement, Styled, Window, actions,
    anchored, canvas, deferred, div, point, prelude::FluentBuilder, px,
};

use crate::common::model_picker::format_model_name;
use crate::primitives::{IconName, app_icon, file_type_icon, file_type_icon_for_key};
use crate::theme::Theme;

actions!(
    console_autocomplete,
    [
        AutocompleteNext,
        AutocompletePrevious,
        AutocompleteConfirm,
        AutocompleteDismiss
    ]
);

/// Parent key context declared by the composer while autocomplete is visible.
pub const AUTOCOMPLETE_CONTEXT: &str = "ComposerAutocomplete";
const AUTOCOMPLETE_FIELD_CONTEXT: &str = "ComposerAutocomplete > ComposerInput";

/// Bind autocomplete keys after the generic ComposerInput bindings so these
/// actions win while a suggestion list is visible.
pub fn init(cx: &mut App) {
    use gpui::KeyBinding;
    cx.bind_keys([
        KeyBinding::new("down", AutocompleteNext, Some(AUTOCOMPLETE_FIELD_CONTEXT)),
        KeyBinding::new("up", AutocompletePrevious, Some(AUTOCOMPLETE_FIELD_CONTEXT)),
        KeyBinding::new(
            "enter",
            AutocompleteConfirm,
            Some(AUTOCOMPLETE_FIELD_CONTEXT),
        ),
        KeyBinding::new("tab", AutocompleteConfirm, Some(AUTOCOMPLETE_FIELD_CONTEXT)),
        KeyBinding::new(
            "escape",
            AutocompleteDismiss,
            Some(AUTOCOMPLETE_FIELD_CONTEXT),
        ),
    ]);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AutocompleteKind {
    Command,
    File,
    Chat,
    Model,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AutocompleteTrigger {
    pub kind: AutocompleteKind,
    /// Byte range covering the trigger and query, such as `/plan` or `@src/`.
    pub range: std::ops::Range<usize>,
    /// Text after `/` or `@`.
    pub query: String,
}

#[derive(Clone, Debug)]
pub enum AutocompleteItem {
    Command(SlashCommandInfo),
    File(FileSearchResult),
    Chat(Box<SessionListItem>),
    /// A model reference: provider and id come from the catalog picker.
    Model {
        provider: String,
        model: Model,
    },
}

/// Comparable identity of an [`AutocompleteView`]'s content. See
/// [`AutocompleteView::content_key`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AutocompleteContentKey {
    pub count: usize,
    pub highlighted: usize,
    pub loading: bool,
    pub ids: u64,
}

impl AutocompleteItem {
    pub fn insert_text(&self) -> String {
        match self {
            Self::Command(command) => format!("/{} ", command.name),
            Self::File(file) => {
                // Backend sometimes returns absolute_path only; fall back so click never inserts "@ ".
                let path = if file.relative_path.is_empty() {
                    file.absolute_path
                        .rsplit('/')
                        .next()
                        .unwrap_or(&file.absolute_path)
                } else {
                    &file.relative_path
                };
                format!("{} ", path)
            }
            Self::Model { model, .. } => format!("#{} ", model.id),
            Self::Chat(session) => {
                let slug = if session.slug.is_empty() {
                    slugify_chat_title(&session.title)
                } else {
                    session.slug.clone()
                };
                let slug = if slug.is_empty() {
                    session.id.as_str()
                } else {
                    slug.as_str()
                };
                format!("${slug} ")
            }
        }
    }
}

/// Detect the trigger immediately before the composer's caret, using the
/// shared detection rules. The local range keeps existing UI call sites
/// working while the shared API only needs the trigger's start byte.
pub fn detect_trigger(value: &str, cursor: usize) -> Option<AutocompleteTrigger> {
    use console_shared::composer::trigger::ComposerTriggerKind;

    let trigger = console_shared::composer::trigger::detect_trigger(value, cursor)?;
    let kind = match trigger.kind {
        ComposerTriggerKind::Slash => AutocompleteKind::Command,
        ComposerTriggerKind::File => AutocompleteKind::File,
        ComposerTriggerKind::Chat => AutocompleteKind::Chat,
        ComposerTriggerKind::Model => AutocompleteKind::Model,
    };
    Some(AutocompleteTrigger {
        kind,
        range: trigger.start..cursor.min(value.len()),
        query: trigger.query,
    })
}

/// Chat-title slug shared with the server and mobile client. A `$` ref typed
/// from this slug resolves server-side against the chat's title.
pub fn slugify_chat_title(title: &str) -> String {
    console_shared::composer::trigger::slugify_title(title)
}

const MAX_AUTOCOMPLETE_ITEMS: usize = 80;

/// Filter the backend results for the active trigger. File results are already
/// ranked by the backend search endpoint; this local filter only removes stale
/// results when the query changes faster than the response can arrive.
///
/// Results are capped to `MAX_AUTOCOMPLETE_ITEMS` and short-circuit after the
/// cap is hit so an empty `@` query over a 5k-file repo doesn't build/scan
/// thousands of rows or allocate per-row lowercased strings beyond what will
/// ever be painted. The popup is a flex `overflow_y_scroll` — not virtualized —
/// so element count directly drives layout/paint cost and scroll jank.
pub fn filter_items(
    commands: &[SlashCommandInfo],
    files: &[FileSearchResult],
    chats: &[SessionListItem],
    models: &[(String, Model)],
    trigger: &AutocompleteTrigger,
) -> Vec<AutocompleteItem> {
    let query = trigger.query.to_ascii_lowercase();
    match trigger.kind {
        AutocompleteKind::Command => {
            if query.is_empty() {
                return commands
                    .iter()
                    .take(MAX_AUTOCOMPLETE_ITEMS)
                    .cloned()
                    .map(AutocompleteItem::Command)
                    .collect();
            }
            let mut out = Vec::with_capacity(MAX_AUTOCOMPLETE_ITEMS.min(commands.len()));
            for command in commands {
                if command.name.to_ascii_lowercase().starts_with(&query)
                    || command.description.to_ascii_lowercase().contains(&query)
                {
                    out.push(AutocompleteItem::Command(command.clone()));
                    if out.len() >= MAX_AUTOCOMPLETE_ITEMS {
                        break;
                    }
                }
            }
            out
        }
        AutocompleteKind::Chat => {
            // `$` search accepts spaces: slugify the query so typing a
            // multi-word title ("agent control") matches its slug.
            let query = slugify_chat_title(&trigger.query);
            let mut scored: Vec<(u8, &SessionListItem)> = Vec::new();
            for session in chats {
                let slug = if session.slug.is_empty() {
                    slugify_chat_title(&session.title)
                } else {
                    session.slug.clone()
                };
                let title = session.title.to_lowercase();
                let id = session.id.to_lowercase();
                let score = if query.is_empty() {
                    Some(0)
                } else if slug.starts_with(&query) {
                    Some(3)
                } else if id.starts_with(&query) {
                    Some(2)
                } else if title.starts_with(&query) {
                    Some(1)
                } else if slug.contains(&query) || title.contains(&query) {
                    Some(0)
                } else {
                    None
                };
                if let Some(score) = score {
                    scored.push((score, session));
                    if scored.len() >= MAX_AUTOCOMPLETE_ITEMS {
                        break;
                    }
                }
            }
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
            scored
                .into_iter()
                .map(|(_, session)| AutocompleteItem::Chat(Box::new(session.clone())))
                .collect()
        }
        AutocompleteKind::Model => {
            let mut out = Vec::with_capacity(MAX_AUTOCOMPLETE_ITEMS.min(models.len()));
            for (provider, model) in models {
                if query.is_empty()
                    || model.id.to_ascii_lowercase().contains(&query)
                    || provider.to_ascii_lowercase().contains(&query)
                {
                    out.push(AutocompleteItem::Model {
                        provider: provider.clone(),
                        model: model.clone(),
                    });
                    if out.len() >= MAX_AUTOCOMPLETE_ITEMS {
                        break;
                    }
                }
            }
            out
        }
        AutocompleteKind::File => {
            // The backend returns one list already ranked by score, with
            // directories interleaved rather than blocked ahead of the files.
            // Re-sorting here would throw that away, so the only work left is
            // dropping stale results from an older query and applying the cap.
            files
                .iter()
                .filter(|f| {
                    query.is_empty() || f.relative_path.to_ascii_lowercase().contains(&query)
                })
                .take(MAX_AUTOCOMPLETE_ITEMS)
                .cloned()
                .map(AutocompleteItem::File)
                .collect()
        }
    }
}

/// Which side of its anchor the popup unfolds toward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutocompletePlacement {
    /// Above the anchor's top edge: for a composer docked at the bottom of the
    /// window, where there is no room underneath.
    #[default]
    Above,
    /// Under the anchor's bottom edge, overlapping whatever sits below it.
    Below,
}

/// The popup view. Selection state and backend fetching remain in the desktop
/// app so the component can be reused by every pane without hidden session
/// coupling.
/// Clone so a surface that owns the popup across frames (the floating
/// composer) can keep it in its state and hand a copy to the view.
#[derive(IntoElement, Clone)]
pub struct AutocompleteView {
    items: Vec<AutocompleteItem>,
    highlighted: usize,
    loading: bool,
    anchor_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    placement: AutocompletePlacement,
    on_select: Rc<dyn Fn(AutocompleteItem, &mut Window, &mut App) + 'static>,
}

impl AutocompleteView {
    pub fn new(items: Vec<AutocompleteItem>, highlighted: usize, loading: bool) -> Self {
        Self {
            items,
            highlighted,
            loading,
            anchor_bounds: Rc::new(Cell::new(None)),
            placement: AutocompletePlacement::default(),
            on_select: Rc::new(|_, _, _| {}),
        }
    }

    /// Open under the anchor instead of above it. The anchor is then the text
    /// field itself, so the list unfolds right below what is being typed.
    pub fn below(mut self) -> Self {
        self.placement = AutocompletePlacement::Below;
        self
    }

    pub fn placement(&self) -> AutocompletePlacement {
        self.placement
    }

    pub fn anchor_cell(&self) -> Rc<Cell<Option<Bounds<Pixels>>>> {
        self.anchor_bounds.clone()
    }

    /// A cheap comparable identity for the popup's *content*.
    ///
    /// The popup is rebuilt every frame, so an owner that stores it and
    /// notifies on every write would re-render forever. Comparing this instead
    /// lets the owner skip an unchanged popup. The id hash is included because
    /// a new query routinely returns the same number of rows with different
    /// paths.
    pub fn content_key(&self) -> AutocompleteContentKey {
        let mut ids: u64 = 0;
        for item in &self.items {
            let id = match item {
                AutocompleteItem::Command(command) => &command.name,
                AutocompleteItem::File(file) => {
                    if file.relative_path.is_empty() {
                        &file.absolute_path
                    } else {
                        &file.relative_path
                    }
                }
                AutocompleteItem::Chat(session) => &session.id,
                AutocompleteItem::Model { model, .. } => &model.id,
            };
            for byte in id.as_bytes() {
                ids = ids.wrapping_mul(31).wrapping_add(*byte as u64);
            }
        }
        AutocompleteContentKey {
            count: self.items.len(),
            highlighted: self.highlighted,
            loading: self.loading,
            ids,
        }
    }

    pub fn with_anchor_cell(mut self, anchor_bounds: Rc<Cell<Option<Bounds<Pixels>>>>) -> Self {
        self.anchor_bounds = anchor_bounds;
        self
    }

    /// A zero-cost probe that records the composer card's border-box bounds.
    /// The popup uses the previous frame's bounds to anchor above the card.
    pub fn bounds_probe(cell: Rc<Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
        canvas(
            move |bounds: Bounds<Pixels>, _, _| cell.set(Some(bounds)),
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
    }

    pub fn on_select(
        mut self,
        handler: impl Fn(AutocompleteItem, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = std::rc::Rc::new(handler);
        self
    }
}

impl RenderOnce for AutocompleteView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let Some(anchor_bounds) = self.anchor_bounds.get() else {
            return div().into_any_element();
        };
        let key = self.content_key();
        let scroll_state = window.use_keyed_state("composer-autocomplete-scroll", cx, |_, _| {
            (
                ScrollHandle::new(),
                Rc::new(Cell::new(None::<(usize, u64)>)),
            )
        });
        let (scroll, last_key) = scroll_state.read(cx).clone();
        // Only follow the highlight when it or the list changed, so manual
        // wheel scrolling isn't snapped back every frame.
        if last_key.get() != Some((key.highlighted, key.ids)) && key.count > 0 {
            scroll.scroll_to_item(key.highlighted);
            last_key.set(Some((key.highlighted, key.ids)));
        }
        let on_select = self.on_select;
        let highlighted = self.highlighted;
        let below = self.placement == AutocompletePlacement::Below;
        // Above the anchor the list is a compact strip; below it can use the
        // room down to the window edge (about eleven rows when there is space).
        let max_height = if below {
            let room =
                f32::from(window.viewport_size().height) - f32::from(anchor_bounds.bottom()) - 24.0;
            px(room.clamp(120.0, 340.0))
        } else {
            px(220.0)
        };

        let mut popup = div()
            .id("composer-autocomplete")
            // Occlude the elements underneath (transcript, composer card):
            // without this, a mousedown on the popup also hits the underlying
            // focus-tracking transcript, which steals focus from the composer.
            // The app unmounts the popup when the composer blurs, so the
            // mouse-up lands nowhere and the row's on_click never fires —
            // clicks "just closed" the popup instead of selecting the item.
            .occlude()
            .w(anchor_bounds.size.width)
            .max_h(max_height)
            .rounded(px(10.0))
            .border_1()
            .border_color(theme.border_strong)
            .bg(theme.menu)
            .shadow_xl()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .p(px(4.0))
            .flex()
            .flex_col()
            .gap(px(2.0));

        if self.loading && self.items.is_empty() {
            popup = popup.child(
                div()
                    .h(px(30.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .text_size(px(11.5))
                    .text_color(theme.text_tertiary)
                    .child("Searching…"),
            );
        }

        for (index, item) in self.items.into_iter().enumerate() {
            let selected = index == highlighted;
            let on_select = on_select.clone();
            let click_item = item.clone();
            let row = div()
                .id(ElementId::Name(
                    format!("composer-autocomplete-{index}").into(),
                ))
                .min_h(px(28.0))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .cursor_default()
                .when(selected, |element| element.bg(theme.overlay_strong))
                .when(!selected, |element| {
                    element.hover(|style| style.bg(theme.overlay))
                })
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    (on_select)(click_item.clone(), window, cx);
                });

            popup = popup.child(match item {
                AutocompleteItem::Command(command) => row
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if selected {
                                theme.text
                            } else {
                                theme.text_secondary
                            })
                            .flex_none()
                            .child(command.name),
                    )
                    .when(!command.description.is_empty(), |el| {
                        el.child(
                            div()
                                .min_w(px(0.0))
                                .flex_1()
                                .truncate()
                                .text_size(px(12.0))
                                .text_color(theme.text_tertiary)
                                .child(command.description),
                        )
                    })
                    .into_any_element(),
                AutocompleteItem::Chat(session) => {
                    // Only the title shows; the `$slug` is injected into
                    // the text but never displayed.
                    row.child(
                        app_icon(IconName::ChatRoundLine, 13.0, theme.text_tertiary)
                            .into_any_element(),
                    )
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if selected {
                                theme.text
                            } else {
                                theme.text_secondary
                            })
                            .child(session.title.clone()),
                    )
                    .into_any_element()
                }
                AutocompleteItem::Model { provider, model } => row
                    .child(
                        if let Some(icon) = crate::primitives::provider_color_icon(&provider, 13.0)
                        {
                            icon.into_any_element()
                        } else {
                            crate::primitives::provider_app_icon(
                                &provider,
                                13.0,
                                crate::primitives::provider_color(&theme, &provider),
                            )
                            .into_any_element()
                        },
                    )
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if selected {
                                theme.text
                            } else {
                                theme.text_secondary
                            })
                            .child(model.id.clone()),
                    )
                    .child(
                        div()
                            .min_w(px(0.0))
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(theme.text_tertiary)
                            .child(format!("{} · {}", provider, format_model_name(&model.id))),
                    )
                    .into_any_element(),
                AutocompleteItem::File(file) => row
                    .child(if file.is_dir {
                        app_icon(IconName::Folder, 13.0, theme.text_tertiary).into_any_element()
                    } else {
                        match &file.icon_key {
                            Some(k) if !k.is_empty() => {
                                file_type_icon_for_key(k, 13.0).into_any_element()
                            }
                            _ => file_type_icon(&file.relative_path, 13.0).into_any_element(),
                        }
                    })
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(if selected {
                                theme.text
                            } else {
                                theme.text_secondary
                            })
                            .child(file.relative_path),
                    )
                    .into_any_element(),
            });
        }

        let (position, anchor) = if below {
            (
                point(anchor_bounds.origin.x, anchor_bounds.bottom() + px(6.0)),
                Anchor::TopLeft,
            )
        } else {
            (
                point(anchor_bounds.origin.x, anchor_bounds.origin.y - px(6.0)),
                Anchor::BottomLeft,
            )
        };
        deferred(
            anchored()
                .position(position)
                .anchor(anchor)
                .snap_to_window_with_margin(px(8.0))
                .child(popup),
        )
        .with_priority(1)
        .into_any_element()
    }
}
