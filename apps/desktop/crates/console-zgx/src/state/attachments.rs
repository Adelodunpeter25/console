//! Composer image attachments and large paste uploads.
//!
//! Attachments use the wire-ready `ImageAttachment` shape; decoding files and
//! base64-encoding clipboard bytes stays with the shell, which owns those
//! platform APIs.

use std::collections::HashMap;
use std::path::Path;

use console_core::{ConsoleClient, ImageAttachment, PasteResult};

#[derive(Clone, Debug, Default)]
pub struct AttachmentStore {
    pub by_key: HashMap<String, Vec<ImageAttachment>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChipRange {
    pub first: usize,
    pub count: usize,
    pub rejected: usize,
}

impl AttachmentStore {
    pub fn new() -> Self {
        Self::default()
    }
}

pub fn image_mime_from_path(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => Some("image/png"),
        Some("jpg") | Some("jpeg") => Some("image/jpeg"),
        Some("gif") => Some("image/gif"),
        Some("webp") => Some("image/webp"),
        _ => None,
    }
}

pub fn normalize_mime(mime: &str) -> Option<&'static str> {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => Some("image/png"),
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        _ => None,
    }
}

/// Read a supported image from disk. Unknown extensions and empty or
/// unreadable files are not staged.
pub fn read_image_file(path: &Path) -> Option<(Vec<u8>, &'static str)> {
    let mime = image_mime_from_path(path)?;
    let bytes = std::fs::read(path).ok()?;
    (!bytes.is_empty()).then_some((bytes, mime))
}

pub fn staged<'a>(store: &'a AttachmentStore, key: &str) -> &'a [ImageAttachment] {
    store.by_key.get(key).map(Vec::as_slice).unwrap_or_default()
}

/// Stage images and report the 1-based `[Image N]` chip numbers to insert,
/// so the chip text matches the attachment order.
pub fn stage(store: &mut AttachmentStore, key: &str, items: Vec<ImageAttachment>) -> ChipRange {
    let first = staged(store, key).len() + 1;
    let mut accepted = Vec::with_capacity(items.len());
    let mut rejected = 0;
    for item in items {
        match normalize_mime(&item.mime_type) {
            Some(mime) => accepted.push(ImageAttachment {
                data: item.data,
                mime_type: mime.to_owned(),
            }),
            None => rejected += 1,
        }
    }
    let count = accepted.len();
    if count > 0 {
        store
            .by_key
            .entry(key.to_owned())
            .or_default()
            .extend(accepted);
    }
    ChipRange {
        first,
        count,
        rejected,
    }
}

/// Drop the images whose chips were deleted, highest number first, and
/// return the chip numbers actually removed.
pub fn remove_by_number(store: &mut AttachmentStore, key: &str, numbers: &[usize]) -> Vec<usize> {
    let Some(images) = store.by_key.get_mut(key) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    let mut pending = numbers.to_vec();
    pending.sort_unstable_by(|a, b| b.cmp(a));
    pending.dedup();
    for number in pending {
        if number >= 1 && number <= images.len() {
            images.remove(number - 1);
            removed.push(number);
        }
    }
    if images.is_empty() {
        store.by_key.remove(key);
    }
    removed.sort_unstable();
    removed
}

pub fn remove_at(store: &mut AttachmentStore, key: &str, index: usize) -> Option<ImageAttachment> {
    let images = store.by_key.get_mut(key)?;
    let removed = (index < images.len()).then(|| images.remove(index))?;
    if images.is_empty() {
        store.by_key.remove(key);
    }
    Some(removed)
}

pub fn preview<'a>(
    store: &'a AttachmentStore,
    key: &str,
    index: usize,
) -> Option<&'a ImageAttachment> {
    staged(store, key).get(index)
}

pub fn clear(store: &mut AttachmentStore, key: &str) {
    store.by_key.remove(key);
}

pub async fn upload_paste(
    client: &ConsoleClient,
    session_id: &str,
    text: &str,
) -> Result<PasteResult, String> {
    client
        .runs
        .create_paste(session_id, text)
        .await
        .map_err(|error| error.to_string())
}

pub fn paste_chip_label(result: &PasteResult) -> String {
    let digits = result.lines.to_string();
    let mut grouped = String::new();
    for (index, byte) in digits.bytes().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(byte as char);
    }
    format!("pasted {grouped} lines")
}
