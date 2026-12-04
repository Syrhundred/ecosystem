/**
 * Noise_XX_25519_AESGCM_SHA256 по спецификации Noise, rev. 34
 * (https://noiseprotocol.org/noise.html). Совместим с Rust-крейтом `snow`,
 * который использует десктоп, — это проверяет `test/interop.test.ts`.
 *
 *   XX:
 *     -> e
 *     <- e, ee, s, es
 *     -> s, se
 *
 * Все примитивы — аудированные чисто-JS библиотеки @noble: работают
 * одинаково в Node, браузере и Hermes (React Native / Expo Go).
 */

import { gcm } from '@noble/ciphers/aes.js';
import { x25519 } from '@noble/curves/ed25519.js';
import { hmac } from '@noble/hashes/hmac.js';
import { sha256 } from '@noble/hashes/sha2.js';
import { utf8Encode, writeU64BE } from '@ecosystem/protocol';

export const NOISE_PROTOCOL_NAME = 'Noise_XX_25519_AESGCM_SHA256';
const DHLEN = 32;
const HASHLEN = 32;
const TAGLEN = 16;
export const NOISE_MAX_MESSAGE = 65_535;

export interface KeyPair {
  privateKey: Uint8Array;
  publicKey: Uint8Array;
}

export function generateKeyPair(): KeyPair {
  const privateKey = x25519.utils.randomSecretKey();
  return { privateKey, publicKey: x25519.getPublicKey(privateKey) };
}

export function publicKeyFromPrivate(privateKey: Uint8Array): Uint8Array {
  return x25519.getPublicKey(privateKey);
}

const concat = (...parts: Uint8Array[]): Uint8Array => {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let o = 0;
  for (const p of parts) {
    out.set(p, o);
    o += p.length;
  }
  return out;
};

/** HKDF из спецификации Noise (§4.3): две выходные ключевые величины. */
function hkdf2(chainingKey: Uint8Array, ikm: Uint8Array): [Uint8Array, Uint8Array] {
  const tempKey = hmac(sha256, chainingKey, ikm);
  const out1 = hmac(sha256, tempKey, new Uint8Array([1]));
  const out2 = hmac(sha256, tempKey, concat(out1, new Uint8Array([2])));
  return [out1, out2];
}

/** CipherState (§5.1). Для AESGCM nonce = 4 нулевых байта ‖ u64 big-endian. */
export class CipherState {
  private key: Uint8Array | null = null;
  /** Счётчик — обычное число: 2^53 сообщений недостижимо на практике. */
  private nonce = 0;

  initializeKey(key: Uint8Array | null): void {
    this.key = key;
    this.nonce = 0;
  }

  hasKey(): boolean {
    return this.key !== null;
  }

  private nonceBytes(): Uint8Array {
    if (this.nonce >= Number.MAX_SAFE_INTEGER) throw new Error('Noise nonce exhausted');
    const n = new Uint8Array(12);
    writeU64BE(new DataView(n.buffer), 4, this.nonce);
    return n;
  }

  encryptWithAd(ad: Uint8Array, plaintext: Uint8Array): Uint8Array {
    if (!this.key) return plaintext;
    const out = gcm(this.key, this.nonceBytes(), ad).encrypt(plaintext);
    this.nonce++;
    return out;
  }

  decryptWithAd(ad: Uint8Array, ciphertext: Uint8Array): Uint8Array {
    if (!this.key) return ciphertext;
    // Бросает исключение при неверном теге — nonce при этом не растёт (§5.1).
    const out = gcm(this.key, this.nonceBytes(), ad).decrypt(ciphertext);
    this.nonce++;
    return out;
  }
}

/** SymmetricState (§5.2). */
class SymmetricState {
  private ck: Uint8Array;
  h: Uint8Array;
  readonly cipher = new CipherState();

  constructor(protocolName: string) {
    const name = utf8Encode(protocolName);
    // Имя короче HASHLEN дополняется нулями, иначе хешируется.
    this.h = name.length <= HASHLEN ? concat(name, new Uint8Array(HASHLEN - name.length)) : sha256(name);
    this.ck = this.h.slice();
  }

  mixKey(ikm: Uint8Array): void {
    const [ck, tempK] = hkdf2(this.ck, ikm);
    this.ck = ck;
    this.cipher.initializeKey(tempK.slice(0, 32));
  }

  mixHash(data: Uint8Array): void {
    this.h = sha256(concat(this.h, data));
  }

  encryptAndHash(plaintext: Uint8Array): Uint8Array {
    const ct = this.cipher.encryptWithAd(this.h, plaintext);
    this.mixHash(ct);
    return ct;
  }

  decryptAndHash(ciphertext: Uint8Array): Uint8Array {
    const pt = this.cipher.decryptWithAd(this.h, ciphertext);
    this.mixHash(ciphertext);
    return pt;
  }

  split(): [CipherState, CipherState] {
    const [k1, k2] = hkdf2(this.ck, new Uint8Array(0));
    const c1 = new CipherState();
    const c2 = new CipherState();
    c1.initializeKey(k1.slice(0, 32));
    c2.initializeKey(k2.slice(0, 32));
    return [c1, c2];
  }
}

export interface TransportKeys {
  send: CipherState;
  recv: CipherState;
  remoteStatic: Uint8Array;
  handshakeHash: Uint8Array;
}

const dh = (priv: Uint8Array, pub: Uint8Array): Uint8Array => x25519.getSharedSecret(priv, pub);

/**
 * Состояние хендшейка XX. Использование:
 *   инициатор: writeMessage() → readMessage(m2) → writeMessage() → finish()
 *   ответчик:  readMessage(m1) → writeMessage() → readMessage(m3) → finish()
 */
export class XXHandshake {
  private ss: SymmetricState;
  private e: KeyPair | null = null;
  private re: Uint8Array | null = null;
  private rs: Uint8Array | null = null;
  private step = 0;

  constructor(
    private readonly initiator: boolean,
    private readonly s: KeyPair,
    prologue: Uint8Array,
    /** Только для тестов: детерминированный эфемерный ключ. */
    private readonly ephemeral?: KeyPair,
  ) {
    this.ss = new SymmetricState(NOISE_PROTOCOL_NAME);
    this.ss.mixHash(prologue);
  }

  get isFinished(): boolean {
    return this.step === 3;
  }

  /** Сообщения 1 и 3 пишет инициатор, 2 — ответчик. */
  writeMessage(payload: Uint8Array = new Uint8Array(0)): Uint8Array {
    const parts: Uint8Array[] = [];
    if (this.step === 0 && this.initiator) {
      // -> e
      this.e = this.ephemeral ?? generateKeyPair();
      parts.push(this.e.publicKey);
      this.ss.mixHash(this.e.publicKey);
    } else if (this.step === 1 && !this.initiator) {
      // <- e, ee, s, es
      this.e = this.ephemeral ?? generateKeyPair();
      parts.push(this.e.publicKey);
      this.ss.mixHash(this.e.publicKey);
      this.ss.mixKey(dh(this.e.privateKey, this.re!));
      parts.push(this.ss.encryptAndHash(this.s.publicKey));
      this.ss.mixKey(dh(this.s.privateKey, this.re!));
    } else if (this.step === 2 && this.initiator) {
      // -> s, se
      parts.push(this.ss.encryptAndHash(this.s.publicKey));
      this.ss.mixKey(dh(this.s.privateKey, this.re!));
    } else {
      throw new Error(`Noise: unexpected write at step ${this.step}`);
    }
    parts.push(this.ss.encryptAndHash(payload));
    this.step++;
    const message = concat(...parts);
    if (message.length > NOISE_MAX_MESSAGE) throw new Error('Noise message too long');
    return message;
  }

  readMessage(message: Uint8Array): Uint8Array {
    if (message.length > NOISE_MAX_MESSAGE) throw new Error('Noise message too long');
    let rest = message;
    const take = (n: number): Uint8Array => {
      if (rest.length < n) throw new Error('Noise message truncated');
      const part = rest.subarray(0, n);
      rest = rest.subarray(n);
      return part;
    };
    const keyLen = () => DHLEN + (this.ss.cipher.hasKey() ? TAGLEN : 0);

    if (this.step === 0 && !this.initiator) {
      // -> e
      this.re = take(DHLEN).slice();
      this.ss.mixHash(this.re);
    } else if (this.step === 1 && this.initiator) {
      // <- e, ee, s, es
      this.re = take(DHLEN).slice();
      this.ss.mixHash(this.re);
      this.ss.mixKey(dh(this.e!.privateKey, this.re));
      this.rs = this.ss.decryptAndHash(take(keyLen()));
      this.ss.mixKey(dh(this.e!.privateKey, this.rs));
    } else if (this.step === 2 && !this.initiator) {
      // -> s, se
      this.rs = this.ss.decryptAndHash(take(keyLen()));
      this.ss.mixKey(dh(this.e!.privateKey, this.rs));
    } else {
      throw new Error(`Noise: unexpected read at step ${this.step}`);
    }
    const payload = this.ss.decryptAndHash(rest);
    this.step++;
    return payload;
  }

  /** После третьего сообщения: ключи транспорта и хеш хендшейка (вход для кода спаривания). */
  finish(): TransportKeys {
    if (!this.isFinished) throw new Error('Noise handshake not finished');
    const [c1, c2] = this.ss.split();
    return {
      send: this.initiator ? c1 : c2,
      recv: this.initiator ? c2 : c1,
      remoteStatic: this.rs!,
      handshakeHash: this.ss.h.slice(),
    };
  }
}
