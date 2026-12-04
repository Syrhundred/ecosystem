/**
 * Клиентская сессия: подключение (всегда инициатор — телефон в Expo Go не
 * может принимать входящие соединения), хендшейк со спариванием и основной
 * цикл. Логика повторяет `establish_outbound` и `run` из
 * `crates/eco-net/src/session.rs`.
 */

import {
  bytesToHex,
  createMessage,
  decodeFrame,
  decodeMessage,
  encodeJsonFrame,
  pairingCode,
  PING_INTERVAL_MS,
  PING_TIMEOUT_MS,
  PROTOCOL_VERSION,
  MIN_PROTOCOL_VERSION,
  WS_PATH,
  type Capabilities,
  type DeviceInfo,
  type FileChunk,
  type MessageId,
  type MessageType,
  type PayloadOf,
  type ProtocolMessage,
} from '@ecosystem/protocol';

import { SecureChannel, WsConnection } from './channel';
import { keyFingerprint, type Identity, type TrustStore } from './identity';
import type { ClientPlatform } from './platform';

const HANDSHAKE_TIMEOUT_MS = 10_000;
const PAIRING_TIMEOUT_MS = 120_000;

export interface PairingRequest {
  code: string;
  address: string;
  fingerprint: string;
  /** Имя из QR-кода, если подключение по нему. */
  nameHint?: string | undefined;
}

export interface SessionOptions {
  identity: Identity;
  localDevice: DeviceInfo;
  capabilities: Capabilities;
  trust: TrustStore;
  platform: Pick<ClientPlatform, 'socket'>;
  /** Спросить пользователя (показать код). `signal` срабатывает, если ждать уже не нужно. */
  confirmPairing(request: PairingRequest, signal: AbortSignal): Promise<boolean>;
  /** Отпечаток ключа из QR-кода: чужой ключ по этому адресу — отказ. */
  expectedFingerprint?: string | undefined;
  /**
   * Одноразовый токен из того же QR-кода. Отправляется только вместе со
   * сверенным отпечатком: иначе токен ушёл бы тому, кто занял адрес, и был бы
   * предъявлен настоящему компьютеру вместо нас.
   */
  pairingToken?: string | undefined;
  nameHint?: string | undefined;
  pingIntervalMs?: number;
  pingTimeoutMs?: number;
}

export type SessionEvent =
  | { type: 'message'; message: ProtocolMessage }
  | { type: 'chunk'; chunk: FileChunk }
  | { type: 'closed'; reason: string };

/**
 * Коды ошибок, которые приложение переводит для пользователя; `message` —
 * английский текст по умолчанию (логи, неизвестный язык).
 */
export type EcoErrorCode =
  | 'fingerprint_mismatch'
  | 'self_connection'
  | 'pairing_declined'
  | 'peer_declined'
  | 'peer_rejected'
  | 'no_addresses'
  | 'not_connected';

export class EcoError extends Error {
  constructor(readonly code: EcoErrorCode, message: string) {
    super(message);
    this.name = 'EcoError';
  }
}

export class PairingDeclinedError extends EcoError {
  constructor(code: 'pairing_declined' | 'peer_declined' | 'peer_rejected' = 'pairing_declined', message = 'Pairing declined') {
    super(code, message);
    this.name = 'PairingDeclinedError';
  }
}

export class Session {
  private listeners = new Set<(e: SessionEvent) => void>();
  private closed = false;
  private pingTimer: ReturnType<typeof setInterval> | null = null;
  private lastSeen = Date.now();
  private pingSeq = 0;

  private constructor(
    private readonly channel: SecureChannel,
    private readonly opts: SessionOptions,
    readonly peer: DeviceInfo,
    readonly peerCapabilities: Capabilities,
    readonly protocol: number,
    readonly address: string,
    readonly fingerprint: string,
  ) {}

  /** Подключается и проходит хендшейк; после успеха сессия уже работает. */
  static async connect(address: string, opts: SessionOptions): Promise<Session> {
    const conn = await WsConnection.open(() => opts.platform.socket(`ws://${address}${WS_PATH}`));
    let channel: SecureChannel;
    try {
      channel = await SecureChannel.initiator(conn, opts.identity.keyPair, HANDSHAKE_TIMEOUT_MS);
    } catch (e) {
      conn.close();
      throw e;
    }
    try {
      return await Session.handshake(channel, address, opts);
    } catch (e) {
      channel.close();
      throw e;
    }
  }

  private static async handshake(channel: SecureChannel, address: string, opts: SessionOptions): Promise<Session> {
    const { identity, trust } = opts;
    const fingerprint = keyFingerprint(channel.remoteStatic);
    if (opts.expectedFingerprint && opts.expectedFingerprint !== fingerprint) {
      throw new EcoError('fingerprint_mismatch', 'Device key does not match the QR code — possible address spoofing');
    }
    if (bytesToHex(channel.remoteStatic) === bytesToHex(identity.keyPair.publicKey)) {
      throw new EcoError('self_connection', 'Cannot connect to itself');
    }
    const trusted = trust.findByKey(channel.remoteStatic);
    // Токен имеет смысл только при сверенном отпечатке (см. SessionOptions).
    const token = opts.expectedFingerprint === fingerprint ? opts.pairingToken : undefined;

    const hello = createMessage(
      'HANDSHAKE',
      {
        device: opts.localDevice,
        protocol: { min: MIN_PROTOCOL_VERSION, max: PROTOCOL_VERSION },
        capabilities: opts.capabilities,
        ...(token !== undefined && { pairingToken: token }),
      },
      { from: identity.deviceId },
    );
    channel.send(encodeJsonFrame(hello));

    // Решение пользователя и ACK пира ждём одновременно: коды появляются
    // на обоих экранах сразу, а отказ любой стороны прерывает ожидание.
    // Спрашивать не о чем, когда QR-код уже свёл обе стороны: отпечаток из
    // него аутентифицировал компьютер, токен — нас перед компьютером.
    const abort = new AbortController();
    const askUser = !trusted && token === undefined;
    const decision = askUser
      ? opts
          .confirmPairing(
            { code: pairingCode(channel.handshakeHash), address, fingerprint, nameHint: opts.nameHint },
            abort.signal,
          )
          .then((ok) => {
            if (!ok) throw new PairingDeclinedError();
          })
      : Promise.resolve();
    // Без токена ответа ждём дольше: там человек сверяет код на втором экране.
    const ackFrame = channel.recv(askUser ? PAIRING_TIMEOUT_MS + HANDSHAKE_TIMEOUT_MS : HANDSHAKE_TIMEOUT_MS);
    let frame: Uint8Array;
    try {
      [, frame] = await Promise.all([decision, ackFrame]);
    } catch (e) {
      abort.abort();
      ackFrame.catch(() => {}); // не оставляем необработанных отказов
      decision.catch(() => {});
      throw e;
    }

    const decoded = decodeFrame(frame);
    if (decoded.kind !== 'json') throw new Error('binary frame during handshake');
    const res = decodeMessage(decoded.json);
    if (!res.ok) throw new Error(`bad HANDSHAKE_ACK: ${res.error}`);
    const ack = res.message;
    if (ack.type === 'ERROR') throw new Error(`peer error: ${ack.payload.message}`);
    if (ack.type !== 'HANDSHAKE_ACK') throw new Error(`expected HANDSHAKE_ACK, got ${ack.type}`);
    if (ack.replyTo !== hello.id) throw new Error('HANDSHAKE_ACK does not reply to our HANDSHAKE');
    if (!ack.payload.accepted) {
      throw ack.payload.reason === 'unpaired'
        ? new PairingDeclinedError('peer_declined', 'The device declined pairing')
        : new PairingDeclinedError('peer_rejected', `Rejected: ${ack.payload.reason}`);
    }
    const { device, protocol, capabilities } = ack.payload;
    if (ack.from !== device.id) throw new Error('envelope `from` differs from device.id');
    if (protocol < MIN_PROTOCOL_VERSION || protocol > PROTOCOL_VERSION) {
      throw new Error(`unsupported protocol version ${protocol}`);
    }
    if (trusted && trusted.deviceId !== device.id) throw new Error('device id does not match the paired key');
    if (!trusted) {
      await trust.add({
        deviceId: device.id,
        name: device.name,
        platform: device.platform,
        publicKey: bytesToHex(channel.remoteStatic),
        pairedAt: Date.now(),
        addresses: [address],
      });
    } else {
      await trust.rememberAddress(device.id, address);
    }

    const session = new Session(channel, opts, device, capabilities, protocol, address, fingerprint);
    session.start();
    return session;
  }

  on(listener: (e: SessionEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  get isClosed(): boolean {
    return this.closed;
  }

  /** Отправляет прикладное сообщение; возвращает его id. */
  send<T extends MessageType>(type: T, payload: PayloadOf<T>, replyTo?: MessageId): MessageId {
    const msg = createMessage(type, payload, {
      from: this.opts.identity.deviceId,
      v: this.protocol,
      ...(replyTo && { replyTo }),
    });
    this.channel.send(encodeJsonFrame(msg));
    return msg.id;
  }

  /** Готовый логический фрейм (FILE_CHUNK). */
  sendRaw(frame: Uint8Array): void {
    this.channel.send(frame);
  }

  close(reason = 'closed locally'): void {
    this.shutdown(reason);
  }

  private start(): void {
    const interval = this.opts.pingIntervalMs ?? PING_INTERVAL_MS;
    const timeout = this.opts.pingTimeoutMs ?? PING_TIMEOUT_MS;
    this.pingTimer = setInterval(() => {
      if (Date.now() - this.lastSeen > timeout) return this.shutdown('ping timeout');
      try {
        this.send('PING', { seq: ++this.pingSeq });
      } catch (e) {
        this.shutdown(String(e));
      }
    }, interval);
    void this.readLoop();
  }

  private async readLoop(): Promise<void> {
    while (!this.closed) {
      let frame: Uint8Array;
      try {
        frame = await this.channel.recv();
      } catch (e) {
        return this.shutdown(e instanceof Error ? e.message : String(e));
      }
      this.lastSeen = Date.now();
      try {
        this.handleFrame(frame);
      } catch (e) {
        return this.shutdown(e instanceof Error ? e.message : String(e));
      }
    }
  }

  private handleFrame(frame: Uint8Array): void {
    const decoded = decodeFrame(frame);
    if (decoded.kind === 'chunk') return this.emit({ type: 'chunk', chunk: decoded.chunk });

    const res = decodeMessage(decoded.json);
    if (!res.ok) {
      // Как и на десктопе: сообщаем об ошибке, но соединение держим.
      this.send('ERROR', { code: res.code, message: res.error, fatal: false }, res.id);
      return;
    }
    const message = res.message;
    if (message.from !== this.peer.id) throw new Error(`peer sent a message on behalf of ${message.from}`);
    switch (message.type) {
      case 'PING':
        this.send('PONG', { seq: message.payload.seq }, message.id);
        return;
      case 'PONG':
        return;
      case 'HANDSHAKE':
      case 'HANDSHAKE_ACK':
        this.send('ERROR', { code: 'bad_message', message: 'handshake already completed', fatal: false }, message.id);
        return;
      case 'ERROR':
        if (message.payload.fatal) throw new Error(`peer reported fatal error: ${message.payload.message}`);
    }
    this.emit({ type: 'message', message });
  }

  private emit(e: SessionEvent): void {
    for (const l of this.listeners) l(e);
  }

  private shutdown(reason: string): void {
    if (this.closed) return;
    this.closed = true;
    if (this.pingTimer) clearInterval(this.pingTimer);
    this.channel.close();
    this.emit({ type: 'closed', reason });
  }
}
