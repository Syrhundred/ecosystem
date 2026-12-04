/**
 * Санитизация имён файлов из `FileMeta.name` (недоверенные данные из сети).
 * Алгоритм идентичен `crates/eco-protocol/src/filename.rs`, векторы —
 * fixtures/protocol/filename-vectors.json. Длины считаются в байтах UTF-8.
 */

import { utf8Encode } from './encoding';

export const MAX_NAME_BYTES = 200;
const MAX_EXT_BYTES = 20;

const RESERVED = new Set([
  'CON', 'PRN', 'AUX', 'NUL',
  'COM1', 'COM2', 'COM3', 'COM4', 'COM5', 'COM6', 'COM7', 'COM8', 'COM9',
  'LPT1', 'LPT2', 'LPT3', 'LPT4', 'LPT5', 'LPT6', 'LPT7', 'LPT8', 'LPT9',
]);

const byteLen = (s: string): number => utf8Encode(s).length;

/** Пробелы U+0020 с обеих сторон, точки и пробелы справа. */
function trim(s: string): string {
  return s.replace(/^ +/, '').replace(/[. ]+$/, '');
}

function truncate(name: string): string {
  const dot = name.lastIndexOf('.');
  const ext = dot > 0 && byteLen(name.slice(dot)) <= MAX_EXT_BYTES ? name.slice(dot) : '';
  const stem = name.slice(0, name.length - ext.length);
  const budget = MAX_NAME_BYTES - byteLen(ext);
  let out = '';
  let used = 0;
  // for..of идёт по кодовым точкам — суррогатные пары не разрываются.
  for (const ch of stem) {
    const n = byteLen(ch);
    if (used + n > budget) break;
    out += ch;
    used += n;
  }
  return out + ext;
}

export function sanitizeFileName(input: string): string {
  const parts = input.split(/[/\\]/);
  const last = parts[parts.length - 1] ?? '';
  // eslint-disable-next-line no-control-regex
  const replaced = last.replace(/[\u0000-\u001f\u007f<>:"|?*]/g, '_');

  let name = trim(replaced);
  if (byteLen(name) > MAX_NAME_BYTES) name = trim(truncate(name));
  if (name === '' || name === '.' || name === '..') name = 'file';

  const stem = name.split('.')[0] ?? '';
  if (RESERVED.has(stem.toUpperCase())) name = `_${name}`;
  return name;
}
