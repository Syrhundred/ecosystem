/**
 * Строки интерфейса окна (en/ru). Язык приходит из снапшота бэкенда, так что
 * окно, трей и уведомления всегда на одном языке.
 *
 * `ru` объявлен как `Dict = typeof en`: пропущенная строка — ошибка компиляции.
 */

import { formatBytes, pluralFiles, type Lang } from '@ecosystem/i18n';
import { createContext, useContext, type ReactNode } from 'react';

const en = {
  // шапка
  noConnections: 'no connections',
  connectedCount: (n: number) => `${n} connected`,
  clipboardSync: 'Clipboard sync',
  clipboard: 'Clipboard',
  settings: 'Settings',
  close: 'Close',
  dropOnDevice: 'Drop the files onto a connected device',
  more: 'More',

  // устройства
  devices: 'Devices',
  connectByAddress: 'Connect by address',
  connect: 'Connect',
  connectPhone: 'Connect phone',
  status: { connected: 'Connected', online: 'Connecting…', discovered: 'New device', offline: 'Offline' },
  unpair: 'Unpair',
  dropRelease: 'Release to send',
  dropHint: <>Drop files or <u>browse</u></>,
  waitingConfirmation: 'Waiting for confirmation…',
  pair: 'Pair',
  searchingTitle: 'Looking for devices nearby…',
  searchingText: 'Open Ecosystem on another computer or phone on the same network — it will show up here automatically.',

  // передачи
  transfers: 'Transfers',
  clear: 'Clear',
  noTransfers: 'Drop files onto a connected device to send them.',
  andMore: (first: string, rest: number) => `${first} and ${pluralFiles('en', rest)} more`,
  waitingAccept: 'Waiting for the other side…',
  progress: (done: number, total: number) => `${formatBytes('en', done)} of ${formatBytes('en', total)}`,
  perSecond: (bytes: number) => `${formatBytes('en', bytes)}/s`,
  failed: 'Failed',
  cancel: 'Cancel',
  showInFolder: 'Show in folder',

  // буфер
  unavailable: 'unavailable',
  paused: 'paused',
  clipboardEmpty: 'Copy text or an image — it will appear on connected devices.',
  clipboardUnavailable: 'Could not access the system clipboard. File transfer still works.',

  // спаривание
  pairing: 'Pairing',
  pairingWith: (name: string) => `Pair with “${name}”`,
  pairingInbound: 'A device wants to connect.',
  pairingOutbound: 'Connecting to the device.',
  pairingCheck: <>Make sure it shows <strong>the same code</strong>:</>,
  codeLabel: (code: string) => `Code ${code.split('').join(' ')}`,
  pairingWarning: 'If the codes differ, someone may be intercepting the connection — decline.',
  codesDiffer: 'Codes don’t match',
  codesMatch: 'Codes match',

  // входящие файлы
  incomingFiles: 'Incoming files',
  sends: (name: string, n: number) => `${name} is sending ${pluralFiles('en', n)}`,
  moreFiles: (n: number) => `and ${pluralFiles('en', n)} more`,
  saveTo: (dir: string) => `Save to ${dir}`,
  decline: 'Decline',
  accept: 'Accept',

  // настройки
  deviceName: 'Device name',
  save: 'Save',
  restartForName: 'The new name will appear after restarting the app.',
  incomingFolder: 'Incoming files',
  change: 'Change…',
  open: 'Open',
  shortcutsSection: 'Tap-to-paste on iPhone',
  shortcutsOn: 'On — iOS Shortcuts can access the clipboard',
  shortcutsOff: 'Off',
  configure: 'Set up…',
  language: 'Language',
  thisDevice: 'This device',
  platform: 'Platform',
  address: 'Address',
  fingerprint: 'Key fingerprint',

  // подключение телефона
  noNetwork: 'This computer is not connected to a local network — connect Wi-Fi or Ethernet.',
  qrConnect: 'Connection QR code',
  phoneStep1: <>Open <strong>Ecosystem</strong> on your phone (on the same Wi-Fi).</>,
  phoneStep2: 'Tap “Scan QR” and point the camera at the code.',
  phoneStep3: 'That’s it — the QR code pairs the devices by itself.',
  phoneStepManual: 'Or enter the address manually:',
  phoneShortcutsHint: 'Paste on iPhone without opening the app — double-tap the back:',
  phoneShortcutsLink: 'set up iOS Shortcuts',

  // «Команды» iOS
  shortcutsTitle: 'Tap-to-paste on iPhone',
  shortcutsIntro:
    'Double-tap the back of your iPhone — and what you copied on the computer is in the phone’s clipboard. Triple-tap — the phone’s clipboard goes to the computer. Works even when Ecosystem on the phone is closed.',
  shortcutsToggle: 'Allow iOS Shortcuts to access this computer’s clipboard',
  shortcutsWarning:
    'Shortcuts talk to the computer over plain HTTP (without Ecosystem encryption), protected only by the secret link. Enable on your home network; better turn it off on public Wi-Fi.',
  shortcutsFailed: (e: string) => `Could not start: ${e}`,
  shortcutsQr: 'QR code of the link for Shortcuts',
  shortcutsScan: 'Point the iPhone camera → “Copy”',
  shortcutsPullTitle: '1. “Paste from PC”',
  shortcutsPullSteps: [
    <>Shortcuts → <strong>+</strong> → action <strong>“Get Contents of URL”</strong>, paste the link.</>,
    <>Add <strong>“Copy to Clipboard”</strong>.</>,
    <>Name the shortcut “Paste from PC”.</>,
  ],
  shortcutsPushTitle: '2. “Send to PC”',
  shortcutsPushSteps: [
    <>New shortcut → <strong>“Get Clipboard”</strong>.</>,
    <>
      <strong>“Get Contents of URL”</strong> with the same link; under “Show More”: method <code>POST</code>, request body —{' '}
      <strong>File</strong> → “Clipboard”.
    </>,
  ],
  shortcutsTapTitle: '3. Back Tap',
  shortcutsTapStep:
    'Settings → Accessibility → Touch → Back Tap: Double Tap — “Paste from PC”, Triple Tap — “Send to PC”.',
  shortcutsFirstRun: 'On the first run the shortcut asks for access to the computer’s address — answer “Always Allow”.',
  shortcutsLeaked: 'Link ended up in the wrong place?',
  shortcutsRotate: 'Change the secret link',
  shortcutsRotateConfirm: 'Old links will stop working — you will need to update the shortcuts on the iPhone. Change?',

  // аварийный экран
  crashTitle: 'The interface crashed',
  crashText: 'Background sync keeps working. Error details (also in the terminal):',
  reload: 'Reload window',
};

export type Dict = typeof en;

const ru: Dict = {
  noConnections: 'нет подключений',
  connectedCount: (n: number) => `подключено устройств: ${n}`,
  clipboardSync: 'Синхронизация буфера обмена',
  clipboard: 'Буфер обмена',
  settings: 'Настройки',
  close: 'Закрыть',
  dropOnDevice: 'Бросьте файлы на подключённое устройство',
  more: 'Ещё',

  devices: 'Устройства',
  connectByAddress: 'Подключиться по адресу',
  connect: 'Подключить',
  connectPhone: 'Подключить телефон',
  status: { connected: 'Подключено', online: 'Подключается…', discovered: 'Новое устройство', offline: 'Не в сети' },
  unpair: 'Разорвать спаривание',
  dropRelease: 'Отпустите, чтобы отправить',
  dropHint: <>Перетащите файлы или <u>выберите</u></>,
  waitingConfirmation: 'Ждём подтверждения…',
  pair: 'Спарить',
  searchingTitle: 'Ищем устройства рядом…',
  searchingText: 'Запустите Ecosystem на другом компьютере или телефоне в этой же сети — он появится здесь автоматически.',

  transfers: 'Передачи',
  clear: 'Очистить',
  noTransfers: 'Перетащите файлы на подключённое устройство, чтобы отправить.',
  andMore: (first: string, rest: number) => `${first} и ещё ${pluralFiles('ru', rest)}`,
  waitingAccept: 'Ждём подтверждения…',
  progress: (done: number, total: number) => `${formatBytes('ru', done)} из ${formatBytes('ru', total)}`,
  perSecond: (bytes: number) => `${formatBytes('ru', bytes)}/с`,
  failed: 'Ошибка',
  cancel: 'Отменить',
  showInFolder: 'Показать в папке',

  unavailable: 'недоступен',
  paused: 'на паузе',
  clipboardEmpty: 'Скопируйте текст или картинку — они появятся на подключённых устройствах.',
  clipboardUnavailable: 'Не удалось подключиться к системному буферу обмена. Передача файлов работает.',

  pairing: 'Спаривание',
  pairingWith: (name: string) => `Спаривание с «${name}»`,
  pairingInbound: 'Устройство хочет подключиться.',
  pairingOutbound: 'Подключаемся к устройству.',
  pairingCheck: <>Убедитесь, что на нём показан <strong>тот же код</strong>:</>,
  codeLabel: (code: string) => `Код ${code.split('').join(' ')}`,
  pairingWarning: 'Если коды различаются, кто-то может перехватывать соединение — откажитесь.',
  codesDiffer: 'Коды не совпадают',
  codesMatch: 'Коды совпадают',

  incomingFiles: 'Входящие файлы',
  sends: (name: string, n: number) => `${name} отправляет ${pluralFiles('ru', n)}`,
  moreFiles: (n: number) => `и ещё ${pluralFiles('ru', n)}`,
  saveTo: (dir: string) => `Сохранить в ${dir}`,
  decline: 'Отклонить',
  accept: 'Принять',

  deviceName: 'Имя этого устройства',
  save: 'Сохранить',
  restartForName: 'Новое имя появится после перезапуска приложения.',
  incomingFolder: 'Входящие файлы',
  change: 'Изменить…',
  open: 'Открыть',
  shortcutsSection: 'Вставка на iPhone касанием',
  shortcutsOn: 'Включено — «Команды» iOS имеют доступ к буферу',
  shortcutsOff: 'Выключено',
  configure: 'Настроить…',
  language: 'Язык',
  thisDevice: 'Это устройство',
  platform: 'Платформа',
  address: 'Адрес',
  fingerprint: 'Отпечаток ключа',

  noNetwork: 'Компьютер не подключён к локальной сети — подключите Wi-Fi или Ethernet.',
  qrConnect: 'QR-код подключения',
  phoneStep1: <>Откройте <strong>Ecosystem</strong> на телефоне (в той же Wi-Fi-сети).</>,
  phoneStep2: 'Нажмите «Сканировать QR» и наведите камеру на код.',
  phoneStep3: 'Готово — QR-код спаривает устройства сам.',
  phoneStepManual: 'Или введите адрес вручную:',
  phoneShortcutsHint: 'Вставка на iPhone без открытия приложения — двойным касанием задней панели:',
  phoneShortcutsLink: 'настроить «Команды» iOS',

  shortcutsTitle: 'Вставка на iPhone касанием',
  shortcutsIntro:
    'Двойное касание задней панели iPhone — и скопированное на компьютере уже в буфере телефона. Тройное — буфер телефона уходит на компьютер. Работает, даже когда Ecosystem на телефоне закрыт.',
  shortcutsToggle: 'Разрешить «Командам» iOS доступ к буферу этого компьютера',
  shortcutsWarning:
    'Команды общаются с компьютером по обычному HTTP (без шифрования Ecosystem) и защищены только секретной ссылкой. Включайте в домашней сети; в общественном Wi-Fi лучше выключить.',
  shortcutsFailed: (e: string) => `Не удалось запустить: ${e}`,
  shortcutsQr: 'QR-код ссылки для команд',
  shortcutsScan: 'Наведите камеру iPhone → «Скопировать»',
  shortcutsPullTitle: '1. «Вставить с ПК»',
  shortcutsPullSteps: [
    <>«Команды» → <strong>+</strong> → действие <strong>«Получить содержимое URL»</strong>, вставьте ссылку.</>,
    <>Добавьте <strong>«Скопировать в буфер обмена»</strong>.</>,
    <>Назовите команду «Вставить с ПК».</>,
  ],
  shortcutsPushTitle: '2. «Отправить на ПК»',
  shortcutsPushSteps: [
    <>Новая команда → <strong>«Получить буфер обмена»</strong>.</>,
    <>
      <strong>«Получить содержимое URL»</strong> с той же ссылкой; в «Показать больше»: метод <code>POST</code>, тело запроса —{' '}
      <strong>Файл</strong> → «Буфер обмена».
    </>,
  ],
  shortcutsTapTitle: '3. Касание задней панели',
  shortcutsTapStep:
    '«Настройки» → «Универсальный доступ» → «Касание» → «Касание задней панели»: двойное — «Вставить с ПК», тройное — «Отправить на ПК».',
  shortcutsFirstRun: 'При первом запуске команда спросит доступ к адресу компьютера — ответьте «Всегда разрешать».',
  shortcutsLeaked: 'Ссылка попала не туда?',
  shortcutsRotate: 'Сменить секретную ссылку',
  shortcutsRotateConfirm: 'Старые ссылки перестанут работать — команды на iPhone придётся обновить. Сменить?',

  crashTitle: 'Интерфейс упал',
  crashText: 'Синхронизация в фоне продолжает работать. Текст ошибки (он же в терминале):',
  reload: 'Перезагрузить окно',
};

const dictionaries: Record<Lang, Dict> = { en, ru };

interface I18n {
  lang: Lang;
  t: Dict;
}

const I18nContext = createContext<I18n>({ lang: 'en', t: en });

/** Последний активный язык — для ErrorBoundary, который живёт вне провайдера. */
let activeLang: Lang = 'en';
export const getActiveLang = (): Lang => activeLang;
export const dictionaryFor = (lang: Lang): Dict => dictionaries[lang];

export function I18nProvider({ lang, children }: { lang: Lang; children: ReactNode }) {
  activeLang = lang;
  if (typeof document !== 'undefined') document.documentElement.lang = lang;
  return <I18nContext.Provider value={{ lang, t: dictionaries[lang] }}>{children}</I18nContext.Provider>;
}

export const useI18n = (): I18n => useContext(I18nContext);
