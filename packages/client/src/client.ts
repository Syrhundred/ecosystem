/**
 * EcoClient — всё, что нужно мобильному приложению, в одном объекте:
 * подключения к компьютерам, спаривание, буфер обмена и файлы.
 *
 * UI подписывается на неизменяемый снимок состояния (`subscribe`/`getState`,
 * удобно для `useSyncExternalStore`) и вызывает методы-действия.
 */

import {
  base64ToBytes,
  buildClipboardUpdate,
  bytesToBase64,
  CLIPBOARD_MAX_BYTES,
  resolveClipboardUpdate,
  utf8Decode,
  utf8Encode,
  type Capabilities,
  type ClipboardUpdatePayload,
  type DeviceId,
  type HashableRepresentation,
  type PairingLink,
  type Platform,
  type ProtocolMessage,
  type TransferId,
} from '@ecosystem/protocol';

import { connectionCandidates } from './addresses';
import { loadOrCreateIdentity, TrustStore, type Identity } from './identity';
import type { ClientPlatform, OutgoingFile } from './platform';
import { EcoError, PairingDeclinedError, Session, type EcoErrorCode, type PairingRequest } from './session';
import { memoryFile, TransferManager, type TransferEvent } from './transfer';

export type PeerStatus = 'connected' | 'connecting' | 'offline';

export interface PeerState {
  id: string;
  name: string;
  platform: Platform;
  status: PeerStatus;
  address: string | null;
  /** Английский текст последней ошибки подключения. */
  error: string | null;
  /** Код ошибки для перевода в UI (если известен). */
  errorCode: EcoErrorCode | null;
}

export interface PairingPromptState {
  id: number;
  code: string;
  name: string | null;
  address: string;
}

export interface OfferState {
  transferId: string;
  fromId: string;
  fromName: string;
  files: { name: string; size: number }[];
  totalSize: number;
}

export interface TransferState {
  id: string;
  peerId: string;
  peerName: string;
  direction: 'send' | 'receive';
  state: 'waiting' | 'active' | 'done' | 'failed';
  files: string[];
  total: number;
  done: number;
  saved: { uri: string; name: string }[];
  error: string | null;
  startedAt: number;
  finishedAt: number | null;
}

export interface ClipboardEntry {
  id: number;
  at: number;
  direction: 'sent' | 'received';
  peerName: string | null;
  text: string | null;
  /** PNG в base64 — для превью и повторного копирования. */
  imageBase64: string | null;
}

export interface ClientState {
  device: { id: string; name: string; fingerprint: string };
  peers: PeerState[];
  pairing: PairingPromptState | null;
  offers: OfferState[];
  transfers: TransferState[];
  clipboard: ClipboardEntry[];
  autoCopy: boolean;
}

export interface ClientOptions {
  deviceName: string;
  platform: Platform;
  model?: string | undefined;
  appVersion: string;
}

const CAPABILITIES: Capabilities = {
  clipboard: { mimeTypes: ['text/plain', 'image/png'], maxBytes: CLIPBOARD_MAX_BYTES },
  files: { enabled: true, maxChunkBytes: 64 * 1024, maxTransferBytes: 0 },
};
const MAX_CLIPBOARD_ENTRIES = 15;
const MAX_FINISHED_TRANSFERS = 20;
const SETTINGS_KEY = 'eco.settings.v1';

export class EcoClient {
  private listeners = new Set<() => void>();
  private sessions = new Map<string, Session>();
  private connecting = new Set<string>();
  private errors = new Map<string, { message: string; code: EcoErrorCode | null }>();
  private pendingPairing: { id: number; resolve: (ok: boolean) => void } | null = null;
  private pairingSeq = 0;
  private clipboardSeq = 0;
  private lastClipboardHash: string | null = null;
  /** CLIPBOARD_UPDATE, ждущие своих FILE_TRANSFER (ключ `пир/transferId`). */
  private pendingClipboard = new Map<string, ClipboardUpdatePayload>();
  /** Передачи содержимого буфера — не показываем их как «файлы». */
  private clipboardTransfers = new Set<string>();
  private offers = new Map<string, { from: DeviceId; transferId: TransferId }>();
  readonly transfers: TransferManager;
  private state: ClientState;

  private constructor(
    private readonly platform: ClientPlatform,
    private readonly options: ClientOptions,
    readonly identity: Identity,
    private readonly trust: TrustStore,
    autoCopy: boolean,
  ) {
    this.transfers = new TransferManager({
      send: (peer, payload, replyTo) => this.sessionFor(peer).send('FILE_TRANSFER', payload, replyTo),
      sendRaw: (peer, frame) => this.sessionFor(peer).sendRaw(frame),
      peerMaxChunk: (peer) => this.sessions.get(peer)?.peerCapabilities.files.maxChunkBytes ?? 64 * 1024,
    });
    this.transfers.on((e) => this.onTransferEvent(e));
    this.state = {
      device: { id: identity.deviceId, name: options.deviceName, fingerprint: identity.fingerprint },
      peers: [],
      pairing: null,
      offers: [],
      transfers: [],
      clipboard: [],
      autoCopy,
    };
    this.refreshPeers();
  }

  static async create(platform: ClientPlatform, options: ClientOptions): Promise<EcoClient> {
    const [identity, trust, settings] = await Promise.all([
      loadOrCreateIdentity(platform.secureStorage),
      TrustStore.open(platform.storage),
      platform.storage.getItem(SETTINGS_KEY),
    ]);
    const autoCopy = settings ? (JSON.parse(settings) as { autoCopy?: boolean }).autoCopy !== false : true;
    return new EcoClient(platform, options, identity, trust, autoCopy);
  }

  // ─── подписка ────────────────────────────────────────────────────────────

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getState = (): ClientState => this.state;

  private update(patch: Partial<ClientState>): void {
    this.state = { ...this.state, ...patch };
    for (const l of this.listeners) l();
  }

  // ─── подключения ────────────────────────────────────────────────────────

  /** Подключение по QR-коду компьютера (адреса пробуются по очереди). */
  async connectLink(link: PairingLink): Promise<void> {
    await this.connectTo(link.addresses, link.deviceId, {
      expectedFingerprint: link.fingerprint,
      nameHint: link.name,
      pairingToken: link.token,
    });
  }

  /** Подключение по адресу `ip:port`, введённому вручную. */
  async connectAddress(address: string): Promise<void> {
    await this.connectTo([address.trim()], null, {});
  }

  /** Переподключение ко всем спаренным компьютерам (при старте и возврате в приложение). */
  reconnectAll(): void {
    for (const d of this.trust.list()) {
      if (!this.sessions.has(d.deviceId) && !this.connecting.has(d.deviceId) && d.addresses.length > 0) {
        this.connectTo(d.addresses, d.deviceId, { expectedFingerprint: undefined, quiet: true }).catch(() => {});
      }
    }
  }

  disconnect(deviceId: string): void {
    this.sessions.get(deviceId)?.close();
  }

  async unpair(deviceId: string): Promise<void> {
    this.sessions.get(deviceId)?.close('unpaired');
    await this.trust.remove(deviceId);
    this.refreshPeers();
  }

  respondPairing(accept: boolean): void {
    const p = this.pendingPairing;
    this.pendingPairing = null;
    this.update({ pairing: null });
    p?.resolve(accept);
  }

  private async connectTo(
    addresses: string[],
    knownId: string | null,
    opts: {
      expectedFingerprint?: string | undefined;
      nameHint?: string | undefined;
      pairingToken?: string | undefined;
      quiet?: boolean;
    },
  ): Promise<void> {
    const trackId = knownId ?? `addr:${addresses[0]}`;
    if (knownId && this.sessions.has(knownId)) return;
    this.connecting.add(trackId);
    this.errors.delete(trackId);
    this.refreshPeers();
    let lastError: unknown = new EcoError('no_addresses', 'No addresses to connect to');
    try {
      for (const address of connectionCandidates(addresses, knownId)) {
        try {
          const session = await Session.connect(address, {
            identity: this.identity,
            localDevice: {
              id: this.identity.deviceId,
              name: this.options.deviceName,
              platform: this.options.platform,
              appVersion: this.options.appVersion,
              ...(this.options.model && { model: this.options.model }),
            },
            capabilities: CAPABILITIES,
            trust: this.trust,
            platform: this.platform,
            confirmPairing: (req, signal) => this.askPairing(req, signal),
            expectedFingerprint: opts.expectedFingerprint,
            pairingToken: opts.pairingToken,
            nameHint: opts.nameHint,
          });
          this.attach(session);
          return;
        } catch (e) {
          lastError = e;
          // Отказ пользователя/пира — не пробуем остальные адреса.
          if (e instanceof PairingDeclinedError) break;
        }
      }
      if (knownId) {
        this.errors.set(knownId, { message: errorText(lastError), code: lastError instanceof EcoError ? lastError.code : null });
      }
      if (!opts.quiet) throw lastError;
    } finally {
      this.connecting.delete(trackId);
      this.refreshPeers();
    }
  }

  private askPairing(req: PairingRequest, signal: AbortSignal): Promise<boolean> {
    // Новый запрос вытесняет старый (старый считается отклонённым).
    this.pendingPairing?.resolve(false);
    const id = ++this.pairingSeq;
    return new Promise((resolve) => {
      this.pendingPairing = { id, resolve };
      this.update({ pairing: { id, code: req.code, name: req.nameHint ?? null, address: req.address } });
      signal.addEventListener('abort', () => {
        if (this.pendingPairing?.id === id) {
          this.pendingPairing = null;
          this.update({ pairing: null });
          resolve(false);
        }
      });
    });
  }

  private attach(session: Session): void {
    const id = session.peer.id;
    this.sessions.get(id)?.close('replaced');
    this.sessions.set(id, session);
    this.errors.delete(id);
    session.on((e) => {
      if (e.type === 'message') this.onMessage(id as DeviceId, e.message);
      else if (e.type === 'chunk') this.transfers.handleChunk(id as DeviceId, e.chunk);
      else {
        if (this.sessions.get(id) === session) this.sessions.delete(id);
        this.transfers.handleDisconnect(id as DeviceId);
        this.refreshPeers();
      }
    });
    this.refreshPeers();
  }

  private sessionFor(peer: string): Session {
    const s = this.sessions.get(peer);
    if (!s || s.isClosed) throw new EcoError('not_connected', 'Device is not connected');
    return s;
  }

  private refreshPeers(): void {
    const peers: PeerState[] = this.trust.list().map((d) => {
      const s = this.sessions.get(d.deviceId);
      return {
        id: d.deviceId,
        name: s?.peer.name ?? d.name,
        platform: d.platform,
        status: s ? 'connected' : this.connecting.has(d.deviceId) ? 'connecting' : 'offline',
        address: s?.address ?? d.addresses[0] ?? null,
        error: this.errors.get(d.deviceId)?.message ?? null,
        errorCode: this.errors.get(d.deviceId)?.code ?? null,
      };
    });
    // Подключение к ещё неизвестному устройству (по адресу) тоже показываем.
    for (const id of this.connecting) {
      if (id.startsWith('addr:')) {
        peers.push({ id, name: id.slice(5), platform: 'linux', status: 'connecting', address: id.slice(5), error: null, errorCode: null });
      }
    }
    const order: Record<PeerStatus, number> = { connected: 0, connecting: 1, offline: 2 };
    peers.sort((a, b) => order[a.status] - order[b.status] || a.name.localeCompare(b.name));
    this.update({ peers });
  }

  private peerName(id: string): string {
    return this.sessions.get(id)?.peer.name ?? this.trust.findById(id)?.name ?? id.slice(0, 8);
  }

  // ─── буфер обмена ────────────────────────────────────────────────────────

  async setAutoCopy(autoCopy: boolean): Promise<void> {
    this.update({ autoCopy });
    await this.platform.storage.setItem(SETTINGS_KEY, JSON.stringify({ autoCopy }));
  }

  /** Отправляет текст всем подключённым компьютерам. */
  shareText(text: string): number {
    return this.share([{ mime: 'text/plain', bytes: utf8Encode(text) }], { text, image: null });
  }

  /** Отправляет картинку (PNG) всем подключённым компьютерам. */
  shareImagePng(png: Uint8Array): number {
    return this.share([{ mime: 'image/png', bytes: png }], { text: null, image: png });
  }

  private share(reps: HashableRepresentation[], preview: { text: string | null; image: Uint8Array | null }): number {
    let sent = 0;
    const capturedAt = Date.now();
    for (const [id, session] of this.sessions) {
      const allowed = reps.filter((r) => session.peerCapabilities.clipboard.mimeTypes.includes(r.mime));
      if (allowed.length === 0) continue;
      const draft = buildClipboardUpdate(allowed, { origin: this.identity.deviceId, capturedAt });
      if (draft.deferred && !session.peerCapabilities.files.enabled) continue;
      try {
        session.send('CLIPBOARD_UPDATE', draft.payload);
        if (draft.deferred) {
          const { transferId, files } = draft.deferred;
          this.clipboardTransfers.add(`${id}/${transferId}`);
          const outgoing = files.map((f) => memoryFile(`clipboard.${f.mime.split('/')[1]}`, f.mime, f.bytes));
          void this.transfers.sendFiles(id as DeviceId, outgoing, 'clipboard', transferId);
        }
        this.lastClipboardHash = draft.payload.contentHash;
        sent++;
      } catch {
        // соединение пропало — пропускаем устройство
      }
    }
    if (sent > 0) this.addClipboardEntry('sent', null, preview.text, preview.image);
    return sent;
  }

  private async onClipboardUpdate(from: DeviceId, payload: ClipboardUpdatePayload): Promise<void> {
    const transferIds = new Set(payload.items.flatMap((i) => (i.delivery === 'transfer' ? [i.transferId] : [])));
    if (transferIds.size === 1) {
      // Крупная часть придёт отдельной передачей — ждём её.
      this.pendingClipboard.set(`${from}/${[...transferIds][0]}`, payload);
      return;
    }
    if (transferIds.size > 1) return;
    const reps = resolveClipboardUpdate(payload);
    if (reps) await this.applyClipboard(from, payload.contentHash, reps);
  }

  private async applyClipboard(from: DeviceId, hash: string, reps: HashableRepresentation[]): Promise<void> {
    if (hash === this.lastClipboardHash) return;
    this.lastClipboardHash = hash;
    const textRep = reps.find((r) => r.mime === 'text/plain');
    const imageRep = reps.find((r) => r.mime === 'image/png');
    const text = textRep ? utf8Decode(textRep.bytes) : null;
    const image = imageRep?.bytes ?? null;
    this.addClipboardEntry('received', this.peerName(from), text, image);
    if (!this.state.autoCopy || !this.platform.clipboard) return;
    try {
      if (image) await this.platform.clipboard.writeImagePng(image);
      else if (text !== null) await this.platform.clipboard.writeText(text);
    } catch {
      // Буфер недоступен — запись в ленте остаётся, можно скопировать вручную.
    }
  }

  private addClipboardEntry(direction: 'sent' | 'received', peerName: string | null, text: string | null, image: Uint8Array | null) {
    const entry: ClipboardEntry = {
      id: ++this.clipboardSeq,
      at: Date.now(),
      direction,
      peerName,
      text,
      imageBase64: image && image.length <= 4 * 1024 * 1024 ? bytesToBase64(image) : null,
    };
    this.update({ clipboard: [entry, ...this.state.clipboard].slice(0, MAX_CLIPBOARD_ENTRIES) });
  }

  /** Повторно скопировать запись из ленты в системный буфер. */
  async copyEntry(entryId: number): Promise<void> {
    const e = this.state.clipboard.find((x) => x.id === entryId);
    if (!e || !this.platform.clipboard) return;
    if (e.imageBase64) await this.platform.clipboard.writeImagePng(base64ToBytes(e.imageBase64));
    else if (e.text !== null) await this.platform.clipboard.writeText(e.text);
  }

  // ─── файлы ───────────────────────────────────────────────────────────────

  async sendFiles(peerId: string, files: OutgoingFile[]): Promise<void> {
    this.sessionFor(peerId);
    const id = await this.transfers.sendFiles(peerId as DeviceId, files);
    this.upsertTransfer(id, {
      id,
      peerId,
      peerName: this.peerName(peerId),
      direction: 'send',
      state: 'waiting',
      files: files.map((f) => f.name),
      total: files.reduce((n, f) => n + f.size, 0),
      done: 0,
      saved: [],
      error: null,
      startedAt: Date.now(),
      finishedAt: null,
    });
  }

  acceptOffer(transferId: string): void {
    const o = this.offers.get(transferId);
    if (!o) return;
    this.offers.delete(transferId);
    this.transfers.accept(o.from, o.transferId, this.platform.files);
    this.update({ offers: this.state.offers.filter((x) => x.transferId !== transferId) });
  }

  rejectOffer(transferId: string): void {
    const o = this.offers.get(transferId);
    if (!o) return;
    this.offers.delete(transferId);
    this.transfers.reject(o.from, o.transferId);
    this.update({ offers: this.state.offers.filter((x) => x.transferId !== transferId) });
  }

  cancelTransfer(transferId: string): void {
    const t = this.state.transfers.find((x) => x.id === transferId);
    if (t) this.transfers.cancel(t.peerId as DeviceId, t.id as TransferId);
  }

  clearFinishedTransfers(): void {
    this.update({ transfers: this.state.transfers.filter((t) => t.state === 'waiting' || t.state === 'active') });
  }

  // ─── события ─────────────────────────────────────────────────────────────

  private onMessage(from: DeviceId, message: ProtocolMessage): void {
    if (message.type === 'CLIPBOARD_UPDATE') void this.onClipboardUpdate(from, message.payload);
    else if (message.type === 'FILE_TRANSFER') this.transfers.handleMessage(from, message.id, message.payload);
  }

  private onTransferEvent(e: TransferEvent): void {
    if (e.type === 'offered') {
      const { offer } = e;
      const key = `${offer.from}/${offer.transferId}`;
      if (offer.purpose === 'clipboard') {
        if (this.pendingClipboard.has(key)) {
          this.clipboardTransfers.add(key);
          this.transfers.accept(offer.from, offer.transferId, 'memory');
        } else {
          this.transfers.reject(offer.from, offer.transferId);
        }
        return;
      }
      this.offers.set(offer.transferId, { from: offer.from, transferId: offer.transferId });
      this.update({
        offers: [
          ...this.state.offers,
          {
            transferId: offer.transferId,
            fromId: offer.from,
            fromName: this.peerName(offer.from),
            files: offer.files.map((f) => ({ name: f.name, size: f.size })),
            totalSize: offer.totalSize,
          },
        ],
      });
      return;
    }

    const key = `${e.peer}/${e.transferId}`;
    if (this.clipboardTransfers.has(key)) {
      if (e.type === 'receivedInMemory') {
        const payload = this.pendingClipboard.get(key);
        this.pendingClipboard.delete(key);
        const reps = payload && resolveClipboardUpdate(payload, e.files);
        if (payload && reps) void this.applyClipboard(e.peer, payload.contentHash, reps);
      }
      if (e.type === 'completed' || e.type === 'failed') {
        this.clipboardTransfers.delete(key);
        this.pendingClipboard.delete(key);
      }
      return;
    }

    switch (e.type) {
      case 'started': {
        const existing = this.state.transfers.find((t) => t.id === e.transferId);
        const offer = this.state.offers.find((o) => o.transferId === e.transferId);
        this.upsertTransfer(e.transferId, {
          ...(existing ?? {
            id: e.transferId,
            peerId: e.peer,
            peerName: this.peerName(e.peer),
            direction: e.direction,
            files: offer?.files.map((f) => f.name) ?? [],
            saved: [],
            error: null,
            startedAt: Date.now(),
            finishedAt: null,
          }),
          state: 'active',
          total: e.total,
          done: e.resumed,
        } as TransferState);
        break;
      }
      case 'progress':
        this.patchTransfer(e.transferId, { done: e.done, total: e.total });
        break;
      case 'fileSaved': {
        const t = this.state.transfers.find((x) => x.id === e.transferId);
        if (t) this.patchTransfer(e.transferId, { saved: [...t.saved, { uri: e.uri, name: e.name }] });
        break;
      }
      case 'completed': {
        const t = this.state.transfers.find((x) => x.id === e.transferId);
        this.patchTransfer(e.transferId, { state: 'done', done: t?.total ?? 0, finishedAt: Date.now() });
        this.trimTransfers();
        break;
      }
      case 'failed':
        this.patchTransfer(e.transferId, { state: 'failed', error: e.reason, finishedAt: Date.now() });
        this.offers.delete(e.transferId);
        this.update({ offers: this.state.offers.filter((o) => o.transferId !== e.transferId) });
        break;
    }
  }

  private upsertTransfer(id: string, t: TransferState): void {
    const others = this.state.transfers.filter((x) => x.id !== id);
    this.update({ transfers: [t, ...others] });
  }

  private patchTransfer(id: string, patch: Partial<TransferState>): void {
    this.update({ transfers: this.state.transfers.map((t) => (t.id === id ? { ...t, ...patch } : t)) });
  }

  private trimTransfers(): void {
    let finished = 0;
    const transfers = this.state.transfers.filter((t) => t.state === 'active' || t.state === 'waiting' || ++finished <= MAX_FINISHED_TRANSFERS);
    this.update({ transfers });
  }
}

function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}
