use super::*;

/// Parent key context declared by the composer while autocomplete is visible.
/// zgx has no action dispatch stack, so the popup's keyboard handling lives
/// with the composer shell; the constant stays for parity.
pub const AUTOCOMPLETE_CONTEXT: &str = "ComposerAutocomplete";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AutocompleteKind {
    Command,
    File,
    Chat,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AutocompleteTrigger {
    pub kind: AutocompleteKind,
    /// Byte range covering the trigger and query, such as `/plan` or `@src/`.
    pub range: std::ops::Range<usize>,
    /// Text after `/`, `@` or `$`.
    pub query: String,
}

#[derive(Clone, Debug)]
pub enum AutocompleteItem {
    Command(SlashCommandInfo),
    File(console_core::FileSearchResult),
    Chat(Box<console_core::SessionListItem>),
}

/// Comparable identity of an [`AutocompleteView`]'s content.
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
                // Backend sometimes returns absolute_path only; fall back so
                // click never inserts "@ ".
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
            Self::Chat(session) => {
                let slug = slugify_chat_title(&session.title);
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

/// Detect the trigger immediately before the composer's caret. The GPUI port
/// delegated to `console_shared::composer::trigger`, which this crate does not
/// depend on; the same three rules are implemented here.
pub fn detect_trigger(value: &str, cursor: usize) -> Option<AutocompleteTrigger> {
    let cursor = cursor.min(value.len());
    let before = &value[..cursor];
    let start = before
        .char_indices()
        .rev()
        .find(|(_, ch)| *ch == ' ' || *ch == '\n')
        .map(|(i, _)| i + 1)
        .unwrap_or(0);
    let token = &before[start..];
    let (kind, marker) = match token.chars().next()? {
        '/' => (AutocompleteKind::Command, 1),
        '@' => (AutocompleteKind::File, 1),
        '$' => (AutocompleteKind::Chat, 1),
        _ => return None,
    };
    if token.contains(' ') {
        return None;
    }
    Some(AutocompleteTrigger {
        kind,
        range: start..cursor,
        query: token[marker..].to_string(),
    })
}

/// Chat-title slug shared with the server and mobile client. A `$` ref typed
/// from this slug resolves server-side against the chat's title.
pub fn slugify_chat_title(title: &str) -> String {
    title
        .to_lowercase()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

const MAX_AUTOCOMPLETE_ITEMS: usize = 80;

/// Filter the backend results for the active trigger, capped to
/// `MAX_AUTOCOMPLETE_ITEMS` exactly as the GPUI version.
pub fn filter_items(
    commands: &[SlashCommandInfo],
    files: &[console_core::FileSearchResult],
    chats: &[console_core::SessionListItem],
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
            let mut scored: Vec<(u8, &console_core::SessionListItem)> = Vec::new();
            for session in chats {
                let slug = slugify_chat_title(&session.title);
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
        AutocompleteKind::File => files
            .iter()
            .filter(|f| query.is_empty() || f.relative_path.to_ascii_lowercase().contains(&query))
            .take(MAX_AUTOCOMPLETE_ITEMS)
            .cloned()
            .map(AutocompleteItem::File)
            .collect(),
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

/// The popup view. Selection state and backend fetching remain in the shell so
/// the component can be reused by every pane without hidden session coupling.
pub struct AutocompleteView {
    pub(crate) items: Vec<AutocompleteItem>,
    pub(crate) highlighted: usize,
    pub(crate) loading: bool,
    pub(crate) placement: AutocompletePlacement,
    pub(crate) on_select: Option<Rc<dyn Fn(AutocompleteItem) + 'static>>,
}

impl AutocompleteView {
    pub fn new(items: Vec<AutocompleteItem>, highlighted: usize, loading: bool) -> Self {
        Self {
            items,
            highlighted,
            loading,
            placement: AutocompletePlacement::default(),
            on_select: None,
        }
    }

    /// Open under the anchor instead of above it.
    pub fn below(mut self) -> Self {
        self.placement = AutocompletePlacement::Below;
        self
    }

    pub fn placement(&self) -> AutocompletePlacement {
        self.placement
    }

    /// A cheap comparable identity for the popup's *content*, so an owner that
    /// stores it can skip an unchanged popup.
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

    pub fn on_select(mut self, handler: impl Fn(AutocompleteItem) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// The popup itself. The GPUI version anchored it to the previous frame's
    /// composer bounds via a canvas probe; zgx renders it as a sibling above
    /// (or below) the composer, which the caller orders in its own layout.
    pub fn view(self) -> View {
        let mut popup = column()
            .id("composer-autocomplete")
            .grow()
            .min_w(0.)
            .max_h(220.)
            .rounded(10.)
            .border(1.)
            .border_color(token("console.border"))
            .bg(token("console.raised"))
            .overflow_y_visible()
            .p(4.)
            .gap(2.);

        if self.loading && self.items.is_empty() {
            popup = popup.child(
                row()
                    .h(30.)
                    .px(8.)
                    .items_center()
                    .text_size(11.5)
                    .text_color(token("console.text_tertiary"))
                    .child(text("Searching…")),
            );
        }

        for (index, item) in self.items.into_iter().enumerate() {
            let selected = index == self.highlighted;
            let on_select = self.on_select.clone();
            popup = popup.child(autocomplete_row(index, item, selected, on_select));
        }
        popup
    }
}

fn autocomplete_row(
    index: usize,
    item: AutocompleteItem,
    selected: bool,
    on_select: Option<Rc<dyn Fn(AutocompleteItem) + 'static>>,
) -> View {
    let text_color = if selected {
        token("console.text")
    } else {
        token("console.text_secondary")
    };
    let mut entry_row = row()
        .id(format!("composer-autocomplete-{index}"))
        .min_h(28.)
        .px(8.)
        .py(4.)
        .rounded(6.)
        .items_center()
        .gap(8.)
        .text_color(text_color.clone());
    if selected {
        entry_row = entry_row.bg(token("console.overlay_strong"));
    } else {
        entry_row = entry_row.hover(|style| style.bg(token("console.overlay")));
    }
    if let Some(on_select) = on_select {
        let clicked = item.clone();
        entry_row = entry_row.on_click(move || on_select(clicked.clone()));
    }
    match item {
        AutocompleteItem::Command(command) => entry_row
            .child(
                text("/")
                    .shrink_0()
                    .text_size(13.)
                    .text_color(token("console.text_tertiary")),
            )
            .child(
                text(command.name)
                    .shrink_0()
                    .text_size(12.5)
                    .font_weight(600)
                    .text_color(text_color),
            )
            .when(!command.description.is_empty(), |el| {
                el.child(
                    text(command.description)
                        .grow()
                        .min_w(0.)
                        .truncate()
                        .text_size(12.)
                        .text_color(token("console.text_tertiary")),
                )
            }),
        AutocompleteItem::Chat(session) => entry_row
            .child(
                row()
                    .text_color(token("console.text_tertiary"))
                    .child(app_icon(IconName::ChatRoundLine, 13.)),
            )
            .child(
                text(session.title)
                    .grow()
                    .min_w(0.)
                    .truncate()
                    .text_size(12.5)
                    .font_weight(600)
                    .text_color(text_color),
            ),
        AutocompleteItem::File(file) => entry_row
            .child(
                row()
                    .text_color(token("console.text_tertiary"))
                    .child(app_icon(
                        if file.is_dir {
                            IconName::Folder
                        } else {
                            IconName::File
                        },
                        13.,
                    )),
            )
            .child(
                text(file.relative_path)
                    .grow()
                    .min_w(0.)
                    .truncate()
                    .text_size(12.5)
                    .text_color(text_color),
            ),
    }
}
