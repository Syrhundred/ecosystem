/**
 * Константы протокола. Любое изменение, ломающее совместимость «по проводу»,
 * требует увеличения PROTOCOL_VERSION.
 */

/** Текущая версия протокола (поле `v` конверта). */
export const PROTOCOL_VERSION = 1 as const;

/** Минимальная версия, с которой этот клиент готов работать. */
export const MIN_PROTOCOL_VERSION = 1 as const;

/**
 * Discovery (mDNS / DNS-SD / Bonjour).
 * Android: NsdManager, iOS: NWBrowser (Bonjour), desktop: `mdns-sd` crate.
 */
export const MDNS_SERVICE_TYPE = '_ecosystem._tcp' as const;

/**
 * Ключи TXT-записи mDNS. Держим их короткими: весь TXT должен уместиться
 * в один UDP-пакет. Приватных данных тут быть не должно — TXT видят все в сети.
 */
export const MDNS_TXT_KEYS = {
  /** DeviceId (UUID). */
  deviceId: 'id',
  /** Отображаемое имя устройства. */
  name: 'n',
  /** Platform. */
  platform: 'p',
  /** Максимальная поддерживаемая версия протокола. */
  protocolVersion: 'v',
  /**
   * Отпечаток статического публичного ключа Noise (первые 16 байт SHA-256, hex).
   * Позволяет сразу понять, спаренное ли это устройство, до подключения.
   */
  keyFingerprint: 'fp',
} as const;

/** Путь WebSocket-эндпоинта на устройстве-сервере. */
export const WS_PATH = '/eco/v1' as const;

/**
 * Защищённый канал: Noise поверх бинарных WebSocket-фреймов.
 * XX — взаимная аутентификация статическими ключами без предварительного знания
 * (первое подключение / спаривание); для уже спаренных устройств можно перейти на IK.
 * AESGCM — аппаратно ускорен на всех актуальных x86_64/ARMv8.
 */
export const NOISE_PATTERN = 'Noise_XX_25519_AESGCM_SHA256' as const;

/** Максимальная длина одного Noise-сообщения по спецификации. */
export const NOISE_MAX_MESSAGE_BYTES = 65_535;

/**
 * Размер полезной нагрузки одного FILE_CHUNK. Подобран так, чтобы
 * заголовок чанка + данные + AEAD-тег (16 байт) уместились в одно Noise-сообщение
 * и не требовали фрагментации на транспортном уровне.
 */
export const FILE_CHUNK_BYTES = 64 * 1024 - 1024; // 63 KiB

/**
 * Содержимое буфера до этого размера (сумма всех items, в байтах до base64)
 * передаётся прямо в JSON CLIPBOARD_UPDATE. Больше — через FILE_TRANSFER
 * с `purpose: "clipboard"` (бинарные чанки без накладных расходов base64).
 */
export const CLIPBOARD_INLINE_MAX_BYTES = 256 * 1024;

/** Потолок для содержимого буфера, который вообще синхронизируется. */
export const CLIPBOARD_MAX_BYTES = 32 * 1024 * 1024;

/** Интервал PING и таймаут, после которого соединение считается мёртвым. */
export const PING_INTERVAL_MS = 15_000;
export const PING_TIMEOUT_MS = 45_000;

/** Допустимое окно неподтверждённых байт на передачу (credit-based flow control). */
export const FILE_TRANSFER_WINDOW_BYTES = 4 * 1024 * 1024;

/** Получатель подтверждает приём не реже, чем раз в столько байт (и в конце файла). */
export const FILE_TRANSFER_ACK_EVERY_BYTES = 1024 * 1024;
