//! Shrinks pictures before they are uploaded. Models scale anything larger
//! down anyway, and a full-size photo can take minutes on a slow network.

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::io::Cursor;

const MAX_SIDE: usize = 2000;
const MAX_BYTES: usize = 1_500_000;
/// Decoding needs the whole picture in memory; past this it is sent as it is.
const MAX_PIXELS: usize = 100_000_000;
const JPEG_QUALITY: u8 = 85;

/// Whether [`shrink_image`] would do any work, which belongs off the UI thread.
pub fn needs_shrinking(bytes: &[u8], mime_type: &str) -> bool {
    still_format(bytes, mime_type).is_some()
        && imagesize::blob_size(bytes).is_ok_and(|size| {
            size.width.saturating_mul(size.height) <= MAX_PIXELS
                && (size.width.max(size.height) > MAX_SIDE || bytes.len() > MAX_BYTES)
        })
}

/// The picture to upload and its MIME type: a smaller copy, or the original
/// when it is small enough, animated, unreadable, or would not get smaller.
pub fn shrink_image(bytes: Vec<u8>, mime_type: &str) -> (Vec<u8>, String) {
    match smaller_copy(&bytes, mime_type) {
        Some((small, mime)) if small.len() < bytes.len() => (small, mime.to_string()),
        _ => (bytes, mime_type.to_string()),
    }
}

/// The format of a picture that can be re-encoded without losing frames.
fn still_format(bytes: &[u8], mime_type: &str) -> Option<ImageFormat> {
    match mime_type {
        "image/jpeg" => Some(ImageFormat::Jpeg),
        "image/png" => {
            let animated = bytes
                .windows(4)
                .take_while(|chunk| *chunk != b"IDAT")
                .any(|chunk| chunk == b"acTL");
            (!animated).then_some(ImageFormat::Png)
        }
        "image/webp" => {
            let animated = bytes.windows(4).take(64).any(|chunk| chunk == b"ANIM");
            (!animated).then_some(ImageFormat::WebP)
        }
        _ => None,
    }
}

fn smaller_copy(bytes: &[u8], mime_type: &str) -> Option<(Vec<u8>, &'static str)> {
    if !needs_shrinking(bytes, mime_type) {
        return None;
    }
    let format = still_format(bytes, mime_type)?;
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .ok()?;
    // Re-encoding drops the EXIF tag that turns a phone photo upright.
    let orientation = decoder.orientation().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(orientation);
    let side = MAX_SIDE as u32;
    if picture.width().max(picture.height()) > side {
        picture = picture.resize(side, side, FilterType::Triangle);
    }

    let transparent =
        picture.color().has_alpha() && picture.to_rgba8().pixels().any(|pixel| pixel[3] < 255);
    let mut out = Vec::new();
    if transparent {
        picture
            .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
            .ok()?;
        return Some((out, "image/png"));
    }
    DynamicImage::ImageRgb8(picture.to_rgb8())
        .write_with_encoder(JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY))
        .ok()?;
    Some((out, "image/jpeg"))
}
