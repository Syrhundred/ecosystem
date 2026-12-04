/**
 * Создание, сериализация и *валидация* сообщений.
 *
 * Всё, что пришло из сети, — недоверенные данные, даже после Noise
 * (спаренное устройство может быть скомпрометировано или просто иметь баг).
 * `decodeMessage` проверяет структуру до того, как объект попадёт в
 * бизнес-логику, и возвращает типизированный результат вместо исключения.
 */

import { PROTOCOL_VERSION } from './constants';
import { isUuid, newMessageId } from './ids';
import { isPairingToken, PAIRING_TOKEN_LENGTH } from './pairing';
import {
  MESSAGE_TYPES,
  type ErrorCode,
  type MessageType,
  type PayloadOf,
  type ProtocolMessage,
} from './messages';
import type { DeviceId, MessageId } from './types';
import { CLIPBOARD_MIME_TYPES, PLATFORMS } from './types';

// ─────────────────────────────────────────────────────────────────────────────
// Создание / сериализация
// ─────────────────────────────────────────────────────────────────────────────

export interface CreateOptions {
  from: DeviceId;
  replyTo?: MessageId;
  /** Согласованная версия; по умолчанию — текущая. */
  v?: number;
}

/** Собирает типобезопасное сообщение: payload проверяется по `type` на этапе компиляции. */
export function createMessage<T extends MessageType>(
  type: T,
  payload: PayloadOf<T>,
  { from, replyTo, v = PROTOCOL_VERSION }: CreateOptions,
): Extract<ProtocolMessage, { type: T }> {
  return {
    v,
    type,
    id: newMessageId(),
    from,
    ts: Date.now(),
    ...(replyTo !== undefined && { replyTo }),
    payload,
  } as Extract<ProtocolMessage, { type: T }>;
}

export const encodeMessage = (message: ProtocolMessage): string => JSON.stringify(message);

// ─────────────────────────────────────────────────────────────────────────────
// Декодирование
// ─────────────────────────────────────────────────────────────────────────────

export type DecodeResult =
  | { ok: true; message: ProtocolMessage }
  | {
      ok: false;
      code: Extract<ErrorCode, 'bad_message' | 'unsupported_type'>;
      error: string;
      /** id исходного сообщения, если его удалось прочитать, — для `replyTo` в ERROR. */
      id?: MessageId;
    };

export function decodeMessage(json: string): DecodeResult {
  let raw: unknown;
  try {
    raw = JSON.parse(json);
  } catch {
    return { ok: false, code: 'bad_message', error: 'invalid JSON' };
  }

  const id = isRecord(raw) && isUuid(raw.id) ? (raw.id as MessageId) : undefined;
  const fail = (code: 'bad_message' | 'unsupported_type', error: string): DecodeResult => ({
    ok: false,
    code,
    error,
    ...(id !== undefined && { id }),
  });

  try {
    const env = record(raw, '$');
    int(env.v, '$.v', 1);
    uuid(env.id, '$.id');
    uuid(env.from, '$.from');
    int(env.ts, '$.ts', 0);
    if (env.replyTo !== undefined) uuid(env.replyTo, '$.replyTo');

    const type = str(env.type, '$.type');
    if (!(MESSAGE_TYPES as readonly string[]).includes(type)) {
      return fail('unsupported_type', `unknown message type "${type}"`);
    }
    PAYLOAD_VALIDATORS[type as MessageType](record(env.payload, '$.payload'), '$.payload');
    return { ok: true, message: raw as ProtocolMessage };
  } catch (e) {
    if (e instanceof ValidationError) return fail('bad_message', e.message);
    throw e;
  }
}

// ─────────────────────────────────────────────────────────────────────────────
// Валидаторы payload
// ─────────────────────────────────────────────────────────────────────────────

type Obj = Record<string, unknown>;
type Validator = (p: Obj, path: string) => void;

const deviceInfo = (v: unknown, path: string) => {
  const d = record(v, path);
  uuid(d.id, `${path}.id`);
  str(d.name, `${path}.name`, 1, 128);
  oneOf(d.platform, PLATFORMS, `${path}.platform`);
  if (d.model !== undefined) str(d.model, `${path}.model`, 0, 128);
  str(d.appVersion, `${path}.appVersion`, 1, 64);
};

const versionRange = (v: unknown, path: string) => {
  const r = record(v, path);
  const min = int(r.min, `${path}.min`, 1);
  const max = int(r.max, `${path}.max`, 1);
  if (min > max) throw new ValidationError(`${path}: min > max`);
};

const capabilities = (v: unknown, path: string) => {
  const c = record(v, path);
  const cb = record(c.clipboard, `${path}.clipboard`);
  array(cb.mimeTypes, `${path}.clipboard.mimeTypes`).forEach((m, i) =>
    oneOf(m, CLIPBOARD_MIME_TYPES, `${path}.clipboard.mimeTypes[${i}]`),
  );
  int(cb.maxBytes, `${path}.clipboard.maxBytes`, 0);
  const f = record(c.files, `${path}.files`);
  bool(f.enabled, `${path}.files.enabled`);
  int(f.maxChunkBytes, `${path}.files.maxChunkBytes`, 1);
  int(f.maxTransferBytes, `${path}.files.maxTransferBytes`, 0);
};

const sha256 = (v: unknown, path: string) => {
  if (typeof v !== 'string' || !/^[0-9a-f]{64}$/.test(v)) {
    throw new ValidationError(`${path}: expected lowercase hex SHA-256`);
  }
};

const clipboardItem = (v: unknown, path: string) => {
  const it = record(v, path);
  oneOf(it.mime, CLIPBOARD_MIME_TYPES, `${path}.mime`);
  int(it.size, `${path}.size`, 0);
  const delivery = oneOf(it.delivery, ['inline', 'transfer'] as const, `${path}.delivery`);
  if (delivery === 'inline') {
    const enc = oneOf(it.encoding, ['utf8', 'base64'] as const, `${path}.encoding`);
    str(it.data, `${path}.data`);
    const isText = (it.mime as string).startsWith('text/');
    if (isText !== (enc === 'utf8')) {
      throw new ValidationError(`${path}: text/* must be utf8, binary must be base64`);
    }
  } else {
    uuid(it.transferId, `${path}.transferId`);
    int(it.fileIndex, `${path}.fileIndex`, 0);
  }
};

const fileMeta = (v: unknown, path: string) => {
  const f = record(v, path);
  int(f.index, `${path}.index`, 0);
  str(f.name, `${path}.name`, 1, 255);
  int(f.size, `${path}.size`, 0);
  str(f.mime, `${path}.mime`, 1, 255);
  sha256(f.sha256, `${path}.sha256`);
  if (f.modifiedAt !== undefined) int(f.modifiedAt, `${path}.modifiedAt`, 0);
};

const FILE_ACTION_VALIDATORS: Record<string, Validator> = {
  offer: (p, path) => {
    oneOf(p.purpose, ['file', 'clipboard'] as const, `${path}.purpose`);
    const files = array(p.files, `${path}.files`);
    if (files.length === 0) throw new ValidationError(`${path}.files: empty`);
    files.forEach((f, i) => fileMeta(f, `${path}.files[${i}]`));
    int(p.totalSize, `${path}.totalSize`, 0);
    int(p.chunkSize, `${path}.chunkSize`, 1);
  },
  accept: (p, path) => {
    if (p.resumeFrom === undefined) return;
    for (const [k, off] of Object.entries(record(p.resumeFrom, `${path}.resumeFrom`))) {
      if (!/^\d+$/.test(k)) throw new ValidationError(`${path}.resumeFrom: bad key "${k}"`);
      int(off, `${path}.resumeFrom.${k}`, 0);
    }
  },
  reject: (p, path) =>
    void oneOf(p.reason, ['declined', 'too_large', 'no_space', 'busy', 'disabled'] as const, `${path}.reason`),
  ack: (p, path) => {
    int(p.fileIndex, `${path}.fileIndex`, 0);
    int(p.received, `${path}.received`, 0);
  },
  complete: (p, path) => {
    int(p.fileIndex, `${path}.fileIndex`, 0);
    bool(p.verified, `${path}.verified`);
  },
  cancel: (p, path) =>
    void oneOf(
      p.reason,
      ['user', 'timeout', 'io_error', 'hash_mismatch', 'disconnected'] as const,
      `${path}.reason`,
    ),
};

const PAYLOAD_VALIDATORS: Record<MessageType, Validator> = {
  HANDSHAKE: (p, path) => {
    deviceInfo(p.device, `${path}.device`);
    versionRange(p.protocol, `${path}.protocol`);
    capabilities(p.capabilities, `${path}.capabilities`);
    if (p.pairingToken !== undefined && !isPairingToken(p.pairingToken)) {
      throw new ValidationError(`${path}.pairingToken: expected ${PAIRING_TOKEN_LENGTH} base62 characters`);
    }
  },
  HANDSHAKE_ACK: (p, path) => {
    if (bool(p.accepted, `${path}.accepted`)) {
      deviceInfo(p.device, `${path}.device`);
      int(p.protocol, `${path}.protocol`, 1);
      capabilities(p.capabilities, `${path}.capabilities`);
    } else {
      oneOf(p.reason, ['unpaired', 'version_mismatch', 'blocked', 'busy'] as const, `${path}.reason`);
      if (p.protocol !== undefined) versionRange(p.protocol, `${path}.protocol`);
    }
  },
  CLIPBOARD_UPDATE: (p, path) => {
    sha256(p.contentHash, `${path}.contentHash`);
    uuid(p.origin, `${path}.origin`);
    int(p.capturedAt, `${path}.capturedAt`, 0);
    const items = array(p.items, `${path}.items`);
    if (items.length === 0) throw new ValidationError(`${path}.items: empty`);
    items.forEach((it, i) => clipboardItem(it, `${path}.items[${i}]`));
    const mimes = items.map((it) => (it as Obj).mime as string);
    if (new Set(mimes).size !== mimes.length) {
      throw new ValidationError(`${path}.items: duplicate mime`);
    }
    if (p.sensitive !== undefined) bool(p.sensitive, `${path}.sensitive`);
  },
  FILE_TRANSFER: (p, path) => {
    const action = str(p.action, `${path}.action`);
    const validate = FILE_ACTION_VALIDATORS[action];
    if (!validate) throw new ValidationError(`${path}.action: unknown "${action}"`);
    uuid(p.transferId, `${path}.transferId`);
    validate(p, path);
  },
  PING: (p, path) => void int(p.seq, `${path}.seq`, 0),
  PONG: (p, path) => void int(p.seq, `${path}.seq`, 0),
  ERROR: (p, path) => {
    oneOf(
      p.code,
      ['bad_message', 'unsupported_type', 'not_handshaken', 'hash_mismatch', 'too_large', 'internal'] as const,
      `${path}.code`,
    );
    str(p.message, `${path}.message`);
    bool(p.fatal, `${path}.fatal`);
  },
};

// ─────────────────────────────────────────────────────────────────────────────
// Примитивы валидации
// ─────────────────────────────────────────────────────────────────────────────

class ValidationError extends Error {}

function isRecord(v: unknown): v is Obj {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

function record(v: unknown, path: string): Obj {
  if (!isRecord(v)) throw new ValidationError(`${path}: expected object`);
  return v;
}

function array(v: unknown, path: string): unknown[] {
  if (!Array.isArray(v)) throw new ValidationError(`${path}: expected array`);
  return v;
}

function str(v: unknown, path: string, minLen = 0, maxLen = Infinity): string {
  if (typeof v !== 'string') throw new ValidationError(`${path}: expected string`);
  if (v.length < minLen || v.length > maxLen) {
    throw new ValidationError(`${path}: length must be in [${minLen}, ${maxLen}]`);
  }
  return v;
}

function int(v: unknown, path: string, min = -Infinity): number {
  if (typeof v !== 'number' || !Number.isSafeInteger(v) || v < min) {
    throw new ValidationError(`${path}: expected integer ≥ ${min}`);
  }
  return v;
}

function bool(v: unknown, path: string): boolean {
  if (typeof v !== 'boolean') throw new ValidationError(`${path}: expected boolean`);
  return v;
}

function uuid(v: unknown, path: string): string {
  if (!isUuid(v)) throw new ValidationError(`${path}: expected lowercase UUID`);
  return v;
}

function oneOf<const T extends readonly string[]>(v: unknown, allowed: T, path: string): T[number] {
  if (typeof v !== 'string' || !allowed.includes(v)) {
    throw new ValidationError(`${path}: expected one of ${allowed.join(', ')}`);
  }
  return v as T[number];
}
