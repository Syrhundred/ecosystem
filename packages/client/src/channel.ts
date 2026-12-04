/**
 * Защищённый канал поверх WebSocket — зеркало `crates/eco-net/src/channel.rs`:
 *
 *   WS binary message = одно Noise-сообщение (≤ 65 535 байт)
 *   Noise plaintext   = [flags][fragment…], flags & 0x01 = FIN
 *   логический фрейм  = фрагменты до FIN (≤ 4 MiB)
 */

import { NOISE_MAX_MESSAGE, XXHandshake, type CipherState, type KeyPair } from './noise';
import { utf8Encode } from '@ecosystem/protocol';

const PROLOGUE = utf8Encode('ecosystem/noise/v1');
const FLAG_FIN = 0x01;
const MAX_FRAGMENT = NOISE_MAX_MESSAGE - 16 - 1;
export const MAX_LOGICAL_FRAME = 4 * 1024 * 1024;

/**
 * Минимальный интерфейс WebSocket: подходит стандартный `WebSocket`
 * (браузер, Node ≥ 22, React Native) с `binaryType = 'arraybuffer'`.
 */
export interface WebSocketLike {
  binaryType: string;
  readonly readyState: number;
  send(data: ArrayBuffer): void;
  close(code?: number, reason?: string): void;
  onopen: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  onclose: ((ev: unknown) => void) | null;
  onerror: ((ev: unknown) => void) | null;
}

export class ConnectionClosed extends Error {
  constructor(message = 'connection closed') {
    super(message);
    this.name = 'ConnectionClosed';
  }
}

/** Очередь входящих сообщений WebSocket с `await recv()`. */
export class WsConnection {
  private queue: Uint8Array[] = [];
  private waiters: { resolve: (m: Uint8Array) => void; reject: (e: Error) => void }[] = [];
  private closedError: Error | null = null;
  private closeListeners = new Set<(e: Error) => void>();

  private constructor(private readonly ws: WebSocketLike) {
    ws.binaryType = 'arraybuffer';
    ws.onmessage = (ev) => {
      if (!(ev.data instanceof ArrayBuffer)) {
        return this.fail(new Error('unexpected non-binary WebSocket message'));
      }
      const msg = new Uint8Array(ev.data);
      const waiter = this.waiters.shift();
      if (waiter) waiter.resolve(msg);
      else this.queue.push(msg);
    };
    ws.onclose = () => this.fail(new ConnectionClosed());
    ws.onerror = () => this.fail(new ConnectionClosed('WebSocket error'));
  }

  /** Открывает соединение; `timeoutMs` — на TCP + WebSocket upgrade. */
  static open(factory: () => WebSocketLike, timeoutMs = 5000): Promise<WsConnection> {
    return new Promise((resolve, reject) => {
      const ws = factory();
      const timer = setTimeout(() => {
        ws.close();
        reject(new Error('connection timed out'));
      }, timeoutMs);
      ws.onopen = () => {
        clearTimeout(timer);
        resolve(new WsConnection(ws));
      };
      ws.onerror = () => {
        clearTimeout(timer);
        reject(new Error('connection failed'));
      };
      ws.onclose = () => {
        clearTimeout(timer);
        reject(new Error('connection refused'));
      };
    });
  }

  /** Обёртка над уже открытым сокетом (серверная сторона в тестах). */
  static fromOpen(ws: WebSocketLike): WsConnection {
    return new WsConnection(ws);
  }

  recv(timeoutMs?: number): Promise<Uint8Array> {
    const queued = this.queue.shift();
    if (queued) return Promise.resolve(queued);
    if (this.closedError) return Promise.reject(this.closedError);
    return new Promise((resolve, reject) => {
      const waiter = { resolve, reject };
      this.waiters.push(waiter);
      if (timeoutMs !== undefined) {
        setTimeout(() => {
          const i = this.waiters.indexOf(waiter);
          if (i >= 0) {
            this.waiters.splice(i, 1);
            reject(new Error('timed out'));
          }
        }, timeoutMs);
      }
    });
  }

  send(data: Uint8Array): void {
    if (this.closedError) throw this.closedError;
    // RN принимает только ArrayBuffer — копируем ровно нужный срез.
    this.ws.send(data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength) as ArrayBuffer);
  }

  close(): void {
    this.ws.close();
    this.fail(new ConnectionClosed('closed locally'));
  }

  get isClosed(): boolean {
    return this.closedError !== null;
  }

  onClose(cb: (e: Error) => void): () => void {
    this.closeListeners.add(cb);
    return () => this.closeListeners.delete(cb);
  }

  private fail(err: Error): void {
    if (this.closedError) return;
    this.closedError = err;
    for (const w of this.waiters.splice(0)) w.reject(err);
    for (const cb of this.closeListeners) cb(err);
  }
}

export class SecureChannel {
  private reassembly: Uint8Array[] = [];
  private reassemblySize = 0;

  private constructor(
    readonly conn: WsConnection,
    private readonly sendCipher: CipherState,
    private readonly recvCipher: CipherState,
    readonly remoteStatic: Uint8Array,
    readonly handshakeHash: Uint8Array,
  ) {}

  static async initiator(conn: WsConnection, identity: KeyPair, timeoutMs = 10_000): Promise<SecureChannel> {
    const hs = new XXHandshake(true, identity, PROLOGUE);
    conn.send(hs.writeMessage());
    hs.readMessage(await conn.recv(timeoutMs));
    conn.send(hs.writeMessage());
    const keys = hs.finish();
    return new SecureChannel(conn, keys.send, keys.recv, keys.remoteStatic, keys.handshakeHash);
  }

  static async responder(conn: WsConnection, identity: KeyPair, timeoutMs = 10_000): Promise<SecureChannel> {
    const hs = new XXHandshake(false, identity, PROLOGUE);
    hs.readMessage(await conn.recv(timeoutMs));
    conn.send(hs.writeMessage());
    hs.readMessage(await conn.recv(timeoutMs));
    const keys = hs.finish();
    return new SecureChannel(conn, keys.send, keys.recv, keys.remoteStatic, keys.handshakeHash);
  }

  /** Шифрует и отправляет логический фрейм (с фрагментацией). */
  send(frame: Uint8Array): void {
    if (frame.length > MAX_LOGICAL_FRAME) throw new Error(`frame of ${frame.length} bytes exceeds limit`);
    let offset = 0;
    do {
      const chunk = frame.subarray(offset, offset + MAX_FRAGMENT);
      offset += chunk.length;
      const plain = new Uint8Array(1 + chunk.length);
      plain[0] = offset >= frame.length ? FLAG_FIN : 0;
      plain.set(chunk, 1);
      this.conn.send(this.sendCipher.encryptWithAd(new Uint8Array(0), plain));
    } while (offset < frame.length);
  }

  /** Следующий логический фрейм. Ошибка расшифровки — повод рвать соединение. */
  async recv(timeoutMs?: number): Promise<Uint8Array> {
    for (;;) {
      const message = await this.conn.recv(timeoutMs);
      const plain = this.recvCipher.decryptWithAd(new Uint8Array(0), message);
      if (plain.length === 0) throw new Error('empty Noise payload');
      const fragment = plain.subarray(1);
      this.reassemblySize += fragment.length;
      if (this.reassemblySize > MAX_LOGICAL_FRAME) throw new Error('logical frame too large');
      this.reassembly.push(fragment);
      if ((plain[0]! & FLAG_FIN) !== 0) {
        const out = new Uint8Array(this.reassemblySize);
        let o = 0;
        for (const f of this.reassembly) {
          out.set(f, o);
          o += f.length;
        }
        this.reassembly = [];
        this.reassemblySize = 0;
        return out;
      }
    }
  }

  close(): void {
    this.conn.close();
  }
}
