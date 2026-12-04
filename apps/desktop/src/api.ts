/**
 * Мост к Rust-бэкенду. Типы зеркалируют `src-tauri/src/dto.rs`.
 *
 * Бэкенд — источник истины: UI получает полный снимок состояния при старте
 * (`get_snapshot`) и после каждого изменения (событие `eco://state`), а
 * действия выполняет командами. Вне Tauri (обычный браузер, `pnpm dev`)
 * подключается заглушка из `mock.ts` — для вёрстки без запуска ядра.
 */

import type { Lang } from '@ecosystem/i18n';
import type { Platform } from '@ecosystem/protocol';

export type DeviceStatus = 'connected' | 'online' | 'discovered' | 'offline';
export type TransferState = 'waiting' | 'active' | 'done' | 'failed';

export interface LocalDevice {
  id: string;
  name: string;
  platform: Platform;
  listenAddr: string;
  fingerprint: string;
  /** `ip:port` в локальной сети — для QR-кода подключения телефона. */
  lanAddresses: string[];
}

export interface Device {
  id: string;
  name: string;
  platform: Platform | null;
  status: DeviceStatus;
  paired: boolean;
  address: string | null;
  connecting: boolean;
}

export interface Pairing {
  id: number;
  code: string;
  deviceName: string | null;
  platform: Platform | null;
  address: string;
  inbound: boolean;
}

export interface Offer {
  transferId: string;
  fromId: string;
  fromName: string;
  files: { name: string; size: number }[];
  totalSize: number;
  receivedAt: number;
}

export interface Transfer {
  id: string;
  peerId: string;
  peerName: string;
  direction: 'send' | 'receive';
  state: TransferState;
  files: string[];
  total: number;
  done: number;
  resumed: number;
  saved: string[];
  error: string | null;
  startedAt: number;
  finishedAt: number | null;
}

export interface Activity {
  id: number;
  at: number;
  kind: 'sent' | 'received' | 'skipped';
  peerName: string | null;
  summary: string;
}

export interface Snapshot {
  /** Итоговый язык интерфейса (бэкенд учитывает «Авто»). */
  language: Lang;
  /** Настройка: `auto`, `en` или `ru`. */
  languageSetting: string;
  device: LocalDevice;
  clipboardEnabled: boolean;
  clipboardAvailable: boolean;
  downloadDir: string;
  restartRequired: boolean;
  devices: Device[];
  pairings: Pairing[];
  offers: Offer[];
  transfers: Transfer[];
  activity: Activity[];
  shortcuts: Shortcuts;
}

/** HTTP-интерфейс для «Команд» iOS. */
export interface Shortcuts {
  enabled: boolean;
  running: boolean;
  /** Готовые ссылки (с токеном) для каждого адреса компьютера в сети. */
  urls: string[];
  error: string | null;
}

export interface Toast {
  kind: 'info' | 'error';
  message: string;
}

/** Транспорт команд/событий: Tauri или заглушка. */
export interface Backend {
  invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>;
  onState(cb: (s: Snapshot) => void): Promise<() => void>;
  onToast(cb: (t: Toast) => void): Promise<() => void>;
  /** Перетаскивание файлов в окно: позиция в CSS-пикселях. */
  onFileDrop(cb: (e: FileDropEvent) => void): Promise<() => void>;
}

export type FileDropEvent =
  | { type: 'over'; x: number; y: number }
  | { type: 'drop'; x: number; y: number; paths: string[] }
  | { type: 'leave' };

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

async function tauriBackend(): Promise<Backend> {
  const [{ invoke }, { listen }, { getCurrentWebview }] = await Promise.all([
    import('@tauri-apps/api/core'),
    import('@tauri-apps/api/event'),
    import('@tauri-apps/api/webview'),
  ]);
  return {
    invoke: (command, args) => invoke(command, args),
    onState: (cb) => listen<Snapshot>('eco://state', (e) => cb(e.payload)),
    onToast: (cb) => listen<Toast>('eco://toast', (e) => cb(e.payload)),
    onFileDrop: (cb) =>
      getCurrentWebview().onDragDropEvent(({ payload }) => {
        // Tauri отдаёт физические пиксели; DOM живёт в CSS-пикселях.
        const ratio = window.devicePixelRatio || 1;
        if (payload.type === 'over' || payload.type === 'enter') {
          cb({ type: 'over', x: payload.position.x / ratio, y: payload.position.y / ratio });
        } else if (payload.type === 'drop') {
          cb({ type: 'drop', x: payload.position.x / ratio, y: payload.position.y / ratio, paths: payload.paths });
        } else {
          cb({ type: 'leave' });
        }
      }),
  };
}

let backendPromise: Promise<Backend> | null = null;

export function backend(): Promise<Backend> {
  backendPromise ??= inTauri ? tauriBackend() : import('./mock').then((m) => m.mockBackend());
  return backendPromise;
}

async function call<T = void>(command: string, args?: Record<string, unknown>): Promise<T> {
  return (await backend()).invoke<T>(command, args);
}

/** Типизированные команды (имена аргументов — camelCase, Tauri сам переводит в snake_case). */
export const api = {
  getSnapshot: () => call<Snapshot>('get_snapshot'),
  respondPairing: (id: number, accept: boolean) => call<boolean>('respond_pairing', { id, accept }),
  pairDevice: (deviceId: string) => call('pair_device', { deviceId }),
  connectAddress: (address: string) => call('connect_address', { address }),
  issuePairingToken: () => call<string>('issue_pairing_token'),
  clearPairingToken: () => call('clear_pairing_token'),
  unpairDevice: (deviceId: string) => call('unpair_device', { deviceId }),
  sendFiles: (deviceId: string, paths: string[]) => call('send_files', { deviceId, paths }),
  pickAndSend: (deviceId: string) => call('pick_and_send', { deviceId }),
  acceptOffer: (transferId: string) => call('accept_offer', { transferId }),
  rejectOffer: (transferId: string) => call('reject_offer', { transferId }),
  cancelTransfer: (transferId: string) => call('cancel_transfer', { transferId }),
  clearFinished: () => call('clear_finished'),
  setClipboardEnabled: (enabled: boolean) => call('set_clipboard_enabled', { enabled }),
  setDeviceName: (name: string) => call('set_device_name', { name }),
  chooseDownloadDir: () => call('choose_download_dir'),
  openDownloadDir: () => call('open_download_dir'),
  revealFile: (path: string) => call('reveal_file', { path }),
  setShortcutsEnabled: (enabled: boolean) => call('set_shortcuts_enabled', { enabled }),
  regenerateShortcutsToken: () => call('regenerate_shortcuts_token'),
  setLanguage: (language: string) => call('set_language', { language }),
};
