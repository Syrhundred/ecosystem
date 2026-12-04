import { describe, expect, it } from 'vitest';

import { formatAgo, formatBytes, localizeTransferError, plural, pluralFiles, resolveLang } from './index';

describe('i18n helpers', () => {
  it('resolves language from setting or system locale', () => {
    expect(resolveLang('auto', 'ru-RU')).toBe('ru');
    expect(resolveLang('auto', 'en-US')).toBe('en');
    expect(resolveLang('auto', 'kk-KZ')).toBe('en');
    expect(resolveLang(null, undefined)).toBe('en');
    expect(resolveLang('ru', 'en-US')).toBe('ru');
    expect(resolveLang('en', 'ru-RU')).toBe('en');
  });

  it('pluralizes Russian and English', () => {
    const ru = [1, 2, 5, 11, 12, 21, 22, 25, 111].map((n) => pluralFiles('ru', n));
    expect(ru).toEqual(['1 файл', '2 файла', '5 файлов', '11 файлов', '12 файлов', '21 файл', '22 файла', '25 файлов', '111 файлов']);
    expect([0, 1, 2].map((n) => pluralFiles('en', n))).toEqual(['0 files', '1 file', '2 files']);
    expect(plural('ru', 3, ['a', 'b'])).toBe('b');
  });

  it('formats bytes and relative time per language', () => {
    expect(formatBytes('en', 1536)).toBe('1.5 KB');
    expect(formatBytes('ru', 1536)).toBe('1,5 КБ');
    expect(formatBytes('en', 512)).toBe('512 B');
    expect(formatAgo('en', 0, 3 * 60_000)).toBe('3 min ago');
    expect(formatAgo('ru', 0, 3 * 60_000)).toBe('3 мин назад');
  });

  it('translates known transfer errors only for Russian', () => {
    expect(localizeTransferError('ru', 'peer disconnected')).toBe('устройство отключилось');
    expect(localizeTransferError('ru', 'SHA-256 mismatch in file 0')).toBe('файл повреждён при передаче');
    expect(localizeTransferError('ru', 'weird thing')).toBe('weird thing');
    expect(localizeTransferError('en', 'peer disconnected')).toBe('peer disconnected');
  });
});
