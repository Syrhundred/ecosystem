/**
 * Общие помощники локализации для десктопа и телефона.
 *
 * Без Intl.PluralRules / Intl.RelativeTimeFormat: в Hermes (React Native)
 * их поддержка неполная, а правил для двух языков хватает и так.
 */

export type Lang = 'en' | 'ru';
/** Настройка пользователя: `auto` — по языку системы. */
export type LangSetting = Lang | 'auto';

export const LANGUAGES: { value: LangSetting; label: string }[] = [
  { value: 'auto', label: 'Auto / Авто' },
  { value: 'en', label: 'English' },
  { value: 'ru', label: 'Русский' },
];

/** Русский — для русской локали, английский — для всех остальных. */
export function resolveLang(setting: LangSetting | null | undefined, systemLocale: string | null | undefined): Lang {
  if (setting === 'en' || setting === 'ru') return setting;
  return (systemLocale ?? '').toLowerCase().startsWith('ru') ? 'ru' : 'en';
}

/**
 * Форма слова по числу. Для ru — [один, два–четыре, пять+] («файл», «файла», «файлов»),
 * для en — [one, other].
 */
export function plural(lang: Lang, n: number, forms: readonly [string, string] | readonly [string, string, string]): string {
  if (lang === 'en') return n === 1 ? forms[0] : forms[1];
  const m10 = n % 10;
  const m100 = n % 100;
  if (m10 === 1 && m100 !== 11) return forms[0];
  if (m10 >= 2 && m10 <= 4 && (m100 < 12 || m100 > 14)) return forms[1];
  return forms[2] ?? forms[1];
}

export const pluralFiles = (lang: Lang, n: number): string =>
  `${n} ${lang === 'en' ? plural(lang, n, ['file', 'files']) : plural(lang, n, ['файл', 'файла', 'файлов'])}`;

const UNITS: Record<Lang, string[]> = {
  en: ['B', 'KB', 'MB', 'GB', 'TB'],
  ru: ['Б', 'КБ', 'МБ', 'ГБ', 'ТБ'],
};

export function formatBytes(lang: Lang, bytes: number): string {
  let v = bytes;
  let i = 0;
  while (v >= 1024 && i < UNITS[lang].length - 1) {
    v /= 1024;
    i++;
  }
  const num = i === 0 ? String(bytes) : v.toFixed(v < 10 ? 1 : 0);
  return `${lang === 'ru' ? num.replace('.', ',') : num} ${UNITS[lang][i]}`;
}

export function formatAgo(lang: Lang, timestamp: number, now: number): string {
  const s = Math.max(0, Math.round((now - timestamp) / 1000));
  if (lang === 'en') {
    if (s < 10) return 'just now';
    if (s < 60) return `${s}s ago`;
    const m = Math.round(s / 60);
    if (m < 60) return `${m} min ago`;
    const h = Math.round(m / 60);
    if (h < 24) return `${h}h ago`;
    return new Date(timestamp).toLocaleDateString('en-GB');
  }
  if (s < 10) return 'только что';
  if (s < 60) return `${s} с назад`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m} мин назад`;
  const h = Math.round(m / 60);
  if (h < 24) return `${h} ч назад`;
  return new Date(timestamp).toLocaleDateString('ru-RU');
}

/** «308750» → «308 750» — код спаривания легче сверять группами. */
export const formatCode = (code: string): string => `${code.slice(0, 3)} ${code.slice(3)}`;

export const PLATFORM_LABEL: Record<string, string> = {
  linux: 'Linux',
  windows: 'Windows',
  macos: 'macOS',
  android: 'Android',
  ios: 'iOS',
};

/**
 * Причины сбоя передачи приходят от ядра (Rust и TS) по-английски.
 * Частые — переводим, остальные показываем как есть.
 */
export function localizeTransferError(lang: Lang, reason: string): string {
  if (lang === 'en') return reason;
  const rules: [RegExp, string][] = [
    [/^peer disconnected/i, 'устройство отключилось'],
    [/^cancelled by peer/i, 'отменено на другом устройстве'],
    [/^cancelled$/i, 'отменено'],
    [/^rejected/i, 'отклонено получателем'],
    [/^offer timed out|^no answer to offer/i, 'нет ответа от получателя'],
    [/^offer withdrawn/i, 'отправитель отменил передачу'],
    [/sha-256 mismatch|hash mismatch/i, 'файл повреждён при передаче'],
    [/went silent|stopped acknowledging|no completion/i, 'передача зависла (нет ответа)'],
    [/shrank while sending/i, 'файл изменился во время отправки'],
  ];
  for (const [re, text] of rules) if (re.test(reason)) return text;
  return reason;
}
