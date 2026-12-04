/**
 * Базовые типы, общие для всех сообщений.
 */

/**
 * Брендированные строки: компилятор не даст перепутать DeviceId с TransferId,
 * хотя в рантайме это обычные строки (UUID v4 в lowercase-hex с дефисами).
 */
declare const brand: unique symbol;
export type Brand<T, B extends string> = T & { readonly [brand]: B };

/** Стабильный идентификатор устройства. Генерируется один раз при установке. */
export type DeviceId = Brand<string, 'DeviceId'>;
/** Идентификатор сообщения (для корреляции `replyTo` и дедупликации). */
export type MessageId = Brand<string, 'MessageId'>;
/** Идентификатор передачи файлов. В бинарных чанках кодируется 16 байтами. */
export type TransferId = Brand<string, 'TransferId'>;

/** Unix-время в миллисекундах (UTC). */
export type UnixMillis = number;

/** Lowercase-hex SHA-256 (64 символа). */
export type Sha256Hex = Brand<string, 'Sha256Hex'>;

export const PLATFORMS = ['linux', 'windows', 'macos', 'android', 'ios'] as const;
export type Platform = (typeof PLATFORMS)[number];

/**
 * MIME-типы содержимого буфера обмена. Совпадают со строками
 * `MimeType::as_str()` в `crates/eco-clipboard`.
 */
export const CLIPBOARD_MIME_TYPES = ['text/plain', 'text/html', 'image/png'] as const;
export type ClipboardMimeType = (typeof CLIPBOARD_MIME_TYPES)[number];

/** Публичная информация об устройстве. */
export interface DeviceInfo {
  id: DeviceId;
  /** Человекочитаемое имя: «MacBook Сергея», «Pixel 8». */
  name: string;
  platform: Platform;
  /** Модель/ОС для UI и диагностики: «macOS 15.2», «Android 15 / Pixel 8». */
  model?: string;
  /** SemVer приложения. */
  appVersion: string;
}

/** Что устройство умеет принимать. Согласуется в HANDSHAKE. */
export interface Capabilities {
  clipboard: {
    /** Какие представления устройство может записать в свой буфер. */
    mimeTypes: ClipboardMimeType[];
    /** Максимальный размер содержимого буфера, который устройство примет. */
    maxBytes: number;
  };
  files: {
    /** Принимает ли устройство файлы вообще (iOS в фоне — нет). */
    enabled: boolean;
    /** Максимальный размер одного чанка, который устройство готово принять. */
    maxChunkBytes: number;
    /** Максимальный размер передачи целиком (0 — без ограничений). */
    maxTransferBytes: number;
  };
}
