/**
 * Строки мобильного приложения (en/ru). Язык — по системе телефона или по
 * выбору пользователя (хранится в AsyncStorage). `ru: Dict` — пропущенная
 * строка станет ошибкой компиляции.
 */

import AsyncStorage from '@react-native-async-storage/async-storage';
import type { EcoErrorCode } from '@ecosystem/client';
import { formatBytes, pluralFiles, resolveLang, type Lang, type LangSetting } from '@ecosystem/i18n';
import { getLocales } from 'expo-localization';
import { createContext, useContext, useEffect, useState, type ReactNode } from 'react';

const en = {
  phone: 'Phone',
  noConnections: 'no connections',
  connectedTo: (names: string) => `connected: ${names}`,
  tileClipboard: 'Clipboard',
  tilePhotos: 'Photos',
  tileFiles: 'Files',
  computers: 'Computers',
  noComputersTitle: 'No computers yet',
  noComputersText: 'Open Ecosystem on a computer on the same Wi-Fi, click “Connect phone” and scan the QR code.',
  scanQr: 'Scan QR',
  status: { connected: 'Connected', connecting: 'Connecting…', offline: 'Offline' },
  clipboard: 'Clipboard',
  autoCopy: 'Auto-copy',
  clipboardEmpty: (autoCopy: boolean) =>
    `What you copy on the computer appears here${autoCopy ? ' and goes straight to the phone’s clipboard' : ''}. The “Clipboard” button sends the phone’s content to the computer.`,
  sent: 'sent',
  transfers: 'Transfers',
  clear: 'Clear',
  fingerprint: 'Key fingerprint',
  language: 'Language',
  langAuto: 'Auto',

  // уведомления
  connectingTo: (name: string) => `Connecting to “${name}”…`,
  aComputer: 'the computer',
  noConnectedComputers: 'No connected computers',
  whereToSend: 'Send to?',
  cancel: 'Cancel',
  clipboardIsEmpty: 'Clipboard is empty',
  sentOne: 'Sent',
  sentMany: (n: number) => `Sent to ${n} devices`,
  copied: 'Copied',
  disconnect: 'Disconnect',
  connect: 'Connect',
  forget: 'Forget device',

  // передачи
  andMore: (first: string, rest: number) => `${first} and ${pluralFiles('en', rest)} more`,
  waitingComputer: 'Waiting for confirmation on the computer…',
  progress: (done: number, total: number) => `${formatBytes('en', done)} of ${formatBytes('en', total)}`,
  doneReceive: (total: number) => `${formatBytes('en', total)} · tap to save`,
  doneSend: (total: number) => `${formatBytes('en', total)} · sent`,
  error: 'Error',

  // модальные окна
  pairing: (name: string | null) => (name ? `Pair with “${name}”` : 'Pairing'),
  pairingCheck: 'Make sure the computer shows ',
  sameCode: 'the same code',
  codeLabel: (code: string) => `Code ${code.split('').join(' ')}`,
  pairingWarning: (address: string) => `${address}. If the codes differ, someone may be intercepting the connection — decline.`,
  codesDiffer: 'Don’t match',
  codesMatch: 'Match',
  offerTitle: (name: string, n: number) => `${name}: ${pluralFiles('en', n)}`,
  moreFiles: (n: number) => `and ${pluralFiles('en', n)} more`,
  decline: 'Decline',
  accept: 'Accept',
  addressTitle: 'Connect by address',
  addressHint: 'The address is shown on the computer: “Connect phone” or “Settings → Address”.',
  connectButton: 'Connect',

  // сканер
  scanTitle: 'Point at the QR code',
  scanSubtitle: 'On the computer: Ecosystem → “Connect phone”',
  notEcosystemQr: 'This is not an Ecosystem QR code',
  cameraPermission: 'Camera access is needed to scan the QR code on the computer screen.',
  allowCamera: 'Allow camera',
  enterManually: 'Enter address manually',
  close: 'Close',

  // движок (диагностика в подвале)
  engine: 'Engine',
  engineTs: 'TypeScript',
  engineNative: 'Rust',
  nativeModule: 'native module',
  moduleLinked: 'linked',
  moduleAbsent: 'not linked',

  errors: {
    fingerprint_mismatch: 'The device key does not match the QR code — possible address spoofing',
    self_connection: 'Cannot connect to itself',
    pairing_declined: 'Pairing declined',
    peer_declined: 'The computer declined pairing',
    peer_rejected: 'The computer rejected the connection',
    no_addresses: 'No addresses to connect to',
    not_connected: 'The device is not connected',
  } satisfies Record<EcoErrorCode, string>,
};

export type Dict = typeof en;

const ru: Dict = {
  phone: 'Телефон',
  noConnections: 'нет подключений',
  connectedTo: (names: string) => `подключено: ${names}`,
  tileClipboard: 'Буфер',
  tilePhotos: 'Фото',
  tileFiles: 'Файлы',
  computers: 'Компьютеры',
  noComputersTitle: 'Пока нет компьютеров',
  noComputersText: 'Откройте Ecosystem на компьютере в той же Wi-Fi-сети, нажмите «Подключить телефон» и отсканируйте QR-код.',
  scanQr: 'Сканировать QR',
  status: { connected: 'Подключено', connecting: 'Подключение…', offline: 'Не в сети' },
  clipboard: 'Буфер обмена',
  autoCopy: 'Автокопирование',
  clipboardEmpty: (autoCopy: boolean) =>
    `Скопированное на компьютере появится здесь${autoCopy ? ' и сразу попадёт в буфер телефона' : ''}. Кнопка «Буфер» отправляет содержимое телефона на компьютер.`,
  sent: 'отправлено',
  transfers: 'Передачи',
  clear: 'Очистить',
  fingerprint: 'Отпечаток ключа',
  language: 'Язык',
  langAuto: 'Авто',

  connectingTo: (name: string) => `Подключаемся к «${name}»…`,
  aComputer: 'компьютеру',
  noConnectedComputers: 'Нет подключённых компьютеров',
  whereToSend: 'Куда отправить?',
  cancel: 'Отмена',
  clipboardIsEmpty: 'Буфер обмена пуст',
  sentOne: 'Отправлено',
  sentMany: (n: number) => `Отправлено на ${n} устройства`,
  copied: 'Скопировано',
  disconnect: 'Отключить',
  connect: 'Подключить',
  forget: 'Забыть устройство',

  andMore: (first: string, rest: number) => `${first} и ещё ${pluralFiles('ru', rest)}`,
  waitingComputer: 'Ждём подтверждения на компьютере…',
  progress: (done: number, total: number) => `${formatBytes('ru', done)} из ${formatBytes('ru', total)}`,
  doneReceive: (total: number) => `${formatBytes('ru', total)} · нажмите, чтобы сохранить`,
  doneSend: (total: number) => `${formatBytes('ru', total)} · отправлено`,
  error: 'Ошибка',

  pairing: (name: string | null) => (name ? `Спаривание с «${name}»` : 'Спаривание'),
  pairingCheck: 'Убедитесь, что на компьютере показан ',
  sameCode: 'тот же код',
  codeLabel: (code: string) => `Код ${code.split('').join(' ')}`,
  pairingWarning: (address: string) => `${address}. Если коды различаются, кто-то может перехватывать соединение — откажитесь.`,
  codesDiffer: 'Не совпадают',
  codesMatch: 'Совпадают',
  offerTitle: (name: string, n: number) => `${name}: ${pluralFiles('ru', n)}`,
  moreFiles: (n: number) => `и ещё ${pluralFiles('ru', n)}`,
  decline: 'Отклонить',
  accept: 'Принять',
  addressTitle: 'Подключение по адресу',
  addressHint: 'Адрес показан на компьютере: «Подключить телефон» или «Настройки → Адрес».',
  connectButton: 'Подключить',

  scanTitle: 'Наведите на QR-код',
  scanSubtitle: 'На компьютере: Ecosystem → «Подключить телефон»',
  notEcosystemQr: 'Это не QR-код Ecosystem',
  cameraPermission: 'Нужен доступ к камере, чтобы отсканировать QR-код на экране компьютера.',
  allowCamera: 'Разрешить камеру',
  enterManually: 'Ввести адрес вручную',
  close: 'Закрыть',

  // движок (диагностика в подвале)
  engine: 'Движок',
  engineTs: 'TypeScript',
  engineNative: 'Rust',
  nativeModule: 'нативный модуль',
  moduleLinked: 'подключён',
  moduleAbsent: 'нет',

  errors: {
    fingerprint_mismatch: 'Ключ устройства не совпадает с QR-кодом — возможна подмена адреса',
    self_connection: 'Нельзя подключиться к самому себе',
    pairing_declined: 'Спаривание отклонено',
    peer_declined: 'Компьютер отклонил спаривание',
    peer_rejected: 'Компьютер отклонил подключение',
    no_addresses: 'Нет адресов для подключения',
    not_connected: 'Устройство не подключено',
  },
};

const dictionaries: Record<Lang, Dict> = { en, ru };
const STORAGE_KEY = 'eco.language.v1';

export const systemLang = (): Lang => resolveLang('auto', getLocales()[0]?.languageTag);

interface I18n {
  lang: Lang;
  setting: LangSetting;
  t: Dict;
  setLanguage(setting: LangSetting): void;
  /** Текст ошибки: по коду EcoError, иначе — исходное сообщение. */
  errorText(e: unknown): string;
}

const I18nContext = createContext<I18n | null>(null);

export function I18nProvider({ children }: { children: ReactNode }) {
  const [setting, setSetting] = useState<LangSetting>('auto');
  useEffect(() => {
    AsyncStorage.getItem(STORAGE_KEY)
      .then((v) => (v === 'en' || v === 'ru' || v === 'auto') && setSetting(v))
      .catch(() => {});
  }, []);

  const lang = resolveLang(setting, getLocales()[0]?.languageTag);
  const t = dictionaries[lang];
  const value: I18n = {
    lang,
    setting,
    t,
    setLanguage(next) {
      setSetting(next);
      void AsyncStorage.setItem(STORAGE_KEY, next);
    },
    errorText(e) {
      const code = (e as { code?: string } | null)?.code;
      if (code && code in t.errors) return t.errors[code as EcoErrorCode];
      return e instanceof Error ? e.message : String(e);
    },
  };
  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18n {
  const ctx = useContext(I18nContext);
  if (!ctx) throw new Error('useI18n outside I18nProvider');
  return ctx;
}
