//! Канонический `contentHash` (единственная Rust-реализация; её же использует
//! `eco-clipboard`). Алгоритм — см. `docs/protocol.md`, векторы —
//! `fixtures/protocol/hash-vectors.json`.

use sha2::{Digest, Sha256};

use crate::ids::Sha256Hex;
use crate::types::ClipboardMime;

/// ```text
/// SHA-256( для каждого представления, отсортированного по mime (ASCII):
///            utf8(mime) ‖ 0x00 ‖ u64_be(len(bytes)) ‖ bytes )
/// ```
pub fn content_hash<'a>(representations: impl IntoIterator<Item = (ClipboardMime, &'a [u8])>) -> Sha256Hex {
    let mut reps: Vec<_> = representations.into_iter().collect();
    reps.sort_by_key(|(mime, _)| mime.as_str());

    let mut h = Sha256::new();
    for (mime, bytes) in reps {
        h.update(mime.as_str().as_bytes());
        h.update([0u8]);
        h.update((bytes.len() as u64).to_be_bytes());
        h.update(bytes);
    }
    Sha256Hex::from_digest(&h.finalize())
}

/// SHA-256 произвольных байт (`FileMeta.sha256`).
pub fn sha256_hex(bytes: &[u8]) -> Sha256Hex {
    Sha256Hex::from_digest(&Sha256::digest(bytes))
}
