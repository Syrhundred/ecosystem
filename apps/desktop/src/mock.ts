/**
 * Заглушка бэкенда для разработки UI в обычном браузере (`pnpm dev`).
 * Сценарий выбирается параметром адреса: `?mock=pairing`, `?mock=offer`,
 * `?mock=empty`. В сборку Tauri попадает отдельным чанком и не загружается.
 */

import { resolveLang } from '@ecosystem/i18n';

import type { Backend, Snapshot, Toast } from './api';

const now = Date.now();
const MB = 1024 * 1024;

function baseSnapshot(): Snapshot {
  // `?lang=en|ru` — язык заглушки; по умолчанию — язык браузера.
  const langParam = new URLSearchParams(location.search).get('lang');
  const en = resolveLang(langParam === 'en' || langParam === 'ru' ? langParam : 'auto', navigator.language) === 'en';
  return {
    language: resolveLang(langParam === 'en' || langParam === 'ru' ? langParam : 'auto', navigator.language),
    languageSetting: langParam ?? 'auto',
    device: {
      id: '19905d9d-60b1-4952-9a66-b04396a3e731',
      name: 'Workstation',
      platform: 'linux',
      listenAddr: '0.0.0.0:47001',
      fingerprint: 'bab3723024f766cc5709439d8e2c12e4',
      lanAddresses: ['192.168.1.15:47001', '10.8.0.2:47001'],
    },
    clipboardEnabled: true,
    clipboardAvailable: true,
    downloadDir: '/home/user/Downloads/Ecosystem',
    restartRequired: false,
    devices: [
      { id: 'a1', name: 'MacBook Pro', platform: 'macos', status: 'connected', paired: true, address: '192.168.1.21:47001', connecting: false },
      { id: 'a2', name: 'Pixel 8', platform: 'android', status: 'connected', paired: true, address: '192.168.1.34:47001', connecting: false },
      { id: 'a3', name: 'Office PC', platform: 'windows', status: 'discovered', paired: false, address: '192.168.1.40:47001', connecting: false },
      { id: 'a4', name: 'iPhone', platform: 'ios', status: 'offline', paired: true, address: null, connecting: false },
    ],
    pairings: [],
    offers: [],
    transfers: [
      {
        id: 't1', peerId: 'a1', peerName: 'MacBook Pro', direction: 'send', state: 'active',
        files: ['presentation.key', 'notes.md'], total: 480 * MB, done: 173 * MB, resumed: 0,
        saved: [], error: null, startedAt: now - 3200, finishedAt: null,
      },
      {
        id: 't2', peerId: 'a2', peerName: 'Pixel 8', direction: 'receive', state: 'done',
        files: ['IMG_2041.jpg', 'IMG_2042.jpg', 'IMG_2043.jpg'], total: 14 * MB, done: 14 * MB, resumed: 0,
        saved: ['/home/user/Downloads/Ecosystem/IMG_2041.jpg'], error: null, startedAt: now - 120_000, finishedAt: now - 118_000,
      },
      {
        id: 't3', peerId: 'a1', peerName: 'MacBook Pro', direction: 'receive', state: 'failed',
        files: ['backup.tar'], total: 2048 * MB, done: 512 * MB, resumed: 0,
        saved: [], error: 'peer disconnected', startedAt: now - 900_000, finishedAt: now - 880_000,
      },
    ],
    shortcuts: {
      enabled: true,
      running: true,
      urls: ['http://192.168.1.15:47002/v1/clipboard?t=3kQ9ZxT7mB2vLp8RwN4cYd', 'http://10.8.0.2:47002/v1/clipboard?t=3kQ9ZxT7mB2vLp8RwN4cYd'],
      error: null,
    },
    // В настоящем приложении эти строки формирует бэкенд на выбранном языке.
    activity: en
      ? [
          { id: 3, at: now - 8_000, kind: 'received', peerName: 'Pixel 8', summary: 'Text “Meeting moved to 3:30 PM”' },
          { id: 2, at: now - 95_000, kind: 'sent', peerName: null, summary: 'Image 1920×1080 (812 KB) → 2 devices' },
          { id: 1, at: now - 600_000, kind: 'sent', peerName: null, summary: 'Text “https://tauri.app/start/” → 2 devices' },
        ]
      : [
          { id: 3, at: now - 8_000, kind: 'received', peerName: 'Pixel 8', summary: 'Текст «Встреча перенесена на 15:30»' },
          { id: 2, at: now - 95_000, kind: 'sent', peerName: null, summary: 'Картинка 1920×1080 (812 КБ) → 2 устр.' },
          { id: 1, at: now - 600_000, kind: 'sent', peerName: null, summary: 'Текст «https://tauri.app/start/» → 2 устр.' },
        ],
  };
}

function scenario(): Snapshot {
  const s = baseSnapshot();
  const mode = new URLSearchParams(location.search).get('mock');
  if (mode === 'pairing') {
    s.pairings.push({ id: 1, code: '308750', deviceName: 'Office PC', platform: 'windows', address: '192.168.1.40:52110', inbound: true });
  } else if (mode === 'offer') {
    s.offers.push({
      transferId: 'o1', fromId: 'a2', fromName: 'Pixel 8', totalSize: 38 * MB, receivedAt: now,
      files: [
        { name: 'VID_20260925.mp4', size: 31 * MB },
        { name: 'IMG_3001.jpg', size: 4 * MB },
        { name: 'IMG_3002.jpg', size: 3 * MB },
      ],
    });
  } else if (mode === 'shortcuts') {
    s.activity.unshift({ id: 9, at: now - 4_000, kind: 'received', peerName: 'iPhone (Shortcuts)', summary: 'Text “Copied on iPhone”' });
  } else if (mode === 'phone') {
    s.devices = s.devices.filter((d) => d.platform !== 'ios');
  } else if (mode === 'empty') {
    s.devices = [];
    s.transfers = [];
    s.activity = [];
  }
  return s;
}

export function mockBackend(): Backend {
  let state = scenario();
  const stateListeners = new Set<(s: Snapshot) => void>();
  const toastListeners = new Set<(t: Toast) => void>();
  const publish = () => stateListeners.forEach((cb) => cb(structuredClone(state)));
  const toast = (t: Toast) => toastListeners.forEach((cb) => cb(t));

  // Живой прогресс активной передачи.
  setInterval(() => {
    const t = state.transfers.find((x) => x.state === 'active');
    if (!t) return;
    t.done = Math.min(t.total, t.done + 9 * MB);
    if (t.done === t.total) {
      t.state = 'done';
      t.finishedAt = Date.now();
    }
    publish();
  }, 400);

  return {
    async invoke<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
      switch (command) {
        case 'get_snapshot':
          return structuredClone(state) as T;
        case 'respond_pairing':
          state.pairings = state.pairings.filter((p) => p.id !== args.id);
          break;
        case 'accept_offer':
        case 'reject_offer':
          state.offers = state.offers.filter((o) => o.transferId !== args.transferId);
          break;
        case 'set_clipboard_enabled':
          state = { ...state, clipboardEnabled: Boolean(args.enabled) };
          break;
        case 'clear_finished':
          state.transfers = state.transfers.filter((t) => t.state === 'active' || t.state === 'waiting');
          break;
        // Токен фиксированный: в браузере спаривать всё равно некого.
        case 'issue_pairing_token':
          return 'MOCKtoken0123456789abc' as T;
        case 'clear_pairing_token':
          break;
        case 'pair_device': {
          const d = state.devices.find((x) => x.id === args.deviceId);
          if (d) d.connecting = true;
          break;
        }
        case 'set_language':
          state = {
            ...state,
            languageSetting: String(args.language),
            language: resolveLang(args.language as 'auto' | 'en' | 'ru', navigator.language),
          };
          break;
        case 'set_shortcuts_enabled':
          state = { ...state, shortcuts: { ...state.shortcuts, enabled: Boolean(args.enabled), running: Boolean(args.enabled) } };
          break;
        case 'set_device_name':
          state = { ...state, restartRequired: true };
          break;
        default:
          toast({ kind: 'info', message: `mock: ${command}` });
      }
      publish();
      return undefined as T;
    },
    async onState(cb) {
      stateListeners.add(cb);
      return () => stateListeners.delete(cb);
    },
    async onToast(cb) {
      toastListeners.add(cb);
      return () => toastListeners.delete(cb);
    },
    async onFileDrop() {
      return () => {};
    },
  };
}
