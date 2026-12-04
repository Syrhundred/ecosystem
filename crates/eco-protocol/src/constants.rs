//! Константы протокола. Зеркало `packages/protocol/src/constants.ts` —
//! при изменении правьте оба файла.

/// Текущая версия протокола (поле `v` конверта).
pub const PROTOCOL_VERSION: u32 = 1;
/// Минимальная версия, с которой готовы работать.
pub const MIN_PROTOCOL_VERSION: u32 = 1;

/// Тип сервиса DNS-SD (с доменом — так его ждёт `mdns-sd`).
pub const MDNS_SERVICE_TYPE: &str = "_ecosystem._tcp.local.";

/// Ключи TXT-записи mDNS.
pub mod txt {
    pub const DEVICE_ID: &str = "id";
    pub const NAME: &str = "n";
    pub const PLATFORM: &str = "p";
    pub const PROTOCOL_VERSION: &str = "v";
    pub const KEY_FINGERPRINT: &str = "fp";
}

/// Путь WebSocket-эндпоинта.
pub const WS_PATH: &str = "/eco/v1";

/// Паттерн Noise защищённого канала.
pub const NOISE_PATTERN: &str = "Noise_XX_25519_AESGCM_SHA256";
/// Максимальная длина одного Noise-сообщения (шифротекст).
pub const NOISE_MAX_MESSAGE_BYTES: usize = 65_535;

/// Полезная нагрузка одного FILE_CHUNK (63 KiB).
pub const FILE_CHUNK_BYTES: usize = 64 * 1024 - 1024;

/// Порог inline-передачи содержимого буфера в JSON.
pub const CLIPBOARD_INLINE_MAX_BYTES: usize = 256 * 1024;
/// Потолок синхронизируемого содержимого буфера.
pub const CLIPBOARD_MAX_BYTES: usize = 32 * 1024 * 1024;

pub const PING_INTERVAL_MS: u64 = 15_000;
pub const PING_TIMEOUT_MS: u64 = 45_000;

/// Отправитель держит в полёте не больше этого сверх последнего `ack.received`.
pub const FILE_TRANSFER_WINDOW_BYTES: u64 = 4 * 1024 * 1024;
/// Получатель подтверждает приём не реже, чем раз в столько байт (и в конце файла).
pub const FILE_TRANSFER_ACK_EVERY_BYTES: u64 = 1024 * 1024;

/// Потолок логического фрейма после сборки фрагментов защищённого канала.
/// Самый крупный легитимный JSON — CLIPBOARD_UPDATE с inline-данными
/// (256 KiB → ~342 KiB в base64); берём с большим запасом.
pub const MAX_LOGICAL_FRAME_BYTES: usize = 4 * 1024 * 1024;
