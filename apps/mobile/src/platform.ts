/**
 * Адаптеры платформы для EcoClient на Expo (всё работает в Expo Go):
 * хранилище — AsyncStorage + Keychain (expo-secure-store), файлы —
 * expo-file-system, буфер — expo-clipboard, сеть — встроенный WebSocket.
 */

import AsyncStorage from '@react-native-async-storage/async-storage';
import { base64ToBytes, bytesToBase64 } from '@ecosystem/protocol';
import type { ClientPlatform, FileSinkLike, OutgoingFile, WebSocketLike } from '@ecosystem/client';
import * as Clipboard from 'expo-clipboard';
import { Directory, File, Paths } from 'expo-file-system';
import * as SecureStore from 'expo-secure-store';

/** Полученные файлы: в документах приложения (видны в «Файлах» → «На iPhone»). */
export const receivedDir = () => ensureDir(new Directory(Paths.document, 'Received'));
const incomingDir = () => ensureDir(new Directory(Paths.cache, 'incoming'));

function ensureDir(dir: Directory): Directory {
  if (!dir.exists) dir.create({ intermediates: true });
  return dir;
}

/** «name.ext», «name (1).ext», … — свободное имя в каталоге. */
function uniqueFile(dir: Directory, name: string): File {
  const dot = name.lastIndexOf('.');
  const stem = dot > 0 ? name.slice(0, dot) : name;
  const ext = dot > 0 ? name.slice(dot) : '';
  for (let n = 0; ; n++) {
    const f = new File(dir, n === 0 ? name : `${stem} (${n})${ext}`);
    if (!f.exists) return f;
  }
}

async function createSink(name: string): Promise<FileSinkLike> {
  const part = new File(incomingDir(), `${Date.now()}-${Math.random().toString(36).slice(2)}.part`);
  part.create({ overwrite: true });
  const handle = part.open();
  return {
    async write(chunk) {
      handle.writeBytes(chunk);
    },
    async commit() {
      handle.close();
      const target = uniqueFile(receivedDir(), name);
      part.move(target);
      return target.uri;
    },
    async abort() {
      handle.close();
      if (part.exists) part.delete();
    },
  };
}

/** Файл к отправке по URI (из галереи или «Файлов»). */
export function outgoingFromUri(uri: string, name: string, mime: string, size?: number | null): OutgoingFile {
  const file = new File(uri);
  return {
    name,
    mime,
    size: size ?? file.size,
    async open(offset) {
      const handle = file.open();
      handle.offset = offset;
      return {
        async read(length) {
          return handle.readBytes(length);
        },
        async close() {
          handle.close();
        },
      };
    },
  };
}

export function createPlatform(): ClientPlatform {
  return {
    storage: {
      getItem: (key) => AsyncStorage.getItem(key),
      setItem: (key, value) => AsyncStorage.setItem(key, value),
    },
    secureStorage: {
      getItem: (key) => SecureStore.getItemAsync(key),
      setItem: (key, value) => SecureStore.setItemAsync(key, value),
    },
    files: { createSink },
    socket: (url) => new WebSocket(url) as unknown as WebSocketLike,
    clipboard: {
      writeText: async (text) => {
        await Clipboard.setStringAsync(text);
      },
      writeImagePng: (png) => Clipboard.setImageAsync(bytesToBase64(png)),
    },
  };
}

/** Читает системный буфер (iOS покажет баннер «вставлено из…»). */
export async function readClipboard(): Promise<{ text: string } | { png: Uint8Array } | null> {
  if (await Clipboard.hasImageAsync()) {
    const image = await Clipboard.getImageAsync({ format: 'png' });
    if (image) return { png: base64ToBytes(image.data.replace(/^data:image\/\w+;base64,/, '')) };
  }
  const text = await Clipboard.getStringAsync();
  return text ? { text } : null;
}
