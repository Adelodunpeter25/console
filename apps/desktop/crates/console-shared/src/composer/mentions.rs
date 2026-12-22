use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerMention {
    pub range: Range<usize>,
    /// Full path sent to the agent.
    pub path: String,
    /// Filename shown in the chip (may differ from path).
    pub label: String,
}

/// A chip whose backing upload has not resolved yet. An [`Uploading`](Self::Uploading)
/// chip paints with a spinner and keeps its placeholder path out of the
/// prompt; a [`Failed`](Self::Failed) chip paints red until the user removes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MentionChipStatus {
    Uploading,
    Failed,
}

/// `path` prefix marking a mention as a skill chip rather than a file. A skill
/// rides the same range bookkeeping as a file mention (atomic delete, edit
/// tracking, draft persistence); only what it sends and how it paints differ.
pub const SKILL_PATH_PREFIX: &str = "skill:";

/// `path` prefix marking a mention as a chat-reference chip rather than a
/// file. The chip's text is the `$slug` the server parses; the slug rides
/// in the path so the chip survives as a confirmed mention.
pub const CHAT_PATH_PREFIX: &str = "chat:";

/// `path` prefix marking a mention as an image chip. The chip's text is the
/// `[Image N]` marker the model reads; N is the 1-based position of the
/// matching attachment, so the marker travels with the prompt text and the
/// images keep their order.
pub const IMAGE_PATH_PREFIX: &str = "image:";

/// Path prefix marking a mention as a model reference chip. The chip text
/// is the #model-id the server resolves across every configured provider.
pub const MODEL_PATH_PREFIX: &str = "model:";

impl ComposerMention {
    /// An image chip over `range`, whose text is `[Image <number>]`.
    pub fn image(range: Range<usize>, number: usize) -> Self {
        Self {
            range,
            path: format!("{IMAGE_PATH_PREFIX}{number}"),
            label: format!("[Image {number}]"),
        }
    }

    pub fn is_image(&self) -> bool {
        self.path.starts_with(IMAGE_PATH_PREFIX)
    }

    /// Insert an accepted model reference as an inline chip. The provider
    /// rides in the path so the chip can paint its icon; the visible label
    /// stays the #model-id the server resolves.
    pub fn model(range: Range<usize>, provider: Option<&str>, model_id: &str) -> Self {
        Self {
            range,
            path: match provider {
                Some(provider) => format!("{MODEL_PATH_PREFIX}{provider}:{model_id}"),
                None => format!("{MODEL_PATH_PREFIX}{model_id}"),
            },
            label: format!("#{model_id}"),
        }
    }

    pub fn is_model(&self) -> bool {
        self.path.starts_with(MODEL_PATH_PREFIX)
    }

    /// Provider and model id carried by a model chip.
    pub fn model_parts(&self) -> Option<(&str, &str)> {
        let rest = self.path.strip_prefix(MODEL_PATH_PREFIX)?;
        match rest.split_once(':') {
            Some((provider, model_id)) => Some((provider, model_id)),
            None => Some(("", rest)),
        }
    }

    /// The 1-based attachment number, when this is an image chip.
    pub fn image_number(&self) -> Option<usize> {
        self.path.strip_prefix(IMAGE_PATH_PREFIX)?.parse().ok()
    }

    /// A skill chip over `range`, whose text is `/<name>`.
    pub fn skill(range: Range<usize>, name: &str) -> Self {
        Self {
            range,
            path: format!("{SKILL_PATH_PREFIX}{name}"),
            label: format!("/{name}"),
        }
    }

    pub fn is_skill(&self) -> bool {
        self.path.starts_with(SKILL_PATH_PREFIX)
    }

    /// A chat chip over `range`, whose text is `$<slug>`.
    pub fn chat(range: Range<usize>, slug: &str) -> Self {
        Self {
            range,
            path: format!("{CHAT_PATH_PREFIX}{slug}"),
            label: format!("${slug}"),
        }
    }

    pub fn is_chat(&self) -> bool {
        self.path.starts_with(CHAT_PATH_PREFIX)
    }
}

/// A `$slug` chat reference found in text; `range` covers the `$` and every
/// ref character after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatRef {
    pub range: Range<usize>,
    pub slug: String,
}

/// Find `$ref` tokens the way the server's `ParseDollarRefs` does (shared
/// cases live in `proto/testdata/session/chat_refs.json`): a `$` at the start
/// or after whitespace or opening punctuation, then ASCII letters, digits,
/// `-` or `_`. Edge dashes/underscores are trimmed from the slug, and a
/// digit-led token only counts when it looks like an id (contains `-`, at
/// least 8 long), so prices stay plain text. Repeats are all returned.
pub fn parse_chat_refs(text: &str) -> Vec<ChatRef> {
    let mut refs = Vec::new();
    for (i, _) in text.match_indices('$') {
        let boundary = text[..i]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || "([{\"'<".contains(c));
        if !boundary {
            continue;
        }
        let rest = &text[i + 1..];
        let mut len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(rest.len());
        // Multi-word titles: `$Agent Control` -- keep consuming
        // single-space-separated ref words, mirroring the server.
        loop {
            let tail = &rest[len..];
            if tail.len() > 1
                && tail.starts_with(' ')
                && tail[1..]
                    .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                let word_len = tail[1..]
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                    .unwrap_or(tail.len() - 1);
                len += 1 + word_len;
                continue;
            }
            break;
        }
        let slug = rest[..len].trim_matches(['-', '_', ' ']);
        let digit_led = slug.starts_with(|c: char| c.is_ascii_digit());
        if slug.is_empty() || (digit_led && !(slug.contains('-') && slug.len() >= 8)) {
            continue;
        }
        refs.push(ChatRef {
            range: i..i + 1 + len,
            slug: slug.to_string(),
        });
    }
    refs
}

/// Paths of the file mentions only: skills, chat refs and image markers are
/// text the agent reads, not context files to attach.
pub fn context_file_paths(mentions: &[ComposerMention]) -> Vec<String> {
    mentions
        .iter()
        .filter(|mention| {
            !mention.is_skill() && !mention.is_chat() && !mention.is_image() && !mention.is_model()
        })
        .map(|mention| mention.path.clone())
        .collect()
}

/// Every mention's path, skills and chat refs included, as sent with a prompt
/// so the sent message can redraw them as chips. The server keeps the
/// prefixed entries out of the agent-facing text.
pub fn submitted_mention_paths(mentions: &[ComposerMention]) -> Vec<String> {
    mentions
        .iter()
        .map(|mention| mention.path.clone())
        .collect()
}

/// The text a mention path shows as a chip: `/name` for skills, `$slug` for
/// chat refs, the basename for files.
pub fn mention_label(path: &str) -> String {
    if let Some(name) = path.strip_prefix(SKILL_PATH_PREFIX) {
        format!("/{name}")
    } else if let Some(slug) = path.strip_prefix(CHAT_PATH_PREFIX) {
        format!("${slug}")
    } else if let Some(number) = path.strip_prefix(IMAGE_PATH_PREFIX) {
        format!("[Image {number}]")
    } else if let Some(model) = path.strip_prefix(MODEL_PATH_PREFIX) {
        format!("#{}", model.split_once(':').map_or(model, |(_, id)| id))
    } else {
        let clean = path.trim_end_matches(['/', '\\']);
        std::path::Path::new(clean)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(clean)
            .to_string()
    }
}

pub fn adjust_mentions(
    mentions: &mut Vec<ComposerMention>,
    edit_range: &Range<usize>,
    new_text_len: usize,
) {
    let old_len = edit_range.len();
    let delta = (new_text_len as isize) - (old_len as isize);
    let mut kept = Vec::with_capacity(mentions.len());

    for mut mention in mentions.drain(..) {
        if edit_range.end <= mention.range.start {
            let start = ((mention.range.start as isize) + delta).max(0) as usize;
            let end = ((mention.range.end as isize) + delta).max(0) as usize;
            mention.range = start..end;
            kept.push(mention);
        } else if edit_range.start >= mention.range.end {
            kept.push(mention);
        }
    }
    *mentions = kept;
}

pub fn reconcile_mentions(mentions: &mut Vec<ComposerMention>, content: &str) {
    mentions.retain(|m| {
        if m.range.end > content.len() || m.range.start >= m.range.end {
            return false;
        }
        if !content.is_char_boundary(m.range.start) || !content.is_char_boundary(m.range.end) {
            return false;
        }
        content.get(m.range.clone()) == Some(m.label.as_str())
    });
    mentions.sort_by_key(|m| m.range.start);
    mentions.dedup_by(|a, b| a.range == b.range);
}

/// Rebuild mention ranges by locating each context-file's basename as a
/// whitespace-delimited token in `content`. Used when text and paths are
/// known but editor ranges are not — prompt-history recall and queued-prompt
/// restore both start from just `(text, paths)`.
pub fn mentions_from_context_files(
    content: &str,
    context_files: &[String],
) -> Vec<ComposerMention> {
    let mut mentions = Vec::new();
    let mut search_from = 0;
    for path in context_files {
        let label = mention_label(path);
        let Some(relative_start) = content[search_from..].find(&label) else {
            continue;
        };
        let start = search_from + relative_start;
        let end = start + label.len();
        let before_ok = start == 0
            || content[..start]
                .chars()
                .next_back()
                .is_some_and(|character| character.is_whitespace());
        let after_ok = end >= content.len()
            || content[end..]
                .chars()
                .next()
                .is_some_and(|character| character.is_whitespace());
        if before_ok && after_ok {
            mentions.push(ComposerMention {
                range: start..end,
                path: path.clone(),
                label,
            });
            search_from = end;
        }
    }
    mentions
}
