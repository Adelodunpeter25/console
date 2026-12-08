//! The keyboard shortcuts page, as GPUI `keybindings_page.rs`.
//!
//! Ported from GPUI `console-ui/src/settings/keybindings_page.rs`; the component names and
//! layout follow the original, the grammar is zgx compose. Shared helpers and
//! the tab enum live in `super`.

use super::*;
use crate::icons::{IconName, app_icon};
use std::collections::HashMap;
use std::rc::Rc;
use zgx::{compose::View, reactive::Signal};

/// One shortcut row as it will render: an action, the keystroke chips for the
/// running platform, and the key context it lives in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeybindingEntry {
    pub action_name: String,
    pub description: String,
    pub keys: Vec<String>,
    pub context: String,
}

#[derive(Clone)]
pub struct KeybindingCategory {
    pub title: String,
    pub entries: Vec<KeybindingEntry>,
}

/// A binding harvested from the keymap, before descriptions and grouping are
/// applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutInfo {
    pub action_name: String,
    pub keys: Vec<String>,
    pub context: String,
}

/// `(action, category, description)` — human metadata only. Key combos live
/// in the keymap and are derived at runtime, so they can never drift from
/// this table.
const ACTION_META: &[(&str, &str, &str)] = &[
    ("FocusSidebarSearch", "Global & Window", "Search sessions"),
    (
        "ToggleCommandPalette",
        "Global & Window",
        "Open command palette",
    ),
    ("ToggleTabPalette", "Global & Window", "Switch workspace"),
    ("QuickOpenFile", "Global & Window", "Quick open file"),
    ("AddProject", "Global & Window", "Open project browser"),
    ("NewWindow", "Global & Window", "New desktop window"),
    ("NewChat", "Global & Window", "New chat session"),
    (
        "SettleSession",
        "Global & Window",
        "Settle the selected chat / move it back to active",
    ),
    (
        "PinSession",
        "Global & Window",
        "Pin or unpin the selected chat",
    ),
    (
        "DeleteSession",
        "Global & Window",
        "Delete the selected chat",
    ),
    ("NewTerminal", "Global & Window", "New terminal tab"),
    ("NewBrowser", "Global & Window", "New browser tab"),
    ("CloseTab", "Global & Window", "Close active tab"),
    (
        "ToggleLeftSidebar",
        "Global & Window",
        "Toggle left sidebar",
    ),
    ("OpenSettings", "Global & Window", "Open settings window"),
    ("FocusComposer", "Global & Window", "Focus composer input"),
    (
        "ToggleModelPicker",
        "Global & Window",
        "Toggle model picker",
    ),
    (
        "ToggleThinkingPicker",
        "Global & Window",
        "Toggle thinking mode selector",
    ),
    (
        "FocusModelSearch",
        "Global & Window",
        "Focus open picker search field",
    ),
    (
        "CycleApprovalMode",
        "Global & Window",
        "Cycle approval mode",
    ),
    (
        "SwitchSession",
        "Global & Window",
        "Switch session by number",
    ),
    (
        "SwitchWorkspaceTab",
        "Global & Window",
        "Switch workspace tab by number",
    ),
    ("Quit", "Global & Window", "Quit the app"),
    ("HideApp", "Global & Window", "Hide the app"),
    ("HideOthers", "Global & Window", "Hide other apps"),
    ("Minimize", "Global & Window", "Minimize window"),
    ("ShowNextTab", "Global & Window", "Show next tab"),
    ("ShowPreviousTab", "Global & Window", "Show previous tab"),
    (
        "NewProject",
        "Global & Window",
        "Open add-project dialog (menu only)",
    ),
    (
        "CheckForUpdates",
        "Global & Window",
        "Check for updates (menu only)",
    ),
    ("Enter", "Chat & Composer", "Submit prompt / send"),
    ("Newline", "Chat & Composer", "Insert newline"),
    (
        "SubmitSteer",
        "Chat & Composer",
        "Steer the running turn / queue follow-up",
    ),
    ("SelectAll", "Chat & Composer", "Select all text"),
    ("Copy", "Chat & Composer", "Copy selection"),
    ("Cut", "Chat & Composer", "Cut selection"),
    ("Paste", "Chat & Composer", "Paste"),
    ("Undo", "Chat & Composer", "Undo edit"),
    ("Redo", "Chat & Composer", "Redo edit"),
    ("Backspace", "Chat & Composer", "Delete backwards"),
    ("Delete", "Chat & Composer", "Delete forwards"),
    (
        "DeleteToPreviousWord",
        "Chat & Composer",
        "Delete previous word",
    ),
    ("DeleteToNextWord", "Chat & Composer", "Delete next word"),
    ("DeleteToStart", "Chat & Composer", "Delete to line start"),
    ("DeleteToEnd", "Chat & Composer", "Delete to line end"),
    ("Left", "Chat & Composer", "Move caret left"),
    ("Right", "Chat & Composer", "Move caret right"),
    ("Up", "Chat & Composer", "Move caret up"),
    ("Down", "Chat & Composer", "Move caret down"),
    ("Home", "Chat & Composer", "Move to line / text start"),
    ("End", "Chat & Composer", "Move to line / text end"),
    ("SelectLeft", "Chat & Composer", "Extend selection left"),
    ("SelectRight", "Chat & Composer", "Extend selection right"),
    (
        "SelectToStart",
        "Chat & Composer",
        "Select to line / text start",
    ),
    (
        "SelectToEnd",
        "Chat & Composer",
        "Select to line / text end",
    ),
    (
        "SelectToPreviousWord",
        "Chat & Composer",
        "Select previous word",
    ),
    ("SelectToNextWord", "Chat & Composer", "Select next word"),
    (
        "MoveToPreviousWord",
        "Chat & Composer",
        "Move to previous word",
    ),
    ("MoveToNextWord", "Chat & Composer", "Move to next word"),
    ("AutocompleteNext", "Autocomplete", "Next suggestion"),
    (
        "AutocompletePrevious",
        "Autocomplete",
        "Previous suggestion",
    ),
    (
        "AutocompleteConfirm",
        "Autocomplete",
        "Confirm autocomplete",
    ),
    (
        "AutocompleteDismiss",
        "Autocomplete",
        "Dismiss autocomplete",
    ),
    (
        "FileMentionTrigger",
        "Autocomplete",
        "Trigger file mention (typed)",
    ),
    (
        "SlashCommandTrigger",
        "Autocomplete",
        "Trigger slash command (typed)",
    ),
    (
        "ChatRefTrigger",
        "Autocomplete",
        "Reference another chat (typed)",
    ),
    (
        "Cancel",
        "Panels & Overlays",
        "Cancel / dismiss the focused panel",
    ),
    (
        "ConfirmMatch",
        "Panels & Overlays",
        "Confirm highlighted result",
    ),
    ("SelectNext", "Panels & Overlays", "Next result / entry"),
    ("SelectPrev", "Panels & Overlays", "Previous result / entry"),
    ("SelectNextEntry", "Panels & Overlays", "Next menu entry"),
    (
        "SelectPreviousEntry",
        "Panels & Overlays",
        "Previous menu entry",
    ),
    ("SelectNextTab", "Panels & Overlays", "Next menu tab"),
    (
        "SelectPreviousTab",
        "Panels & Overlays",
        "Previous menu tab",
    ),
    ("ConfirmEntry", "Panels & Overlays", "Confirm menu entry"),
    (
        "DismissMenu",
        "Panels & Overlays",
        "Dismiss open menu / palette",
    ),
    (
        "CancelSidebarSearch",
        "Panels & Overlays",
        "Cancel sidebar search",
    ),
    (
        "CommitSessionRename",
        "Panels & Overlays",
        "Commit session rename",
    ),
    (
        "CancelSessionRename",
        "Panels & Overlays",
        "Cancel session rename",
    ),
    (
        "FocusBrowserAddress",
        "Browser Surface",
        "Focus address bar",
    ),
    ("BrowserReload", "Browser Surface", "Reload page"),
    (
        "BrowserHardReload",
        "Browser Surface",
        "Hard reload (bypass cache)",
    ),
    ("BrowserBack", "Browser Surface", "Navigate back"),
    ("BrowserForward", "Browser Surface", "Navigate forward"),
    ("BrowserStop", "Browser Surface", "Stop loading"),
    (
        "BrowserDevtools",
        "Browser Surface",
        "Toggle web inspector / devtools",
    ),
    (
        "BrowserToggleInspect",
        "Browser Surface",
        "Toggle element inspect mode",
    ),
    (
        "BrowserAddressCancel",
        "Browser Surface",
        "Cancel address edit",
    ),
    ("WebviewCopy", "Browser Surface", "Copy webview selection"),
    ("WebviewCut", "Browser Surface", "Cut webview selection"),
    ("WebviewPaste", "Browser Surface", "Paste into webview"),
    (
        "WebviewSelectAll",
        "Browser Surface",
        "Select all in webview",
    ),
    (
        "TerminalTab",
        "Terminal & Code Viewer",
        "Send Tab to terminal (PTY)",
    ),
    (
        "TerminalShiftTab",
        "Terminal & Code Viewer",
        "Send Shift+Tab to terminal (PTY)",
    ),
    ("CopySelection", "Terminal & Code Viewer", "Copy selection"),
];

const CATEGORY_ORDER: &[&str] = &[
    "Global & Window",
    "Chat & Composer",
    "Autocomplete",
    "Panels & Overlays",
    "Browser Surface",
    "Terminal & Code Viewer",
    "Other",
];

/// Friendly label for a key-context predicate string. Longer matches first —
/// several contexts nest `ComposerInput` inside a parent context.
fn friendly_context(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return "Global".to_string();
    }
    for (needle, label) in [
        ("ComposerAutocomplete", "Autocomplete open"),
        ("ConsoleSidebarSearch", "Sidebar search"),
        ("ConsoleSessionRename", "Session rename"),
        ("FloatingComposer", "Floating composer"),
        ("GlobalSearchPanel", "Global search panel"),
        ("BrowserAddress", "Address bar"),
        ("ComposerInput", "Composer"),
        ("Browser", "Browser"),
        ("Terminal", "Terminal"),
        ("CodeViewer", "Code viewer"),
        ("ConsoleMenu", "Menu open"),
    ] {
        if raw.contains(needle) {
            return label.to_string();
        }
    }
    raw.to_string()
}

fn key_label(key: &str, mac: bool) -> String {
    match key {
        "escape" => "Esc".to_string(),
        "backspace" => {
            if mac {
                "⌫".to_string()
            } else {
                "Backspace".to_string()
            }
        }
        "delete" => {
            if mac {
                "⌦".to_string()
            } else {
                "Delete".to_string()
            }
        }
        "left" => "←".to_string(),
        "right" => "→".to_string(),
        "up" => "↑".to_string(),
        "down" => "↓".to_string(),
        "enter" => "Enter".to_string(),
        "tab" => "Tab".to_string(),
        "space" => "Space".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "pageup" => "Page Up".to_string(),
        "pagedown" => "Page Down".to_string(),
        other => other.to_string(),
    }
}

/// Label one keystroke from its modifier flags and key name, as the GPUI
/// client's `keystroke_label` did. The caller reads the modifiers off its own
/// keymap representation.
pub fn keystroke_label(platform: bool, control: bool, alt: bool, shift: bool, key: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let mut label = String::new();
    if platform {
        label.push_str(if mac { "⌘" } else { "Cmd" });
    }
    if control {
        label.push_str("Ctrl");
    }
    if alt {
        label.push_str(if mac { "⌥" } else { "Alt" });
    }
    if shift {
        label.push_str(if mac { "⇧" } else { "Shift" });
    }
    label.push_str(&key_label(key, mac));
    label
}

/// Merge harvested bindings into display rows. Platform duplicate bindings
/// (mac registers both `cmd-*` and `ctrl-*` variants so either works) are
/// collapsed to the preferred one, and same-action same-context bindings
/// (Tab / Enter confirm) merge into one row.
///
/// The GPUI client harvested these from the live keymap; zgx has no keymap to
/// read, so the caller passes `(action, labeled keys, raw context)` tuples
/// from wherever its bindings live.
pub fn shortcuts_from_bindings(
    bindings: impl IntoIterator<Item = (String, Vec<String>, String)>,
) -> Vec<ShortcutInfo> {
    let mut shortcuts: Vec<ShortcutInfo> = Vec::new();
    for (action_name, keys, raw_context) in bindings {
        if action_name.is_empty() {
            continue;
        }
        let context = friendly_context(&raw_context);
        // Prefer the platform modifier over a cross-platform ctrl duplicate.
        let uses_platform = keys
            .iter()
            .any(|key| key.starts_with("⌘") || key.starts_with("Cmd"));
        let uses_ctrl = keys.iter().any(|key| key.starts_with("Ctrl"));
        if uses_ctrl
            && !uses_platform
            && shortcuts
                .iter()
                .any(|existing| existing.action_name == action_name && existing.context == context)
        {
            continue;
        }
        if let Some(existing) = shortcuts
            .iter_mut()
            .find(|existing| existing.action_name == action_name && existing.context == context)
        {
            for key in keys {
                if !existing.keys.contains(&key) {
                    existing.keys.push(key);
                }
            }
        } else {
            shortcuts.push(ShortcutInfo {
                action_name,
                keys,
                context,
            });
        }
    }
    shortcuts
}

/// Entries the keymap cannot express: menu-only actions and typed prefixes.
fn synthetic_shortcuts() -> Vec<ShortcutInfo> {
    [
        ("NewProject", vec!["Menu".to_string()]),
        ("CheckForUpdates", vec!["Menu".to_string()]),
        ("FileMentionTrigger", vec!["@".to_string()]),
        ("SlashCommandTrigger", vec!["/".to_string()]),
        ("ChatRefTrigger", vec!["$".to_string()]),
    ]
    .into_iter()
    .map(|(action, keys)| ShortcutInfo {
        action_name: action.to_string(),
        keys,
        context: if action == "FileMentionTrigger"
            || action == "SlashCommandTrigger"
            || action == "ChatRefTrigger"
        {
            "Typed in composer".to_string()
        } else {
            "Global".to_string()
        },
    })
    .collect()
}

fn meta_for(action_name: &str) -> Option<(&'static str, &'static str)> {
    // Numbered actions (SwitchSession1…9, SwitchWorkspaceTab1…9) share one
    // metadata row under the unnumbered name.
    let base = action_name.trim_end_matches(|c: char| c.is_ascii_digit());
    ACTION_META
        .iter()
        .find(|meta| meta.0 == base)
        .map(|meta| (meta.1, meta.2))
}

/// Collapse numbered action families (SwitchSession1…9) into a single row so
/// the page shows one "by number" entry instead of nine.
fn collapse_numbered_families(shortcuts: Vec<ShortcutInfo>) -> Vec<ShortcutInfo> {
    let base_of = |name: &str| -> Option<String> {
        let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
        (base != name && base.len() >= 2).then(|| base.to_string())
    };
    let mut collapsed: Vec<ShortcutInfo> = Vec::new();
    let mut family_sizes: HashMap<String, usize> = HashMap::new();
    for shortcut in shortcuts {
        let Some(base) = base_of(&shortcut.action_name) else {
            collapsed.push(shortcut);
            continue;
        };
        let merged = collapsed.iter_mut().any(|existing| {
            base_of(&existing.action_name).as_deref() == Some(base.as_str())
                && existing.context == shortcut.context
                && {
                    for key in &shortcut.keys {
                        if !existing.keys.contains(key) {
                            existing.keys.push(key.clone());
                        }
                    }
                    true
                }
        });
        if merged {
            *family_sizes.entry(base).or_insert(1) += 1;
        } else {
            collapsed.push(shortcut);
        }
    }
    for collapsed_shortcut in &mut collapsed {
        if let Some(base) = base_of(&collapsed_shortcut.action_name)
            && family_sizes.get(&base).copied().unwrap_or(1) > 1
        {
            collapsed_shortcut.action_name = base;
        }
    }
    collapsed
}

/// Derive the display catalog from harvested shortcuts. Every shortcut renders —
/// unknown actions fall back to their action name in an "Other" bucket.
pub fn keybinding_categories(shortcuts: &[ShortcutInfo]) -> Vec<KeybindingCategory> {
    let mut catalog: Vec<ShortcutInfo> = shortcuts.to_vec();
    for synthetic in synthetic_shortcuts() {
        if !catalog
            .iter()
            .any(|shortcut| shortcut.action_name == synthetic.action_name)
        {
            catalog.push(synthetic);
        }
    }
    let catalog = collapse_numbered_families(catalog);

    let mut categories: Vec<KeybindingCategory> = CATEGORY_ORDER
        .iter()
        .map(|title| KeybindingCategory {
            title: title.to_string(),
            entries: Vec::new(),
        })
        .collect();
    let category_index = |title: &str| {
        CATEGORY_ORDER
            .iter()
            .position(|candidate| *candidate == title)
    };

    for shortcut in &catalog {
        let (category, description) = match meta_for(&shortcut.action_name) {
            Some((category, description)) => (category.to_string(), description.to_string()),
            None => ("Other".to_string(), shortcut.action_name.clone()),
        };
        let index = category_index(&category)
            .or_else(|| category_index("Other"))
            .unwrap_or(0);
        categories[index].entries.push(KeybindingEntry {
            action_name: shortcut.action_name.clone(),
            description,
            keys: shortcut.keys.clone(),
            context: if shortcut.context.is_empty() {
                "Global".to_string()
            } else {
                shortcut.context.clone()
            },
        });
    }
    categories.retain(|category| !category.entries.is_empty());
    categories
}

fn key_search_aliases(key: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut base = String::new();
    let (mut has_cmd, mut has_alt, mut has_shift) = (false, false, false);
    for c in key.chars() {
        match c {
            '⌘' => {
                parts.push("cmd command ctrl".to_string());
                has_cmd = true;
            }
            '⌥' => {
                parts.push("alt option opt".to_string());
                has_alt = true;
            }
            '⇧' => {
                parts.push("shift".to_string());
                has_shift = true;
            }
            '⌫' => parts.push("backspace".to_string()),
            '⌦' => parts.push("delete".to_string()),
            _ => base.push(c),
        }
    }
    let letter = base.to_lowercase();
    if !letter.is_empty() {
        parts.push(letter.clone());
    }
    if has_cmd && has_shift {
        parts.push(format!(
            "cmd+shift+{letter} shift+cmd+{letter} ctrl+shift+{letter} shift+ctrl+{letter}"
        ));
    } else if has_cmd && has_alt {
        parts.push(format!("cmd+alt+{letter} alt+cmd+{letter} cmd+opt+{letter} opt+cmd+{letter} ctrl+alt+{letter} alt+ctrl+{letter}"));
    } else if has_cmd {
        parts.push(format!("cmd+{letter} ctrl+{letter} command+{letter}"));
    } else if has_alt {
        parts.push(format!("alt+{letter} opt+{letter} option+{letter}"));
    } else if has_shift {
        parts.push(format!("shift+{letter}"));
    }
    parts.join(" ")
}

fn shortcut_search_text(entry: &KeybindingEntry) -> String {
    let key_blob = entry
        .keys
        .iter()
        .map(|key| key_search_aliases(key))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "{} {} {} {} {}",
        entry.action_name,
        entry.description,
        entry.context,
        entry.keys.join("+"),
        key_blob,
    )
    .to_lowercase()
}

fn entry_matches(entry: &KeybindingEntry, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    shortcut_search_text(entry).contains(&query)
}

fn filter_categories(query: &str, categories: &[KeybindingCategory]) -> Vec<KeybindingCategory> {
    categories
        .iter()
        .filter_map(|category| {
            let entries: Vec<KeybindingEntry> = category
                .entries
                .iter()
                .filter(|entry| entry_matches(entry, query))
                .cloned()
                .collect();
            if entries.is_empty() {
                None
            } else {
                Some(KeybindingCategory {
                    title: category.title.clone(),
                    entries,
                })
            }
        })
        .collect()
}

pub struct KeybindingsPage {
    pub filter_query: String,
    pub search_input: Signal<String>,
    /// The derived catalog. The GPUI client cached it in a global keyed off
    /// the live keymap; zgx has no global store, so the owner builds it once
    /// and passes it in.
    pub categories: Rc<[KeybindingCategory]>,
}

fn key_chip(key: &str) -> View {
    div()
        .px(6.)
        .py(2.)
        .rounded(5.)
        .border(1.)
        .border_color(t("console.border"))
        .bg(t("console.surface"))
        .child(
            text(key.to_string())
                .text_size(11.5)
                .text_color(t("console.text")),
        )
}

impl KeybindingsPage {
    pub fn view(&self) -> View {
        let categories: Vec<KeybindingCategory> = if self.filter_query.trim().is_empty() {
            (*self.categories).to_vec()
        } else {
            filter_categories(&self.filter_query, &self.categories)
        };
        let is_empty = categories.is_empty();

        let mut content = column()
            .gap(16.)
            .child(
                column()
                    .gap(4.)
                    .child(
                        text("Keyboard Shortcuts")
                            .text_size(16.)
                            .font_weight(600)
                            .text_color(t("console.text")),
                    )
                    .child(
                        text(
                            "Every shortcut registered in the app, grouped by surface. Read-only.",
                        )
                        .text_size(12.5)
                        .text_color(t("console.text_secondary")),
                    ),
            )
            .child(
                row()
                    .items_center()
                    .gap(6.)
                    .h(30.)
                    .px(8.)
                    .rounded(7.)
                    .border(1.)
                    .border_color(border_strong())
                    .bg(inset())
                    .child(
                        row()
                            .text_color(t("console.text_ghost"))
                            .child(app_icon(IconName::Search, 13.)),
                    )
                    .child(
                        text_input("Shortcut filter", self.search_input.clone())
                            .grow()
                            .min_w(0.)
                            .text_size(12.)
                            .text_color(t("console.text")),
                    ),
            );

        if is_empty {
            content = content.child(
                column()
                    .p(32.)
                    .rounded(8.)
                    .border(1.)
                    .border_color(t("console.border"))
                    .bg(t("console.surface"))
                    .items_center()
                    .justify_center()
                    .gap(8.)
                    .child(
                        row()
                            .text_color(t("console.text_ghost"))
                            .child(app_icon(IconName::Search, 24.)),
                    )
                    .child(
                        text("No shortcuts match this filter.")
                            .text_size(13.)
                            .text_color(t("console.text_secondary")),
                    ),
            );
        } else {
            for category in &categories {
                content = content.child(
                    column()
                        .gap(2.)
                        .child(
                            text(category.title.clone())
                                .text_size(12.)
                                .font_weight(600)
                                .text_color(t("console.text_secondary")),
                        )
                        .child(
                            column()
                                .px(12.)
                                .rounded(8.)
                                .border(1.)
                                .border_color(t("console.border"))
                                .bg(t("console.raised"))
                                .children(category.entries.iter().enumerate().flat_map(
                                    |(index, entry)| {
                                        let mut items = Vec::new();
                                        // zgx styles no per-side borders, so
                                        // the GPUI row separators are thin
                                        // divider divs between rows.
                                        if index > 0 {
                                            items
                                                .push(div().w_full().h(1.).bg(t("console.border")));
                                        }
                                        items.push(self.entry_row(entry));
                                        items
                                    },
                                )),
                        ),
                );
            }
        }

        content
    }

    fn entry_row(&self, entry: &KeybindingEntry) -> View {
        row()
            .py(7.)
            .items_center()
            .justify_between()
            .gap(12.)
            .child(
                column()
                    .gap(2.)
                    .min_w(0.)
                    .grow()
                    .child(
                        text(entry.description.clone())
                            .text_size(13.)
                            .text_color(t("console.text"))
                            .truncate(),
                    )
                    .child(
                        text(format!("{} · {}", entry.action_name, entry.context))
                            .text_size(11.)
                            .text_color(t("console.text_tertiary")),
                    ),
            )
            .child(
                row()
                    .items_center()
                    .gap(4.)
                    .children(entry.keys.iter().map(|key| key_chip(key))),
            )
    }
}
