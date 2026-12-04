/**
 * Импортируется первым в index.ts. Hermes не даёт `crypto.getRandomValues`,
 * а он нужен @noble (ключи Noise) и генератору UUID. Берём криптостойкий
 * источник из expo-crypto (входит в Expo Go).
 */
import { getRandomValues } from 'expo-crypto';

const g = globalThis as { crypto?: { getRandomValues?: unknown } };
if (typeof g.crypto?.getRandomValues !== 'function') {
  g.crypto = { ...(g.crypto ?? {}), getRandomValues };
}
