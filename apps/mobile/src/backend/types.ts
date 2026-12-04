/**
 * Что экран ждёт от ядра, чем бы оно ни было.
 *
 * Бэкендов два: TypeScript-клиент (`packages/client`, iOS и Expo Go) и
 * нативное ядро на Rust в foreground-сервисе (Android). Экран и модальные
 * окна о разнице не знают — они работают с этим интерфейсом и со снимком
 * `ClientState`.
 *
 * Снимок переиспользуется из `@ecosystem/client` намеренно: те же поля
 * отдаёт Rust (`crates/eco-mobile/src/dto.rs`), так что мирок один, а не
 * два. Правило то же, что у десктопа (`dto.rs` ↔ `api.ts`): форма снимка
 * правится в обоих местах сразу.
 *
 * Почему не «ещё один EcoClient»: у него приватные поля, а значит его тип
 * номинальный — реализовать его вторым классом TypeScript не даст.
 */

import type {
  ClientState,
  ClipboardEntry,
  OfferState,
  PairingPromptState,
  PeerState,
  TransferState,
} from '@ecosystem/client';
import type { PairingLink } from '@ecosystem/protocol';

export type { ClientState, ClipboardEntry, OfferState, PairingPromptState, PeerState, TransferState };

/**
 * Выбранный пользователем файл. Одинаково понятен обоим бэкендам: TS-клиент
 * прочитает его через expo-file-system, Kotlin — через ContentResolver.
 * Поэтому здесь URI, а не колбэк-читалка: её нативное ядро вызвать не может.
 */
export interface PickedFile {
  uri: string;
  name: string;
  mime: string;
  size: number | null;
}

/** Что умеет бэкенд — UI прячет недоступное, а не падает. */
export interface BackendCapabilities {
  kind: 'ts' | 'native';
  /** Компьютеры находятся сами (mDNS). */
  discovery: boolean;
  /** Синхронизация продолжается при свёрнутом приложении. */
  background: boolean;
  /** Нужен внешний цикл `reconnectAll()`: у TS-клиента соединения рвутся в фоне. */
  needsPolling: boolean;
}

export interface EcoBackend {
  readonly capabilities: BackendCapabilities;

  /** Стабильные ссылки: их напрямую получает `useSyncExternalStore`. */
  subscribe: (listener: () => void) => () => void;
  getState: () => ClientState;

  connectLink(link: PairingLink): Promise<void>;
  connectAddress(address: string): Promise<void>;
  reconnectAll(): void;
  disconnect(deviceId: string): void;
  unpair(deviceId: string): Promise<void>;
  respondPairing(accept: boolean): void;

  setAutoCopy(autoCopy: boolean): Promise<void>;
  /** Возвращает число компьютеров, которым ушло содержимое. */
  shareText(text: string): Promise<number>;
  shareImagePng(png: Uint8Array): Promise<number>;
  copyEntry(entryId: number): Promise<void>;

  sendFiles(peerId: string, files: PickedFile[]): Promise<void>;
  acceptOffer(transferId: string): void;
  rejectOffer(transferId: string): void;
  cancelTransfer(transferId: string): void;
  clearFinishedTransfers(): void;
}
