//! Модель содержимого буфера обмена и хеширование.
//!
//! Здесь два разных хеша, и путать их нельзя:
//!
//! * [`ClipboardContent::content_hash`] — SHA-256 по *каноническому* представлению
//!   того, что уходит в сеть (`contentHash` в протоколе). Реализация — в
//!   `eco-protocol` (единая для всего Rust-кода, сверена с TypeScript
//!   через `fixtures/protocol/hash-vectors.json`).
//! * [`Fingerprint`] — быстрый локальный xxh3 по *сырым* данным ОС (RGBA-пиксели,
//!   а не PNG). Нужен только watcher'у, чтобы понять «изменился ли буфер»,
//!   не кодируя PNG на каждом тике.

use eco_protocol::clipboard::Representation;
#[cfg(feature = "system")]
use xxhash_rust::xxh3::Xxh3;

/// MIME-типы протокола (реэкспорт из `eco-protocol`).
pub use eco_protocol::ClipboardMime as MimeType;

/// Изображение в формате передачи (PNG) с размерами — чтобы UI мог показать
/// превью/размер, не декодируя картинку.
#[derive(Clone, PartialEq, Eq)]
pub struct PngImage {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl std::fmt::Debug for PngImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Не печатаем мегабайты байтов в логах.
        f.debug_struct("PngImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("png_len", &self.png.len())
            .finish()
    }
}

/// Снимок буфера обмена. Одновременно может присутствовать несколько
/// представлений одного и того же контента (например, браузер кладёт и
/// `text/html`, и `text/plain`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClipboardContent {
    pub text: Option<String>,
    pub html: Option<String>,
    pub image: Option<PngImage>,
}

impl ClipboardContent {
    pub fn text(text: impl Into<String>) -> Self {
        Self { text: Some(text.into()), ..Default::default() }
    }

    pub fn html(html: impl Into<String>, alt_text: Option<String>) -> Self {
        Self { html: Some(html.into()), text: alt_text, ..Default::default() }
    }

    pub fn image(image: PngImage) -> Self {
        Self { image: Some(image), ..Default::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.html.is_none() && self.image.is_none()
    }

    /// Представления в каноническом порядке (по возрастанию MIME-строки) —
    /// ровно в том виде, в каком они попадают в `CLIPBOARD_UPDATE.items`.
    pub fn representations(&self) -> Vec<(MimeType, &[u8])> {
        let mut reps = Vec::with_capacity(3);
        if let Some(img) = &self.image {
            reps.push((MimeType::ImagePng, img.png.as_slice()));
        }
        if let Some(html) = &self.html {
            reps.push((MimeType::TextHtml, html.as_bytes()));
        }
        if let Some(text) = &self.text {
            reps.push((MimeType::TextPlain, text.as_bytes()));
        }
        reps.sort_by_key(|(mime, _)| mime.as_str());
        reps
    }

    /// `contentHash` протокола: lowercase-hex SHA-256 от
    ///
    /// ```text
    /// для каждого представления, отсортированного по MIME (ASCII):
    ///     mime (UTF-8) || 0x00 || u64_be(len(data)) || data
    /// ```
    ///
    /// Длина в фиксированном формате исключает коллизии на стыках полей.
    pub fn content_hash(&self) -> String {
        eco_protocol::hash::content_hash(self.representations()).into()
    }

    /// Представления для `eco_protocol::clipboard::build_clipboard_update`.
    pub fn into_representations(self) -> Vec<Representation> {
        let mut reps = Vec::with_capacity(3);
        if let Some(img) = self.image {
            reps.push(Representation { mime: MimeType::ImagePng, bytes: img.png });
        }
        if let Some(html) = self.html {
            reps.push(Representation { mime: MimeType::TextHtml, bytes: html.into_bytes() });
        }
        if let Some(text) = self.text {
            reps.push(Representation { mime: MimeType::TextPlain, bytes: text.into_bytes() });
        }
        reps
    }

    /// Обратное преобразование (данные, пришедшие из сети). Невалидный UTF-8
    /// в текстовых представлениях и PNG без корректного заголовка отбрасываются.
    pub fn from_representations(reps: impl IntoIterator<Item = Representation>) -> Self {
        let mut content = Self::default();
        for rep in reps {
            match rep.mime {
                MimeType::TextPlain => content.text = String::from_utf8(rep.bytes).ok(),
                MimeType::TextHtml => content.html = String::from_utf8(rep.bytes).ok(),
                MimeType::ImagePng => {
                    content.image = crate::image::png_dimensions(&rep.bytes)
                        .map(|(width, height)| PngImage { png: rep.bytes, width, height });
                }
            }
        }
        content
    }

    /// Суммарный размер полезной нагрузки в байтах (до base64).
    pub fn byte_len(&self) -> usize {
        self.representations().iter().map(|(_, d)| d.len()).sum()
    }
}

/// Локальный отпечаток сырого содержимого. `None`-части (нет текста / нет
/// картинки) тоже учитываются, поэтому «текст пропал» — это изменение.
///
/// Нужен только watcher'у: без системного буфера сравнивать нечего.
#[cfg(feature = "system")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Fingerprint {
    /// Текст + HTML (читаются дёшево на всех платформах).
    pub text: u64,
    /// Изображение: размеры + RGBA (дорого читать на Linux, поэтому отдельно).
    pub image: u64,
}

#[cfg(feature = "system")]
pub(crate) fn fingerprint_text(text: Option<&str>, html: Option<&str>) -> u64 {
    let mut h = Xxh3::new();
    for part in [text, html] {
        match part {
            Some(s) => {
                h.update(&[1]);
                h.update(&(s.len() as u64).to_le_bytes());
                h.update(s.as_bytes());
            }
            None => h.update(&[0]),
        }
    }
    h.digest()
}

#[cfg(feature = "system")]
pub(crate) fn fingerprint_image(image: Option<&arboard::ImageData<'_>>) -> u64 {
    let mut h = Xxh3::new();
    match image {
        Some(img) => {
            h.update(&[1]);
            h.update(&(img.width as u64).to_le_bytes());
            h.update(&(img.height as u64).to_le_bytes());
            h.update(&img.bytes);
        }
        None => h.update(&[0]),
    }
    h.digest()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Проверка, что обёртка передаёт в eco-protocol правильные представления
    /// (сами векторы — в fixtures/protocol/hash-vectors.json).
    #[test]
    fn content_hash_test_vectors() {
        assert_eq!(
            ClipboardContent::text("hello").content_hash(),
            "2a3e3bfb261730896ad1612d6a8c617856ca8fe4dafa1ab903cb22d487b4ee11"
        );
        assert_eq!(
            ClipboardContent::html("<b>Привет</b>, мир", Some("Привет, мир".into())).content_hash(),
            "79abea5ab40c3fc53a4e77816e76a3715c6ff026a0dd850ed5a65352e9b102a0"
        );
        let with_image = ClipboardContent {
            text: Some(String::new()),
            image: Some(PngImage { png: vec![0x89, 0x50, 0x4e, 0x47], width: 1, height: 1 }),
            ..Default::default()
        };
        assert_eq!(
            with_image.content_hash(),
            "7024581d2128b0ec62ea71682af3b9900a3d0b3839e65854babd2032fcb2ae2f"
        );
    }

    #[test]
    fn representations_are_sorted_by_mime() {
        let c = ClipboardContent {
            text: Some("a".into()),
            html: Some("<b>a</b>".into()),
            image: Some(PngImage { png: vec![1, 2, 3], width: 1, height: 1 }),
        };
        let mimes: Vec<_> = c.representations().iter().map(|(m, _)| m.as_str()).collect();
        assert_eq!(mimes, ["image/png", "text/html", "text/plain"]);
    }

    #[cfg(feature = "system")]
    #[test]
    fn representations_roundtrip() {
        let png = crate::image::tests::tiny_png();
        let c = ClipboardContent {
            text: Some("a".into()),
            html: Some("<b>a</b>".into()),
            image: Some(PngImage { png, width: 2, height: 2 }),
        };
        assert_eq!(ClipboardContent::from_representations(c.clone().into_representations()), c);
    }

    #[test]
    fn empty_content_has_stable_hash() {
        // SHA-256 пустой строки.
        assert_eq!(
            ClipboardContent::default().content_hash(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
