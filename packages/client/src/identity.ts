/**
 * Идентичность устройства и список спаренных устройств — зеркало
 * `crates/eco-net/src/{identity,trust}.rs`.
 */

import { sha256 } from '@noble/hashes/sha2.js';
import { bytesToHex, hexToBytes, newDeviceId, type DeviceId, type Platform } from '@ecosystem/protocol';

import { generateKeyPair, publicKeyFromPrivate, type KeyPair } from './noise';
import type { KeyValueStore } from './platform';

export interface Identity {
  deviceId: DeviceId;
  keyPair: KeyPair;
  fingerprint: string;
}

/** Первые 16 байт SHA-256 публичного ключа, hex — как в mDNS TXT `fp` и QR. */
export const keyFingerprint = (publicKey: Uint8Array): string => bytesToHex(sha256(publicKey).subarray(0, 16));

const IDENTITY_KEY = 'eco.identity.v1';

export async function loadOrCreateIdentity(secure: KeyValueStore): Promise<Identity> {
  const stored = await secure.getItem(IDENTITY_KEY);
  if (stored) {
    const { deviceId, privateKey } = JSON.parse(stored) as { deviceId: DeviceId; privateKey: string };
    const priv = hexToBytes(privateKey);
    const pub = publicKeyFromPrivate(priv);
    return { deviceId, keyPair: { privateKey: priv, publicKey: pub }, fingerprint: keyFingerprint(pub) };
  }
  const keyPair = generateKeyPair();
  const identity: Identity = { deviceId: newDeviceId(), keyPair, fingerprint: keyFingerprint(keyPair.publicKey) };
  await secure.setItem(IDENTITY_KEY, JSON.stringify({ deviceId: identity.deviceId, privateKey: bytesToHex(keyPair.privateKey) }));
  return identity;
}

export interface PairedDevice {
  deviceId: DeviceId;
  name: string;
  platform: Platform;
  /** X25519 public key, hex. */
  publicKey: string;
  pairedAt: number;
  /** Последние адреса, по которым удалось подключиться (для переподключения без mDNS). */
  addresses: string[];
}

const TRUST_KEY = 'eco.trust.v1';

export class TrustStore {
  private devices: PairedDevice[] = [];

  private constructor(private readonly store: KeyValueStore) {}

  static async open(store: KeyValueStore): Promise<TrustStore> {
    const t = new TrustStore(store);
    const raw = await store.getItem(TRUST_KEY);
    if (raw) {
      try {
        t.devices = JSON.parse(raw) as PairedDevice[];
      } catch {
        t.devices = [];
      }
    }
    return t;
  }

  list(): PairedDevice[] {
    return this.devices.map((d) => ({ ...d, addresses: [...d.addresses] }));
  }

  findByKey(publicKey: Uint8Array): PairedDevice | undefined {
    const hex = bytesToHex(publicKey);
    return this.devices.find((d) => d.publicKey === hex);
  }

  findById(id: string): PairedDevice | undefined {
    return this.devices.find((d) => d.deviceId === id);
  }

  async add(device: PairedDevice): Promise<void> {
    this.devices = this.devices.filter((d) => d.deviceId !== device.deviceId && d.publicKey !== device.publicKey);
    this.devices.push(device);
    await this.persist();
  }

  async remove(id: string): Promise<boolean> {
    const before = this.devices.length;
    this.devices = this.devices.filter((d) => d.deviceId !== id);
    if (this.devices.length !== before) await this.persist();
    return this.devices.length !== before;
  }

  /** Запоминает удачный адрес первым в списке (не больше 4). */
  async rememberAddress(id: string, address: string): Promise<void> {
    const d = this.devices.find((x) => x.deviceId === id);
    if (!d) return;
    d.addresses = [address, ...d.addresses.filter((a) => a !== address)].slice(0, 4);
    await this.persist();
  }

  private persist(): Promise<void> {
    return this.store.setItem(TRUST_KEY, JSON.stringify(this.devices));
  }
}

export const publicKeyHex = (key: Uint8Array): string => bytesToHex(key);
