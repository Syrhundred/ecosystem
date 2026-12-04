/**
 * Кодировки без зависимостей от платформы: одинаково работают в WebView (Tauri),
 * Hermes (React Native) и Node (тесты). `Buffer` и `Uint8Array.fromBase64`
 * доступны не везде, поэтому base64 реализован вручную.
 */

const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
const B64_LOOKUP = new Uint8Array(128).fill(255);
for (let i = 0; i < B64.length; i++) B64_LOOKUP[B64.charCodeAt(i)] = i;

export function bytesToBase64(bytes: Uint8Array): string {
  let out = '';
  let i = 0;
  for (; i + 2 < bytes.length; i += 3) {
    const n = (bytes[i]! << 16) | (bytes[i + 1]! << 8) | bytes[i + 2]!;
    out += B64[n >> 18]! + B64[(n >> 12) & 63]! + B64[(n >> 6) & 63]! + B64[n & 63]!;
  }
  const rest = bytes.length - i;
  if (rest === 1) {
    const n = bytes[i]! << 16;
    out += B64[n >> 18]! + B64[(n >> 12) & 63]! + '==';
  } else if (rest === 2) {
    const n = (bytes[i]! << 16) | (bytes[i + 1]! << 8);
    out += B64[n >> 18]! + B64[(n >> 12) & 63]! + B64[(n >> 6) & 63]! + '=';
  }
  return out;
}

export function base64ToBytes(b64: string): Uint8Array {
  const clean = b64.replace(/=+$/, '');
  if (clean.length % 4 === 1) throw new Error('invalid base64 length');
  const out = new Uint8Array(Math.floor((clean.length * 3) / 4));
  let buffer = 0;
  let bits = 0;
  let o = 0;
  for (let i = 0; i < clean.length; i++) {
    const code = clean.charCodeAt(i);
    const v = code < 128 ? B64_LOOKUP[code]! : 255;
    if (v === 255) throw new Error(`invalid base64 character at ${i}`);
    buffer = (buffer << 6) | v;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      out[o++] = (buffer >> bits) & 0xff;
    }
  }
  return out;
}

const encoder = new TextEncoder();
// В Hermes (React Native) TextDecoder есть не во всех версиях — нужен запасной путь.
const decoder = typeof TextDecoder === 'undefined' ? null : new TextDecoder('utf-8', { fatal: true });

export const utf8Encode = (s: string): Uint8Array => encoder.encode(s);
export const utf8Decode = (b: Uint8Array): string => (decoder ? decoder.decode(b) : decodeUtf8Fallback(b));

/** Строгий декодер UTF-8 (отвергает обрезанные и overlong-последовательности). */
export function decodeUtf8Fallback(bytes: Uint8Array): string {
  let out = '';
  let i = 0;
  const fail = () => {
    throw new TypeError('invalid UTF-8');
  };
  while (i < bytes.length) {
    const b0 = bytes[i++]!;
    let cp: number;
    if (b0 < 0x80) {
      cp = b0;
    } else if (b0 >= 0xc2 && b0 < 0xe0) {
      const b1 = bytes[i++] ?? fail();
      if ((b1! & 0xc0) !== 0x80) fail();
      cp = ((b0 & 0x1f) << 6) | (b1! & 0x3f);
    } else if (b0 >= 0xe0 && b0 < 0xf0) {
      const b1 = bytes[i++] ?? fail();
      const b2 = bytes[i++] ?? fail();
      if ((b1! & 0xc0) !== 0x80 || (b2! & 0xc0) !== 0x80) fail();
      cp = ((b0 & 0x0f) << 12) | ((b1! & 0x3f) << 6) | (b2! & 0x3f);
      if (cp < 0x800 || (cp >= 0xd800 && cp <= 0xdfff)) fail();
    } else if (b0 >= 0xf0 && b0 < 0xf5) {
      const b1 = bytes[i++] ?? fail();
      const b2 = bytes[i++] ?? fail();
      const b3 = bytes[i++] ?? fail();
      if ((b1! & 0xc0) !== 0x80 || (b2! & 0xc0) !== 0x80 || (b3! & 0xc0) !== 0x80) fail();
      cp = ((b0 & 0x07) << 18) | ((b1! & 0x3f) << 12) | ((b2! & 0x3f) << 6) | (b3! & 0x3f);
      if (cp < 0x10000 || cp > 0x10ffff) fail();
    } else {
      return fail() as never;
    }
    out += String.fromCodePoint(cp);
  }
  return out;
}

/**
 * u64 big-endian без BigInt (в некоторых версиях Hermes нет BigInt-методов
 * DataView). Корректно для целых 0 ≤ v ≤ 2^53 − 1 — это все размеры и смещения.
 */
export function writeU64BE(view: DataView, offset: number, value: number): void {
  if (!Number.isSafeInteger(value) || value < 0) throw new RangeError(`u64 out of safe range: ${value}`);
  view.setUint32(offset, Math.floor(value / 0x1_0000_0000), false);
  view.setUint32(offset + 4, value >>> 0, false);
}

export function readU64BE(view: DataView, offset: number): number {
  const hi = view.getUint32(offset, false);
  const lo = view.getUint32(offset + 4, false);
  if (hi > 0x1f_ffff) throw new RangeError('u64 exceeds Number.MAX_SAFE_INTEGER');
  return hi * 0x1_0000_0000 + lo;
}

export function bytesToHex(bytes: Uint8Array): string {
  let out = '';
  for (const b of bytes) out += b.toString(16).padStart(2, '0');
  return out;
}

export function hexToBytes(hex: string): Uint8Array {
  if (hex.length % 2 !== 0 || /[^0-9a-f]/i.test(hex)) throw new Error('invalid hex');
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return out;
}
