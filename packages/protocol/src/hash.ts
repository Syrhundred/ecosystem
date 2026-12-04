/**
 * Канонический `contentHash` содержимого буфера обмена.
 *
 * Алгоритм (ДОЛЖЕН совпадать с `ClipboardContent::content_hash` в
 * `crates/eco-clipboard/src/content.rs`):
 *
 *   SHA-256( для каждого представления, отсортированного по mime (ASCII):
 *              utf8(mime) ‖ 0x00 ‖ u64_be(len(bytes)) ‖ bytes )
 *
 * Хешируются *сырые* байты (UTF-8 текста, байты PNG), а не base64.
 */

import { sha256 } from '@noble/hashes/sha2.js';

import { base64ToBytes, bytesToHex, utf8Encode, writeU64BE } from './encoding';
import type { ClipboardItemInline } from './messages';
import type { ClipboardMimeType, Sha256Hex } from './types';

export interface HashableRepresentation {
  mime: ClipboardMimeType;
  bytes: Uint8Array;
}

export function computeContentHash(representations: readonly HashableRepresentation[]): Sha256Hex {
  const sorted = [...representations].sort((a, b) => (a.mime < b.mime ? -1 : a.mime > b.mime ? 1 : 0));
  const h = sha256.create();
  const lenBuf = new Uint8Array(8);
  const lenView = new DataView(lenBuf.buffer);

  for (const { mime, bytes } of sorted) {
    h.update(utf8Encode(mime));
    h.update(new Uint8Array([0]));
    writeU64BE(lenView, 0, bytes.length);
    h.update(lenBuf);
    h.update(bytes);
  }
  return bytesToHex(h.digest()) as Sha256Hex;
}

/** Сырые байты inline-представления (декодирует utf8/base64). */
export function inlineItemBytes(item: ClipboardItemInline): Uint8Array {
  return item.encoding === 'utf8' ? utf8Encode(item.data) : base64ToBytes(item.data);
}

/** SHA-256 произвольных байт (файлы, `FileMeta.sha256`). */
export function sha256Hex(bytes: Uint8Array): Sha256Hex {
  return bytesToHex(sha256(bytes)) as Sha256Hex;
}

/**
 * Инкрементальный SHA-256 для потоковой проверки файлов по мере приёма чанков,
 * без загрузки файла в память целиком.
 */
export function createSha256Stream(): { update(chunk: Uint8Array): void; digestHex(): Sha256Hex } {
  const h = sha256.create();
  return {
    update: (chunk) => void h.update(chunk),
    digestHex: () => bytesToHex(h.digest()) as Sha256Hex,
  };
}
