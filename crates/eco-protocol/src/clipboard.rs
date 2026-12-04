//! Сборка и проверка CLIPBOARD_UPDATE (зеркало `clipboard.ts`).

use std::collections::BTreeMap;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;

use crate::constants::CLIPBOARD_INLINE_MAX_BYTES;
use crate::hash::content_hash;
use crate::ids::{DeviceId, TransferId};
use crate::messages::{ClipboardItem, ClipboardUpdatePayload, InlineEncoding};
use crate::types::ClipboardMime;

/// Одно представление содержимого буфера (сырые байты).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Representation {
    pub mime: ClipboardMime,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeferredFile {
    pub file_index: u32,
    pub mime: ClipboardMime,
    pub bytes: Vec<u8>,
}

/// Части, которые не влезли inline и должны уйти через FILE_TRANSFER
/// (`purpose: "clipboard"`, тот же `transfer_id`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeferredParts {
    pub transfer_id: TransferId,
    pub files: Vec<DeferredFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardDraft {
    pub payload: ClipboardUpdatePayload,
    pub deferred: Option<DeferredParts>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BuildError {
    #[error("clipboard content is empty")]
    Empty,
    #[error("{0} representation is not valid UTF-8")]
    InvalidUtf8(&'static str),
}

pub struct BuildOptions {
    pub origin: DeviceId,
    pub captured_at: u64,
    pub sensitive: bool,
    pub inline_max_bytes: usize,
}

impl BuildOptions {
    pub fn new(origin: DeviceId, captured_at: u64) -> Self {
        Self { origin, captured_at, sensitive: false, inline_max_bytes: CLIPBOARD_INLINE_MAX_BYTES }
    }
}

/// Текст получает приоритет на inline; бинарное уходит в передачу, если не влезает.
pub fn build_clipboard_update(
    representations: Vec<Representation>,
    opts: BuildOptions,
) -> Result<ClipboardDraft, BuildError> {
    if representations.is_empty() {
        return Err(BuildError::Empty);
    }
    let content_hash =
        content_hash(representations.iter().map(|r| (r.mime, r.bytes.as_slice())));

    let mut reps = representations;
    reps.sort_by_key(|r| !r.mime.is_text()); // стабильная: текст вперёд

    let mut budget = opts.inline_max_bytes;
    let mut deferred: Option<DeferredParts> = None;
    let mut items = Vec::with_capacity(reps.len());

    for rep in reps {
        let size = rep.bytes.len() as u64;
        if rep.bytes.len() <= budget {
            budget -= rep.bytes.len();
            let (encoding, data) = if rep.mime.is_text() {
                let s = String::from_utf8(rep.bytes)
                    .map_err(|_| BuildError::InvalidUtf8(rep.mime.as_str()))?;
                (InlineEncoding::Utf8, s)
            } else {
                (InlineEncoding::Base64, B64.encode(&rep.bytes))
            };
            items.push(ClipboardItem::Inline { mime: rep.mime, encoding, data, size });
        } else {
            let parts = deferred.get_or_insert_with(|| DeferredParts {
                transfer_id: TransferId::random(),
                files: Vec::new(),
            });
            let file_index = parts.files.len() as u32;
            items.push(ClipboardItem::Transfer {
                mime: rep.mime,
                size,
                transfer_id: parts.transfer_id.clone(),
                file_index,
            });
            parts.files.push(DeferredFile { file_index, mime: rep.mime, bytes: rep.bytes });
        }
    }
    items.sort_by_key(|i| i.mime().as_str());

    Ok(ClipboardDraft {
        payload: ClipboardUpdatePayload {
            content_hash,
            origin: opts.origin,
            captured_at: opts.captured_at,
            items,
            sensitive: opts.sensitive.then_some(true),
        },
        deferred,
    })
}

/// Собирает представления (inline + докачанные по `file_index`) и сверяет
/// `contentHash`. `None` — чего-то не хватает, размеры не сходятся или хеш другой.
pub fn resolve_clipboard_update(
    payload: &ClipboardUpdatePayload,
    transferred: &BTreeMap<u32, Vec<u8>>,
) -> Option<Vec<Representation>> {
    let mut reps = Vec::with_capacity(payload.items.len());
    for item in &payload.items {
        let bytes = match item {
            ClipboardItem::Inline { encoding: InlineEncoding::Utf8, data, .. } => data.as_bytes().to_vec(),
            ClipboardItem::Inline { encoding: InlineEncoding::Base64, data, .. } => B64.decode(data).ok()?,
            ClipboardItem::Transfer { file_index, .. } => transferred.get(file_index)?.clone(),
        };
        if bytes.len() as u64 != item.size() {
            return None;
        }
        reps.push(Representation { mime: item.mime(), bytes });
    }
    let actual = content_hash(reps.iter().map(|r| (r.mime, r.bytes.as_slice())));
    (actual == payload.content_hash).then_some(reps)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rep(mime: ClipboardMime, bytes: &[u8]) -> Representation {
        Representation { mime, bytes: bytes.to_vec() }
    }

    #[test]
    fn small_content_is_inline_and_verifies() {
        let draft = build_clipboard_update(
            vec![rep(ClipboardMime::TextPlain, b"bold"), rep(ClipboardMime::TextHtml, b"<b>bold</b>")],
            BuildOptions::new(DeviceId::random(), 1),
        )
        .unwrap();
        assert!(draft.deferred.is_none());
        let mimes: Vec<_> = draft.payload.items.iter().map(|i| i.mime().as_str()).collect();
        assert_eq!(mimes, ["text/html", "text/plain"]);
        assert!(resolve_clipboard_update(&draft.payload, &BTreeMap::new()).is_some());
    }

    #[test]
    fn large_binary_is_deferred() {
        let png = vec![7u8; 300 * 1024];
        let draft = build_clipboard_update(
            vec![rep(ClipboardMime::ImagePng, &png), rep(ClipboardMime::TextPlain, b"caption")],
            BuildOptions::new(DeviceId::random(), 1),
        )
        .unwrap();
        let parts = draft.deferred.as_ref().unwrap();
        assert_eq!(parts.files.len(), 1);

        assert!(resolve_clipboard_update(&draft.payload, &BTreeMap::new()).is_none());
        let ok = BTreeMap::from([(0, png.clone())]);
        assert_eq!(resolve_clipboard_update(&draft.payload, &ok).unwrap().len(), 2);
        let tampered = BTreeMap::from([(0, vec![8u8; png.len()])]);
        assert!(resolve_clipboard_update(&draft.payload, &tampered).is_none());
    }
}
