/**
 * UUID v4 для DeviceId / MessageId / TransferId.
 *
 * Использует `crypto.getRandomValues` — есть в WebView и Node ≥ 19.
 * В React Native (Hermes) подключите полифилл один раз в точке входа:
 *   import 'react-native-get-random-values';
 */

import { bytesToHex, hexToBytes } from './encoding';
import type { DeviceId, MessageId, TransferId } from './types';

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

export function isUuid(value: unknown): value is string {
  return typeof value === 'string' && UUID_RE.test(value);
}

export function uuidV4(): string {
  const cryptoApi = (globalThis as { crypto?: { getRandomValues?: (a: Uint8Array) => Uint8Array } })
    .crypto;
  if (!cryptoApi?.getRandomValues) {
    throw new Error(
      'crypto.getRandomValues is unavailable; in React Native import "react-native-get-random-values" first',
    );
  }
  const b = cryptoApi.getRandomValues(new Uint8Array(16));
  b[6] = (b[6]! & 0x0f) | 0x40; // версия 4
  b[8] = (b[8]! & 0x3f) | 0x80; // вариант RFC 4122
  return uuidFromBytes(b);
}

export const newMessageId = (): MessageId => uuidV4() as MessageId;
export const newTransferId = (): TransferId => uuidV4() as TransferId;
/** Генерируется один раз при первом запуске и сохраняется в хранилище. */
export const newDeviceId = (): DeviceId => uuidV4() as DeviceId;

/** UUID-строка → 16 байт (для бинарного заголовка FILE_CHUNK). */
export function uuidToBytes(uuid: string): Uint8Array {
  if (!isUuid(uuid)) throw new Error(`not a lowercase UUID: ${uuid}`);
  return hexToBytes(uuid.replace(/-/g, ''));
}

export function uuidFromBytes(b: Uint8Array): string {
  if (b.length !== 16) throw new Error('UUID must be 16 bytes');
  const h = bytesToHex(b);
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}
