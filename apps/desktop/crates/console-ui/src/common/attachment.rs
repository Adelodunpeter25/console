//! Helpers for turning base64 [`ImageAttachment`]s into renderable images.
//!
//! gpui's `img()` element loads strings as *resources* — a `data:` URI is
//! treated as a URL and fetched over HTTP, so it never renders. Images must
//! be decoded into `Arc<gpui::Image>` bytes first.

use std::sync::Arc;

use base64::Engine as _;
use console_core::ImageAttachment;

use crate::chat::image::{cached_ref_image, session_image_ref};

/// Decode an attachment's base64 payload into a renderable gpui image.
/// Returns `None` when the MIME type is not a supported image format or the
/// payload is empty/undecodable.
pub fn attachment_image(attachment: &ImageAttachment) -> Option<Arc<gpui::Image>> {
    if let Some(ref_id) = session_image_ref(&attachment.data) {
        return cached_ref_image(ref_id);
    }
    let format = gpui::ImageFormat::from_mime_type(&attachment.mime_type)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&attachment.data)
        .ok()?;
    (!bytes.is_empty()).then(|| Arc::new(gpui::Image::from_bytes(format, bytes)))
}

/// Intrinsic pixel size of an inline attachment, for callers that must size a
/// container to the picture's aspect ratio. `None` when the payload is a
/// fetched ref (its dimensions live in the image cache) or undecodable.
pub fn attachment_dimensions(attachment: &ImageAttachment) -> Option<(u32, u32)> {
    if session_image_ref(&attachment.data).is_some() {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&attachment.data)
        .ok()?;
    crate::image_dimensions(&bytes)
}
