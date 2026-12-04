/**
 * Бэкенд поверх TS-клиента (`packages/client`) — iOS и Expo Go.
 *
 * Тонкая обёртка: вся логика протокола в `EcoClient`. Асинхронными сделаны
 * только `shareText`/`shareImagePng`, чтобы совпасть с нативным ядром, где
 * ответ приезжает из другого процесса.
 */

import { EcoClient, type ClientOptions, type ClientState } from '@ecosystem/client';
import type { PairingLink } from '@ecosystem/protocol';

import { createPlatform, outgoingFromUri } from '../platform';
import type { BackendCapabilities, EcoBackend, PickedFile } from './types';

export class TsBackend implements EcoBackend {
  readonly capabilities: BackendCapabilities = {
    kind: 'ts',
    // В Expo Go нет ни mDNS, ни работы в фоне: телефон всегда инициатор и
    // переподключается сам, пока экран открыт.
    discovery: false,
    background: false,
    needsPolling: true,
  };

  private constructor(private readonly client: EcoClient) {}

  static async create(options: ClientOptions): Promise<TsBackend> {
    return new TsBackend(await EcoClient.create(createPlatform(), options));
  }

  // Стрелочные поля: `useSyncExternalStore` требует стабильных ссылок.
  subscribe = (listener: () => void): (() => void) => this.client.subscribe(listener);
  getState = (): ClientState => this.client.getState();

  connectLink = (link: PairingLink): Promise<void> => this.client.connectLink(link);
  connectAddress = (address: string): Promise<void> => this.client.connectAddress(address);
  reconnectAll = (): void => this.client.reconnectAll();
  disconnect = (deviceId: string): void => this.client.disconnect(deviceId);
  unpair = (deviceId: string): Promise<void> => this.client.unpair(deviceId);
  respondPairing = (accept: boolean): void => this.client.respondPairing(accept);

  setAutoCopy = (autoCopy: boolean): Promise<void> => this.client.setAutoCopy(autoCopy);
  shareText = (text: string): Promise<number> => Promise.resolve(this.client.shareText(text));
  shareImagePng = (png: Uint8Array): Promise<number> =>
    Promise.resolve(this.client.shareImagePng(png));
  copyEntry = (entryId: number): Promise<void> => this.client.copyEntry(entryId);

  sendFiles = (peerId: string, files: PickedFile[]): Promise<void> =>
    this.client.sendFiles(
      peerId,
      files.map((f) => outgoingFromUri(f.uri, f.name, f.mime, f.size)),
    );

  acceptOffer = (transferId: string): void => this.client.acceptOffer(transferId);
  rejectOffer = (transferId: string): void => this.client.rejectOffer(transferId);
  cancelTransfer = (transferId: string): void => this.client.cancelTransfer(transferId);
  clearFinishedTransfers = (): void => this.client.clearFinishedTransfers();
}
