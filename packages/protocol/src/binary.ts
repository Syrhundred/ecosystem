/**
 * Логические фреймы внутри защищённого канала.
 *
 * Каждый расшифрованный Noise-payload начинается с байта-типа:
 *
 *   0x00  JSON-фрейм:   [0x00][UTF-8 JSON ProtocolMessage]
 *   0x01  FILE_CHUNK:   [0x01][transferId: 16][fileIndex: u32 BE][offset: u64 BE][data…]
 *
 * Файлы идут бинарно, а не base64 в JSON: −33% трафика и никакого
 * JSON.parse на мегабайтах. Заголовок чанка — 29 байт.
 */

import { readU64BE, utf8Decode, utf8Encode, writeU64BE } from './encoding';
import { uuidFromBytes, uuidToBytes } from './ids';
import type { ProtocolMessage } from './messages';
import type { TransferId } from './types';

export const FRAME_JSON = 0x00;
export const FRAME_FILE_CHUNK = 0x01;
export const FILE_CHUNK_HEADER_BYTES = 1 + 16 + 4 + 8;

export interface FileChunk {
  transferId: TransferId;
  fileIndex: number;
  /** Смещение первого байта `data` в файле. Смещение (а не номер чанка) упрощает докачку. */
  offset: number;
  data: Uint8Array;
}

export type DecodedFrame =
  | { kind: 'json'; json: string }
  | { kind: 'chunk'; chunk: FileChunk };

export function encodeJsonFrame(message: ProtocolMessage): Uint8Array {
  const body = utf8Encode(JSON.stringify(message));
  const frame = new Uint8Array(1 + body.length);
  frame[0] = FRAME_JSON;
  frame.set(body, 1);
  return frame;
}

export function encodeFileChunk(chunk: FileChunk): Uint8Array {
  if (!Number.isSafeInteger(chunk.offset) || chunk.offset < 0) throw new Error('invalid offset');
  if (!Number.isInteger(chunk.fileIndex) || chunk.fileIndex < 0 || chunk.fileIndex > 0xffff_ffff) {
    throw new Error('invalid fileIndex');
  }
  const frame = new Uint8Array(FILE_CHUNK_HEADER_BYTES + chunk.data.length);
  const view = new DataView(frame.buffer);
  frame[0] = FRAME_FILE_CHUNK;
  frame.set(uuidToBytes(chunk.transferId), 1);
  view.setUint32(17, chunk.fileIndex, false);
  writeU64BE(view, 21, chunk.offset);
  frame.set(chunk.data, FILE_CHUNK_HEADER_BYTES);
  return frame;
}

/**
 * Разбирает фрейм. JSON возвращается строкой — валидацию делает `decodeMessage`
 * из codec.ts, чтобы транспорт и схема были независимы.
 */
export function decodeFrame(frame: Uint8Array): DecodedFrame {
  switch (frame[0]) {
    case FRAME_JSON:
      return { kind: 'json', json: utf8Decode(frame.subarray(1)) };
    case FRAME_FILE_CHUNK: {
      if (frame.length < FILE_CHUNK_HEADER_BYTES) throw new Error('truncated FILE_CHUNK header');
      const view = new DataView(frame.buffer, frame.byteOffset, frame.byteLength);
      let offset: number;
      try {
        offset = readU64BE(view, 21);
      } catch {
        throw new Error('FILE_CHUNK offset too large');
      }
      return {
        kind: 'chunk',
        chunk: {
          transferId: uuidFromBytes(frame.subarray(1, 17)) as TransferId,
          fileIndex: view.getUint32(17, false),
          offset,
          // subarray — без копирования; копируйте, если буфер переиспользуется транспортом.
          data: frame.subarray(FILE_CHUNK_HEADER_BYTES),
        },
      };
    }
    default:
      throw new Error(`unknown frame kind 0x${(frame[0] ?? 0).toString(16)}`);
  }
}
