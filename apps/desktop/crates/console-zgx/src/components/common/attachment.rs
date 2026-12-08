use super::*;

/// Decode an attachment's base64 payload into a renderable zgx image. Returns
/// `None` when the payload is empty or undecodable. (GPUI needed an explicit
/// `ImageFormat`; zgx sniffs the format from the bytes.)
pub fn attachment_image(attachment: &ImageAttachment) -> Option<Arc<zgx::image::ImageData>> {
    let bytes = decode_base64(&attachment.data)?;
    let (width, height) = image_dimensions(&bytes)?;
    zgx::image::ImageData::new(width, height, bytes.into_boxed_slice())
        .ok()
        .map(Arc::new)
}

/// Intrinsic pixel size of an inline attachment, for callers that must size a
/// container to the picture's aspect ratio. `None` when undecodable.
pub fn attachment_dimensions(attachment: &ImageAttachment) -> Option<(u32, u32)> {
    let bytes = decode_base64(&attachment.data)?;
    image_dimensions(&bytes)
}

/// Minimal standard base64 decoder. The GPUI port leaned on the `base64`
/// crate, which this crate does not depend on; the payload is small and the
/// alphabet fixed, so this keeps the dependency out.
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u32> {
        match byte {
            b'A'..=b'Z' => Some((byte - b'A') as u32),
            b'a'..=b'z' => Some((byte - b'a') as u32 + 26),
            b'0'..=b'9' => Some((byte - b'0') as u32 + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for byte in input.bytes() {
        if byte.is_ascii_whitespace() || byte == b'=' {
            continue;
        }
        acc = (acc << 6) | value(byte)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Intrinsic pixel dimensions of a PNG or JPEG buffer, matching the GPUI
/// crate's `image_dimensions` helper. `None` for other formats.
pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() > 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        let read = |offset: usize| {
            u32::from_be_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ])
        };
        return Some((read(16), read(20)));
    }
    if bytes.len() > 9 && &bytes[..2] == b"\xff\xd8" {
        // Walk JPEG segments for the Start Of Frame marker.
        let mut index = 2;
        while index + 9 < bytes.len() {
            if bytes[index] != 0xFF {
                index += 1;
                continue;
            }
            let marker = bytes[index + 1];
            let length = u16::from_be_bytes([bytes[index + 2], bytes[index + 3]]) as usize;
            let is_sof = (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker);
            if is_sof {
                let height = u16::from_be_bytes([bytes[index + 5], bytes[index + 6]]) as u32;
                let width = u16::from_be_bytes([bytes[index + 7], bytes[index + 8]]) as u32;
                return Some((width, height));
            }
            index += 2 + length;
        }
    }
    None
}
