/**
 * FILE_TRANSFER на TypeScript — логика `crates/eco-transfer` (см. docs/protocol.md):
 * offer → accept → FILE_CHUNK с окном 4 MiB по ack → complete по каждому файлу.
 *
 * Каждая передача — отдельная async-задача со своей очередью управляющих
 * сообщений; менеджер раскладывает входящее по ключу `пир/transferId`.
 * Докачку телефон поддерживает как отправитель (уважает `resumeFrom`);
 * как получатель он всегда начинает с нуля.
 */

import { sha256 } from '@noble/hashes/sha2.js';
import {
  bytesToHex,
  encodeFileChunk,
  FILE_CHUNK_BYTES,
  FILE_TRANSFER_ACK_EVERY_BYTES,
  FILE_TRANSFER_WINDOW_BYTES,
  newTransferId,
  sanitizeFileName,
  type DeviceId,
  type FileCancelReason,
  type FileChunk,
  type FileMeta,
  type FileRejectReason,
  type FileTransferPayload,
  type FileTransferPurpose,
  type MessageId,
  type Sha256Hex,
  type TransferId,
} from '@ecosystem/protocol';

import type { FileSinkLike, FileStorage, OutgoingFile } from './platform';
import { AsyncQueue, TIMEOUT } from './queue';

export type TransferDirection = 'send' | 'receive';

export interface IncomingOffer {
  from: DeviceId;
  transferId: TransferId;
  purpose: FileTransferPurpose;
  files: FileMeta[];
  totalSize: number;
}

export type TransferEvent =
  | { type: 'offered'; offer: IncomingOffer }
  | { type: 'started'; transferId: TransferId; peer: DeviceId; direction: TransferDirection; total: number; resumed: number }
  | { type: 'progress'; transferId: TransferId; peer: DeviceId; direction: TransferDirection; done: number; total: number }
  | { type: 'fileSaved'; transferId: TransferId; peer: DeviceId; fileIndex: number; uri: string; name: string }
  | { type: 'receivedInMemory'; transferId: TransferId; peer: DeviceId; files: Map<number, Uint8Array> }
  | { type: 'completed'; transferId: TransferId; peer: DeviceId; direction: TransferDirection }
  | { type: 'failed'; transferId: TransferId; peer: DeviceId; direction: TransferDirection; reason: string };

export interface TransferTransport {
  send(peer: DeviceId, payload: FileTransferPayload, replyTo?: MessageId): void;
  sendRaw(peer: DeviceId, frame: Uint8Array): void;
  /** Лимит чанка пира (`capabilities.files.maxChunkBytes`). */
  peerMaxChunk(peer: DeviceId): number;
}

export interface TransferConfig {
  maxInMemoryBytes: number;
  maxChunkBytes: number;
  windowBytes: number;
  ackEveryBytes: number;
  offerTimeoutMs: number;
  idleTimeoutMs: number;
}

export const DEFAULT_TRANSFER_CONFIG: TransferConfig = {
  maxInMemoryBytes: 32 * 1024 * 1024,
  maxChunkBytes: 64 * 1024,
  windowBytes: FILE_TRANSFER_WINDOW_BYTES,
  ackEveryBytes: FILE_TRANSFER_ACK_EVERY_BYTES,
  offerTimeoutMs: 120_000,
  idleTimeoutMs: 30_000,
};

type OutCtl =
  | { kind: 'accept'; resumeFrom: Record<number, number> }
  | { kind: 'reject'; reason: FileRejectReason }
  | { kind: 'ack'; fileIndex: number; received: number }
  | { kind: 'complete'; fileIndex: number; verified: boolean }
  | { kind: 'cancel'; reason: string; notify: FileCancelReason | null };

type InCtl =
  | { kind: 'chunk'; chunk: FileChunk }
  | { kind: 'cancel'; reason: string; notify: FileCancelReason | null };

type Route =
  | { kind: 'out'; queue: AsyncQueue<OutCtl> }
  | { kind: 'pending'; offer: IncomingOffer; messageId: MessageId; chunkSize: number; timer: ReturnType<typeof setTimeout> }
  | { kind: 'in'; queue: AsyncQueue<InCtl> };

class Failure extends Error {
  constructor(message: string, readonly notify: FileCancelReason | null = null) {
    super(message);
  }
}

/** Ограничитель частоты событий прогресса. */
class Throttle {
  private last = 0;
  ready(force: boolean): boolean {
    const now = Date.now();
    if (force || now - this.last >= 200) {
      this.last = now;
      return true;
    }
    return false;
  }
}

export class TransferManager {
  private routes = new Map<string, Route>();
  private listeners = new Set<(e: TransferEvent) => void>();

  constructor(
    private readonly transport: TransferTransport,
    private readonly config: TransferConfig = DEFAULT_TRANSFER_CONFIG,
  ) {}

  on(listener: (e: TransferEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  // ─── входящие события сессии ──────────────────────────────────────────────

  handleMessage(from: DeviceId, messageId: MessageId, p: FileTransferPayload): void {
    const key = keyOf(from, p.transferId);
    if (p.action === 'offer') return this.onOffer(from, messageId, p);
    const route = this.routes.get(key);
    if (!route) return;
    if (route.kind === 'out') {
      switch (p.action) {
        case 'accept':
          return route.queue.push({ kind: 'accept', resumeFrom: p.resumeFrom ?? {} });
        case 'reject':
          return route.queue.push({ kind: 'reject', reason: p.reason });
        case 'ack':
          return route.queue.push({ kind: 'ack', fileIndex: p.fileIndex, received: p.received });
        case 'complete':
          return route.queue.push({ kind: 'complete', fileIndex: p.fileIndex, verified: p.verified });
        case 'cancel':
          return route.queue.push({ kind: 'cancel', reason: `cancelled by peer (${p.reason})`, notify: null });
      }
    } else if (p.action === 'cancel') {
      if (route.kind === 'in') route.queue.push({ kind: 'cancel', reason: `cancelled by peer (${p.reason})`, notify: null });
      else {
        clearTimeout(route.timer);
        this.routes.delete(key);
        this.emit({ type: 'failed', transferId: p.transferId, peer: from, direction: 'receive', reason: 'offer withdrawn by sender' });
      }
    }
  }

  handleChunk(from: DeviceId, chunk: FileChunk): void {
    const route = this.routes.get(keyOf(from, chunk.transferId));
    if (route?.kind === 'in') route.queue.push({ kind: 'chunk', chunk });
  }

  handleDisconnect(peer: DeviceId): void {
    for (const [key, route] of this.routes) {
      if (!key.startsWith(`${peer}/`)) continue;
      if (route.kind === 'pending') {
        clearTimeout(route.timer);
        this.routes.delete(key);
        this.emit({ type: 'failed', transferId: route.offer.transferId, peer, direction: 'receive', reason: 'peer disconnected' });
      } else {
        route.queue.push({ kind: 'cancel', reason: 'peer disconnected', notify: null });
      }
    }
  }

  // ─── API ─────────────────────────────────────────────────────────────────

  /** Отправляет файлы; хеши считаются потоково до отправки предложения. */
  async sendFiles(
    peer: DeviceId,
    files: OutgoingFile[],
    purpose: FileTransferPurpose = 'file',
    transferId: TransferId = newTransferId(),
  ): Promise<TransferId> {
    if (files.length === 0) throw new Error('nothing to send');
    const metas: FileMeta[] = [];
    for (const [index, f] of files.entries()) {
      metas.push({ index, name: f.name, size: f.size, mime: f.mime, sha256: await hashFile(f) });
    }
    const key = keyOf(peer, transferId);
    if (this.routes.has(key)) throw new Error(`transfer ${transferId} already exists`);
    const queue = new AsyncQueue<OutCtl>();
    this.routes.set(key, { kind: 'out', queue });
    const chunkSize = Math.max(1, Math.min(FILE_CHUNK_BYTES, this.transport.peerMaxChunk(peer)));
    void this.runOutgoing(peer, transferId, purpose, metas, files, chunkSize, queue);
    return transferId;
  }

  accept(peer: DeviceId, transferId: TransferId, destination: FileStorage | 'memory'): void {
    const key = keyOf(peer, transferId);
    const route = this.routes.get(key);
    if (route?.kind !== 'pending') throw new Error('offer is no longer pending');
    if (destination === 'memory' && route.offer.totalSize > this.config.maxInMemoryBytes) {
      throw new Error('too large to receive in memory');
    }
    clearTimeout(route.timer);
    const queue = new AsyncQueue<InCtl>();
    this.routes.set(key, { kind: 'in', queue });
    void this.runIncoming(route.offer, route.messageId, route.chunkSize, destination, queue);
  }

  reject(peer: DeviceId, transferId: TransferId, reason: FileRejectReason = 'declined'): void {
    const key = keyOf(peer, transferId);
    const route = this.routes.get(key);
    if (route?.kind !== 'pending') return;
    clearTimeout(route.timer);
    this.routes.delete(key);
    this.transport.send(peer, { action: 'reject', transferId, reason }, route.messageId);
  }

  cancel(peer: DeviceId, transferId: TransferId): void {
    const route = this.routes.get(keyOf(peer, transferId));
    if (!route) return;
    if (route.kind === 'pending') return this.reject(peer, transferId);
    route.queue.push({ kind: 'cancel', reason: 'cancelled', notify: 'user' });
  }

  // ─── внутреннее ──────────────────────────────────────────────────────────

  private emit(e: TransferEvent): void {
    for (const l of this.listeners) l(e);
  }

  private onOffer(from: DeviceId, messageId: MessageId, p: Extract<FileTransferPayload, { action: 'offer' }>): void {
    const sum = p.files.reduce((n, f) => n + f.size, 0);
    const reject = (reason: FileRejectReason) =>
      this.transport.send(from, { action: 'reject', transferId: p.transferId, reason }, messageId);
    if (p.files.some((f, i) => f.index !== i) || sum !== p.totalSize || p.chunkSize > this.config.maxChunkBytes) {
      return reject('declined');
    }
    if (p.purpose === 'clipboard' && p.totalSize > this.config.maxInMemoryBytes) return reject('too_large');
    const key = keyOf(from, p.transferId);
    if (this.routes.has(key)) return;

    const offer: IncomingOffer = { from, transferId: p.transferId, purpose: p.purpose, files: p.files, totalSize: p.totalSize };
    const timer = setTimeout(() => {
      if (this.routes.get(key)?.kind === 'pending') {
        this.reject(from, p.transferId);
        this.emit({ type: 'failed', transferId: p.transferId, peer: from, direction: 'receive', reason: 'offer timed out' });
      }
    }, this.config.offerTimeoutMs);
    this.routes.set(key, { kind: 'pending', offer, messageId, chunkSize: p.chunkSize, timer });
    this.emit({ type: 'offered', offer });
  }

  private async runOutgoing(
    peer: DeviceId,
    transferId: TransferId,
    purpose: FileTransferPurpose,
    metas: FileMeta[],
    files: OutgoingFile[],
    chunkSize: number,
    queue: AsyncQueue<OutCtl>,
  ): Promise<void> {
    const total = metas.reduce((n, f) => n + f.size, 0);
    const cfg = this.config;
    try {
      this.transport.send(peer, { action: 'offer', transferId, purpose, files: metas, totalSize: total, chunkSize });

      // Ожидание решения.
      let resumeFrom: Record<number, number> = {};
      for (;;) {
        const ctl = await queue.next(cfg.offerTimeoutMs + cfg.idleTimeoutMs);
        if (ctl === TIMEOUT) throw new Failure('no answer to offer', 'timeout');
        if (ctl.kind === 'accept') {
          resumeFrom = ctl.resumeFrom;
          break;
        }
        if (ctl.kind === 'reject') throw new Failure(`rejected (${ctl.reason})`);
        if (ctl.kind === 'cancel') throw new Failure(ctl.reason, ctl.notify);
      }

      const starts = metas.map((m, i) => Math.min(resumeFrom[i] ?? 0, m.size));
      const sent = [...starts];
      const acked = [...starts];
      const completed: (boolean | undefined)[] = metas.map(() => undefined);
      const progress = new Throttle();
      this.emit({ type: 'started', transferId, peer, direction: 'send', total, resumed: sum(starts) });

      const apply = (ctl: OutCtl) => {
        if (ctl.kind === 'ack' && ctl.fileIndex < metas.length) {
          acked[ctl.fileIndex] = Math.max(acked[ctl.fileIndex]!, Math.min(ctl.received, sent[ctl.fileIndex]!));
        } else if (ctl.kind === 'complete' && ctl.fileIndex < metas.length) {
          completed[ctl.fileIndex] = ctl.verified;
          acked[ctl.fileIndex] = sent[ctl.fileIndex]!;
          if (!ctl.verified) throw new Failure(`receiver reported hash mismatch for file ${ctl.fileIndex}`);
        } else if (ctl.kind === 'cancel') {
          throw new Failure(ctl.reason, ctl.notify);
        }
        const done = sum(acked);
        if (progress.ready(done === total)) this.emit({ type: 'progress', transferId, peer, direction: 'send', done, total });
      };

      for (const [i, file] of files.entries()) {
        const size = metas[i]!.size;
        let offset = starts[i]!;
        if (offset >= size) continue;
        const reader = await file.open(offset);
        try {
          while (offset < size) {
            for (const ctl of queue.drain()) apply(ctl);
            // Окно исчерпано — ждём подтверждений получателя.
            while (sum(sent) - sum(acked) >= cfg.windowBytes) {
              const ctl = await queue.next(cfg.idleTimeoutMs);
              if (ctl === TIMEOUT) throw new Failure('receiver stopped acknowledging', 'timeout');
              apply(ctl);
            }
            const data = await reader.read(Math.min(chunkSize, size - offset));
            if (data.length === 0) throw new Failure(`file ${i} shrank while sending`, 'io_error');
            this.transport.sendRaw(peer, encodeFileChunk({ transferId, fileIndex: i, offset, data }));
            offset += data.length;
            sent[i] = offset;
          }
        } finally {
          await reader.close();
        }
      }

      while (completed.some((c) => c === undefined)) {
        const ctl = await queue.next(cfg.idleTimeoutMs);
        if (ctl === TIMEOUT) throw new Failure('no completion from receiver', 'timeout');
        apply(ctl);
      }
      this.finish(peer, transferId, 'send');
    } catch (e) {
      this.fail(peer, transferId, 'send', e);
    }
  }

  private async runIncoming(
    offer: IncomingOffer,
    offerMessage: MessageId,
    chunkSize: number,
    destination: FileStorage | 'memory',
    queue: AsyncQueue<InCtl>,
  ): Promise<void> {
    const { from: peer, transferId, files, totalSize } = offer;
    const sinks: (FileSinkLike | null)[] = files.map(() => null);
    const buffers: Uint8Array[][] = files.map(() => []);
    const received = files.map(() => 0);
    const lastAck = files.map(() => 0);
    const hashers = files.map(() => sha256.create());
    const done = files.map(() => false);
    const inMemory = new Map<number, Uint8Array>();
    const progress = new Throttle();
    let total = 0;

    const finalize = async (i: number) => {
      done[i] = true;
      const verified = bytesToHex(hashers[i]!.digest()) === files[i]!.sha256;
      if (destination === 'memory') {
        if (verified) inMemory.set(i, concat(buffers[i]!, files[i]!.size));
        buffers[i] = [];
      } else {
        const sink = sinks[i] ?? (await destination.createSink(sanitizeFileName(files[i]!.name), files[i]!.size));
        sinks[i] = null;
        if (verified) {
          const uri = await sink.commit();
          this.emit({ type: 'fileSaved', transferId, peer, fileIndex: i, uri, name: sanitizeFileName(files[i]!.name) });
        } else {
          await sink.abort();
        }
      }
      this.transport.send(peer, { action: 'complete', transferId, fileIndex: i, verified });
      if (!verified) throw new Failure(`SHA-256 mismatch in file ${i}`, 'hash_mismatch');
    };

    try {
      this.transport.send(peer, { action: 'accept', transferId }, offerMessage);
      this.emit({ type: 'started', transferId, peer, direction: 'receive', total: totalSize, resumed: 0 });
      for (const [i, f] of files.entries()) if (f.size === 0) await finalize(i);

      while (done.some((d) => !d)) {
        const ctl = await queue.next(this.config.idleTimeoutMs);
        if (ctl === TIMEOUT) throw new Failure('sender went silent', 'timeout');
        if (ctl.kind === 'cancel') throw new Failure(ctl.reason, ctl.notify);

        const { fileIndex: i, offset, data } = ctl.chunk;
        const meta = files[i];
        if (!meta || done[i] || offset !== received[i] || data.length > chunkSize || offset + data.length > meta.size) {
          throw new Failure(`unexpected chunk: file ${i} offset ${offset}`, 'io_error');
        }
        hashers[i]!.update(data);
        if (destination === 'memory') {
          buffers[i]!.push(data.slice());
        } else {
          sinks[i] ??= await destination.createSink(sanitizeFileName(meta.name), meta.size);
          await sinks[i]!.write(data);
        }
        received[i]! += data.length;
        total += data.length;

        const fileDone = received[i] === meta.size;
        if (fileDone || received[i]! - lastAck[i]! >= this.config.ackEveryBytes) {
          lastAck[i] = received[i]!;
          this.transport.send(peer, { action: 'ack', transferId, fileIndex: i, received: received[i]! });
        }
        if (progress.ready(total === totalSize)) {
          this.emit({ type: 'progress', transferId, peer, direction: 'receive', done: total, total: totalSize });
        }
        if (fileDone) await finalize(i);
      }
      if (destination === 'memory') this.emit({ type: 'receivedInMemory', transferId, peer, files: inMemory });
      this.finish(peer, transferId, 'receive');
    } catch (e) {
      for (const s of sinks) await s?.abort().catch(() => {});
      this.fail(peer, transferId, 'receive', e);
    }
  }

  private finish(peer: DeviceId, transferId: TransferId, direction: TransferDirection): void {
    this.routes.delete(keyOf(peer, transferId));
    this.emit({ type: 'completed', transferId, peer, direction });
  }

  private fail(peer: DeviceId, transferId: TransferId, direction: TransferDirection, e: unknown): void {
    this.routes.delete(keyOf(peer, transferId));
    const notify = e instanceof Failure ? e.notify : 'io_error';
    if (notify) {
      try {
        this.transport.send(peer, { action: 'cancel', transferId, reason: notify });
      } catch {
        // соединения уже нет
      }
    }
    this.emit({ type: 'failed', transferId, peer, direction, reason: e instanceof Error ? e.message : String(e) });
  }
}

const keyOf = (peer: string, transferId: string) => `${peer}/${transferId}`;
const sum = (xs: number[]) => xs.reduce((a, b) => a + b, 0);

function concat(parts: Uint8Array[], size: number): Uint8Array {
  const out = new Uint8Array(size);
  let o = 0;
  for (const p of parts) {
    out.set(p, o);
    o += p.length;
  }
  return out;
}

/** SHA-256 файла потоково (1 MiB за раз), без загрузки целиком в память. */
export async function hashFile(file: OutgoingFile): Promise<Sha256Hex> {
  const h = sha256.create();
  const reader = await file.open(0);
  try {
    for (;;) {
      const chunk = await reader.read(1024 * 1024);
      if (chunk.length === 0) break;
      h.update(chunk);
    }
  } finally {
    await reader.close();
  }
  return bytesToHex(h.digest()) as Sha256Hex;
}

/** Файл в памяти (содержимое буфера обмена, тесты). */
export function memoryFile(name: string, mime: string, bytes: Uint8Array): OutgoingFile {
  return {
    name,
    mime,
    size: bytes.length,
    async open(offset) {
      let pos = offset;
      return {
        async read(length) {
          const out = bytes.subarray(pos, pos + length);
          pos += out.length;
          return out;
        },
        async close() {},
      };
    },
  };
}
