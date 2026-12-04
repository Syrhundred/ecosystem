/**
 * Код спаривания (SAS) из handshake hash Noise. Должен совпадать с
 * `crates/eco-protocol/src/pairing.rs`; векторы — fixtures/protocol/pairing-vectors.json.
 *
 *   code = u32_be( SHA-256("eco-pairing-v1\0" ‖ h)[0..4] ) mod 1_000_000
 */

import { sha256 } from '@noble/hashes/sha2.js';

import { utf8Encode } from './encoding';

const DOMAIN = utf8Encode('eco-pairing-v1\0');

export function pairingCode(handshakeHash: Uint8Array): string {
  const h = sha256.create();
  h.update(DOMAIN);
  h.update(handshakeHash);
  const d = h.digest();
  const n = new DataView(d.buffer, d.byteOffset, 4).getUint32(0, false);
  return String(n % 1_000_000).padStart(6, '0');
}

/**
 * Одноразовый токен спаривания из QR-кода: 22 символа base62 (~131 бит).
 *
 * Код спаривания (SAS выше) аутентифицирует компьютер перед телефоном, но не
 * наоборот — компьютер ключа телефона не знает и потому спрашивает человека.
 * Токен закрывает именно эту сторону: его знает только тот, кто видел экран
 * компьютера, поэтому предъявивший его в HANDSHAKE не нуждается в сверке.
 * Живёт, пока открыто окно с QR-кодом, и сгорает после первого применения.
 */
export const PAIRING_TOKEN_LENGTH = 22;

const PAIRING_TOKEN_RE = /^[0-9A-Za-z]{22}$/;

export const isPairingToken = (value: unknown): value is string =>
  typeof value === 'string' && PAIRING_TOKEN_RE.test(value);
