/**
 * Адаптеры платформы. Клиент не знает, где он работает: в Expo их реализуют
 * expo-secure-store / AsyncStorage / expo-file-system / expo-clipboard,
 * в тестах — Map и `node:fs`.
 */

import type { WebSocketLike } from './channel';

export interface KeyValueStore {
  getItem(key: string): Promise<string | null>;
  setItem(key: string, value: string): Promise<void>;
}

/** Последовательное чтение файла с заданного смещения. */
export interface FileReaderLike {
  /** До `length` байт; пустой массив — конец файла. */
  read(length: number): Promise<Uint8Array>;
  close(): Promise<void>;
}

/** Файл к отправке. */
export interface OutgoingFile {
  name: string;
  size: number;
  mime: string;
  open(offset: number): Promise<FileReaderLike>;
}

/** Приёмник входящего файла: пишет во временное место, `commit` публикует. */
export interface FileSinkLike {
  write(chunk: Uint8Array): Promise<void>;
  /** Данные проверены — сохранить под итоговым именем; возвращает URI/путь. */
  commit(): Promise<string>;
  /** Данные не нужны (отмена, неверный хеш). */
  abort(): Promise<void>;
}

export interface FileStorage {
  /** `name` уже санитизирован. */
  createSink(name: string, size: number): Promise<FileSinkLike>;
}

export interface ClipboardWriter {
  writeText(text: string): Promise<void>;
  writeImagePng(png: Uint8Array): Promise<void>;
}

export interface ClientPlatform {
  /** Несекретные данные (список устройств, настройки). */
  storage: KeyValueStore;
  /** Приватный ключ устройства (Keychain / Keystore). */
  secureStorage: KeyValueStore;
  files: FileStorage;
  socket(url: string): WebSocketLike;
  /** Если задан — входящее содержимое буфера сразу записывается в системный буфер. */
  clipboard?: ClipboardWriter;
}
