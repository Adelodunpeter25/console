//! Composer trigger detection shared by the desktop UI and mobile client.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComposerTriggerKind {
    Slash,
    File,
    Chat,
    Model,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ComposerTrigger {
    pub kind: ComposerTriggerKind,
    /// Byte offset of the `/`, `$` or `@` that starts the trigger.
    pub start: usize,
    /// Text after the trigger character.
    pub query: String,
}

/// Detect the trigger immediately before `cursor`. Slash, `$` and `@`
/// triggers need a boundary before them so prose and URLs do not open the
/// suggestion popup.
pub fn detect_trigger(text: &str, cursor: usize) -> Option<ComposerTrigger> {
    let cursor = cursor.min(text.len());
    if !text.is_char_boundary(cursor) {
        return None;
    }
    let before = &text[..cursor];

    if let Some(slash) = before.char_indices().rev().find_map(|(index, character)| {
        (character == '/'
            && (index == 0
                || before[..index]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace)))
        .then_some(index)
    }) {
        let query_start = slash + 1;
        if text.is_char_boundary(query_start) {
            let query = &text[query_start..cursor];
            if query.chars().all(valid_command_character) {
                return Some(ComposerTrigger {
                    kind: ComposerTriggerKind::Slash,
                    start: slash,
                    query: query.to_owned(),
                });
            }
        }
    }

    if let Some(dollar) = before
        .char_indices()
        .rev()
        .find_map(|(index, character)| (character == '$').then_some(index))
    {
        let previous = before[..dollar].chars().next_back();
        let query = &text[dollar + 1..cursor];
        let boundary = previous.is_none()
            || previous.is_some_and(|c| c.is_whitespace() || "([{<\"'".contains(c));
        if boundary
            && query.chars().all(valid_ref_search_character)
            // A trailing space ends the ref token: it closes the popup after a
            // picked `$slug ` insertion instead of re-triggering on the app's
            // own text, and the popup reopens on the next keystroke.
            && !query.ends_with(' ')
            && !(query.trim().chars().all(|c| c.is_ascii_digit()) && !query.trim().is_empty())
        {
            return Some(ComposerTrigger {
                kind: ComposerTriggerKind::Chat,
                start: dollar,
                query: query.to_owned(),
            });
        }
    }

    if let Some(hash) = before
        .char_indices()
        .rev()
        .find_map(|(index, character)| (character == '#').then_some(index))
    {
        let previous = before[..hash].chars().next_back();
        let query = &text[hash + 1..cursor];
        if (previous.is_none() || previous.is_some_and(char::is_whitespace))
            && query.chars().all(valid_model_character)
        {
            return Some(ComposerTrigger {
                kind: ComposerTriggerKind::Model,
                start: hash,
                query: query.to_owned(),
            });
        }
    }

    let at_start = before
        .char_indices()
        .rev()
        .find_map(|(index, character)| (character == '@').then_some(index))?;
    let previous = before[..at_start].chars().next_back();
    let query = &text[at_start + 1..cursor];
    if (previous.is_none() || previous.is_some_and(char::is_whitespace))
        && query.chars().all(valid_file_character)
    {
        return Some(ComposerTrigger {
            kind: ComposerTriggerKind::File,
            start: at_start,
            query: query.to_owned(),
        });
    }

    None
}

fn valid_command_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | ':')
}

fn valid_ref_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
}

/// `$` search text: ref characters plus spaces, so a multi-word title can
/// be typed as-is (`$Agent Control`) and matched by slugifying the query.
fn valid_ref_search_character(character: char) -> bool {
    valid_ref_character(character) || character == ' '
}

fn valid_file_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.' | '/')
}

fn valid_model_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
}

/// Chat-title slug, mirroring the server's SlugifyTitle: lowercase, every run
/// of non-letters/digits collapsed to one `-`, trimmed.
pub fn slugify_title(title: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for character in title.to_lowercase().chars() {
        if character.is_alphanumeric() {
            out.push(character);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_owned()
}
