//! Конвертация между сырым RGBA (формат arboard) и PNG (формат передачи).
//!
//! Кодек не зависит от системного буфера и собирается везде: PNG из сети
//! разбирается и на Android. От arboard зависят только тонкие обёртки,
//! превращающие RGBA в его `ImageData` и обратно.

#[cfg(feature = "system")]
use crate::error::ClipboardError;

/// RGBA8 → PNG. Используем `Compression::Fast`: скриншоты 4K кодируются за
/// десятки миллисекунд при приличной степени сжатия (fdeflate).
#[cfg(feature = "system")]
pub(crate) fn encode_rgba(width: u32, height: u32, bytes: &[u8]) -> Result<Vec<u8>, ClipboardError> {
    if width == 0 || height == 0 || bytes.len() != width as usize * height as usize * 4 {
        return Err(ClipboardError::Image("invalid RGBA buffer".into()));
    }

    let mut out = Vec::with_capacity(bytes.len() / 4);
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);

    let mut writer = encoder.write_header().map_err(|e| ClipboardError::Image(e.to_string()))?;
    writer.write_image_data(bytes).map_err(|e| ClipboardError::Image(e.to_string()))?;
    writer.finish().map_err(|e| ClipboardError::Image(e.to_string()))?;
    Ok(out)
}

/// PNG → RGBA8 (ширина, высота, пиксели).
///
/// Любой цветовой формат PNG (палитра, grayscale, 16 бит) нормализуется до
/// 8-битного цвета, а недостающий альфа-канал добавляется вручную.
/// `max_bytes` защищает от «PNG-бомб» из сети.
#[cfg(feature = "system")]
pub(crate) fn decode_rgba(
    png_bytes: &[u8],
    max_bytes: usize,
) -> Result<(u32, u32, Vec<u8>), ClipboardError> {
    let err = |e: png::DecodingError| ClipboardError::Image(e.to_string());

    let mut decoder = png::Decoder::new_with_limits(
        std::io::Cursor::new(png_bytes),
        png::Limits { bytes: max_bytes },
    );
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(err)?;

    let size = reader
        .output_buffer_size()
        .ok_or_else(|| ClipboardError::Image("image too large".into()))?;
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).map_err(err)?;
    buf.truncate(info.buffer_size());

    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => {
            buf.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect()
        }
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        // normalize_to_color8() раскрывает палитру, сюда не попадаем.
        png::ColorType::Indexed => {
            return Err(ClipboardError::Image("unexpected indexed PNG after expansion".into()))
        }
    };

    Ok((info.width, info.height, rgba))
}

/// RGBA arboard → PNG.
#[cfg(feature = "system")]
pub(crate) fn encode_png(img: &arboard::ImageData<'_>) -> Result<Vec<u8>, ClipboardError> {
    encode_rgba(img.width as u32, img.height as u32, &img.bytes)
}

/// PNG (из сети) → RGBA8 для `arboard::Clipboard::set_image`.
#[cfg(feature = "system")]
pub(crate) fn decode_png(
    png_bytes: &[u8],
    max_bytes: usize,
) -> Result<arboard::ImageData<'static>, ClipboardError> {
    let (width, height, rgba) = decode_rgba(png_bytes, max_bytes)?;
    Ok(arboard::ImageData {
        width: width as usize,
        height: height as usize,
        bytes: std::borrow::Cow::Owned(rgba),
    })
}

/// Ширина/высота из IHDR (байты 16..24), без декодирования.
pub(crate) fn png_dimensions(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(png[20..24].try_into().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

#[cfg(all(test, feature = "system"))]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn tiny_png() -> Vec<u8> {
        encode_rgba(2, 2, &[255u8; 2 * 2 * 4]).unwrap()
    }

    #[test]
    fn reads_png_dimensions() {
        assert_eq!(png_dimensions(&tiny_png()), Some((2, 2)));
        assert_eq!(png_dimensions(b"nope"), None);
    }

    #[test]
    fn png_roundtrip_preserves_pixels() {
        let rgba: Vec<u8> = vec![
            255, 0, 0, 255, /**/ 0, 255, 0, 128, //
            0, 0, 255, 0, /*  */ 10, 20, 30, 40,
        ];
        let png = encode_rgba(2, 2, &rgba).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");

        let (w, h, back) = decode_rgba(&png, 1 << 20).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(back, rgba);
    }

    #[test]
    fn rejects_invalid_rgba_buffer() {
        assert!(encode_rgba(2, 2, &[0u8; 3]).is_err());
        assert!(encode_rgba(0, 0, &[]).is_err());
    }

    #[test]
    fn decode_rejects_garbage() {
        assert!(decode_rgba(b"definitely not a png", 1 << 20).is_err());
    }
}
