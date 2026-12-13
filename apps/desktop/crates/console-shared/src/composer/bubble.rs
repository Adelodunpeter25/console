//! Resolve the file paths attached to a message against its visible text.
//!
//! The result keeps one flat string and byte ranges over it, so the platform
//! UI can paint chips without reflowing text around separate elements.

use std::path::Path;

use super::mentions::{ComposerMention, mention_label, parse_chat_refs};

pub fn resolve(
    content: &str,
    context_files: &[String],
    include_at_needles: bool,
) -> (String, Vec<ComposerMention>) {
    let mut pills: Vec<(String, String)> = Vec::new();
    let mut paste_paths: Vec<String> = Vec::new();
    for path in context_files {
        if is_paste_path(path) {
            paste_paths.push(path.clone());
        } else {
            let label = mention_label(path);
            pills.push((label.clone(), path.clone()));
            pills.push((path.clone(), path.clone()));
            if include_at_needles {
                // Mobile-sent prompts keep `@path` in their text; matching it
                // here dedupes it against the same context file.
                pills.push((format!("@{path}"), path.clone()));
                pills.push((format!("@{label}"), path.clone()));
            }
        }
    }
    if include_at_needles {
        for path in at_mention_paths(content) {
            pills.push((path.clone(), path.clone()));
            pills.push((format!("@{path}"), path));
        }
    }
    if pills.is_empty() && paste_paths.is_empty() {
        return (content.to_owned(), Vec::new());
    }

    let mut next_paste = 0;
    let mut text = String::new();
    let mut mentions = Vec::new();
    let mut remaining = content;

    while !remaining.is_empty() {
        let mut earliest: Option<(usize, usize, usize)> = None; // start, end, pill index
        let mut earliest_paste: Option<(usize, usize)> = None;
        if next_paste < paste_paths.len() {
            earliest_paste = find_paste_label(remaining);
        }
        for (index, (needle, _)) in pills.iter().enumerate() {
            if needle.is_empty() {
                continue;
            }
            let Some(pos) = remaining.find(needle.as_str()) else {
                continue;
            };
            let before_ok = pos == 0
                || remaining[..pos]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace);
            let after_pos = pos + needle.len();
            let after_ok = after_pos >= remaining.len()
                || remaining[after_pos..]
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace);
            if before_ok && after_ok {
                // Prefer the earliest match; at the same position the longer
                // needle wins so a full path beats its bare filename.
                let better = earliest.is_none_or(|(start, end, _)| {
                    pos < start || (pos == start && after_pos - pos > end - start)
                });
                if better {
                    earliest = Some((pos, after_pos, index));
                }
                break;
            }
        }

        if let Some((start, end)) = earliest_paste
            && earliest.is_none_or(|(pill_start, _, _)| start < pill_start)
        {
            push_prefix(&mut text, &remaining[..start]);
            let label = &remaining[start..end];
            let mention_start = text.len();
            text.push_str(label);
            mentions.push(ComposerMention {
                range: mention_start..text.len(),
                path: paste_paths[next_paste].clone(),
                label: label.to_owned(),
            });
            next_paste += 1;
            remaining = &remaining[end..];
            if remaining.starts_with("  ") {
                remaining = remaining.trim_start_matches(' ');
                if !remaining.is_empty() {
                    text.push(' ');
                }
            }
            continue;
        }

        match earliest {
            None => {
                text.push_str(remaining);
                break;
            }
            Some((start, end, index)) => {
                push_prefix(&mut text, &remaining[..start]);
                let (needle, path) = &pills[index];
                let label = if needle.starts_with('@') {
                    mention_label(path)
                } else {
                    needle.clone()
                };
                let mention_start = text.len();
                text.push_str(&label);
                mentions.push(ComposerMention {
                    range: mention_start..text.len(),
                    path: path.clone(),
                    label,
                });
                remaining = &remaining[end..];
                if remaining.starts_with("  ") {
                    remaining = remaining.trim_start_matches(' ');
                    if !remaining.is_empty() {
                        text.push(' ');
                    }
                }
            }
        }
    }

    add_chat_ref_mentions(&text, &mut mentions);
    add_model_ref_mentions(&text, &mut mentions);
    (text, mentions)
}

fn push_prefix(text: &mut String, prefix: &str) {
    if prefix.is_empty() {
        return;
    }
    if prefix.chars().all(char::is_whitespace) && text.is_empty() {
        // A mention at the start of the message drops leading whitespace.
    } else if prefix.ends_with(|c: char| c.is_whitespace()) {
        let trimmed = prefix.trim_end_matches(' ');
        text.push_str(trimmed);
        if !text.is_empty() && !text.ends_with('\n') {
            text.push(' ');
        }
    } else {
        text.push_str(prefix);
    }
}

/// Next `pasted <N> lines` label in `remaining`, over its byte range.
fn find_paste_label(remaining: &str) -> Option<(usize, usize)> {
    const PREFIX: &str = "pasted ";
    let mut from = 0;
    loop {
        let relative = remaining[from..].find(PREFIX)?;
        let start = from + relative;
        let before_ok = start == 0
            || remaining[..start]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace);
        let mut end = start + PREFIX.len();
        let digits = remaining[end..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == ',')
            .map(char::len_utf8)
            .sum::<usize>();
        end += digits;
        if before_ok
            && digits > 0
            && remaining[end..].starts_with(" lines")
            && (end + " lines".len() >= remaining.len()
                || remaining[end + " lines".len()..]
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace))
        {
            return Some((start, end + " lines".len()));
        }
        from = start + PREFIX.len();
    }
}

fn is_paste_path(path: &str) -> bool {
    path.contains("/pastes/")
        || Path::new(path).file_name().is_some_and(|name| {
            name.to_str()
                .is_some_and(|name| name.starts_with("pasted-"))
        })
}

fn at_mention_paths(content: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for (index, character) in content.char_indices() {
        if character != '@'
            || index > 0
                && !content[..index]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace)
        {
            continue;
        }
        let start = index + 1;
        let len = content[start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/')))
            .unwrap_or(content.len() - start);
        if len > 0 {
            paths.push(content[start..start + len].to_owned());
        }
    }
    paths
}

fn add_model_ref_mentions(text: &str, mentions: &mut Vec<ComposerMention>) {
    for word in text.split_whitespace() {
        let Some(id) = word.strip_prefix('#') else {
            continue;
        };
        // A digit-only id is usually a number or IP address from tool output,
        // not a model reference. Catalog ids always contain a letter.
        if id.is_empty()
            || !id.chars().any(|c| c.is_ascii_alphabetic())
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            continue;
        }
        let start = text.find(word).unwrap_or(0);
        let range = start..start + word.len();
        if mentions
            .iter()
            .any(|m| m.range.start < range.end && m.range.end > range.start)
        {
            continue;
        }
        mentions.push(ComposerMention::model(range, None, id));
    }
}

fn add_chat_ref_mentions(text: &str, mentions: &mut Vec<ComposerMention>) {
    let found: Vec<_> = parse_chat_refs(text)
        .into_iter()
        .filter(|found| {
            mentions
                .iter()
                .all(|m| m.range.end <= found.range.start || m.range.start >= found.range.end)
        })
        .map(|found| ComposerMention {
            range: found.range,
            path: format!("chat:{}", found.slug),
            label: format!("${}", found.slug),
        })
        .collect();
    mentions.extend(found);
}
