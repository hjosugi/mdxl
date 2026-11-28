//! Files that travel with a document: pictures under `image/`.

/// Pixel size of a PNG, JPEG, GIF, BMP, WebP or SVG image.
pub fn image_size(bytes: &[u8]) -> Option<(f64, f64)> {
    let be32 = |i: usize| {
        bytes
            .get(i..i + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64)
    };
    let le16 = |i: usize| {
        bytes
            .get(i..i + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as f64)
    };
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((be32(16)?, be32(20)?));
    }
    if bytes.starts_with(b"GIF8") {
        return Some((le16(6)?, le16(8)?));
    }
    if bytes.starts_with(b"BM") {
        let w = bytes
            .get(18..22)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))?;
        let h = bytes
            .get(22..26)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))?;
        return Some((w.abs() as f64, h.abs() as f64));
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return match bytes.get(12..16)? {
            b"VP8X" => {
                let w = bytes
                    .get(24..27)
                    .map(|b| u32::from_le_bytes([b[0], b[1], b[2], 0]) + 1)?;
                let h = bytes
                    .get(27..30)
                    .map(|b| u32::from_le_bytes([b[0], b[1], b[2], 0]) + 1)?;
                Some((w as f64, h as f64))
            }
            b"VP8 " => Some((le16(26)? % 16384.0, le16(28)? % 16384.0)),
            _ => None,
        };
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        // Walk JPEG segments to the start-of-frame marker.
        let mut i = 2;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as f64;
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as f64;
                return Some((w, h));
            }
            let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            i += 2 + len.max(2);
        }
        return None;
    }
    let head = std::str::from_utf8(&bytes[..bytes.len().min(2048)]).ok()?;
    if head.contains("<svg") {
        return crate::mermaid::svg_size(&head[head.find("<svg")?..]);
    }
    None
}

/// MIME type from a file name.
pub fn mime(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        _ => "application/octet-stream",
    }
}

/// Standard base64, for embedding images in HTML.
pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// A `data:` URI for an asset.
pub fn data_uri(path: &str, bytes: &[u8]) -> String {
    format!("data:{};base64,{}", mime(path), base64(bytes))
}

/// A file name under `image/` that is not taken yet.
pub fn unique_image_path(taken: &dyn Fn(&str) -> bool, name: &str) -> String {
    let clean: String = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("image.png")
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean = if clean.is_empty() || clean.starts_with('.') {
        format!("image{clean}")
    } else {
        clean
    };
    let (stem, ext) = match clean.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (clean.clone(), String::new()),
    };
    let mut candidate = format!("image/{stem}{ext}");
    let mut n = 2;
    while taken(&candidate) {
        candidate = format!("image/{stem}-{n}{ext}");
        n += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 1, 0x40, 0, 0, 0, 0xF0]);
        assert_eq!(image_size(&png), Some((320.0, 240.0)));
        assert_eq!(
            image_size(b"<svg xmlns=\"x\" width=\"12\" height=\"8.5\"></svg>"),
            Some((12.0, 8.5))
        );
        assert_eq!(
            image_size(b"<svg viewBox=\"0 0 40 30\">"),
            Some((40.0, 30.0))
        );
        assert_eq!(image_size(b"nope"), None);
    }

    #[test]
    fn base64_and_names() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(
            unique_image_path(&|_| false, "C:\\x\\ロゴ 1.png"),
            "image/ロゴ_1.png"
        );
        assert_eq!(
            unique_image_path(&|p| p == "image/a.png", "a.png"),
            "image/a-2.png"
        );
    }
}
