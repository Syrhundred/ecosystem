//! Данные для UI. Бэкенд — источник истины: при любом изменении он
//! отправляет в WebView полный снимок `Snapshot` (событие `eco://state`).
//! Типы зеркалируются в `apps/desktop/src/api.ts`.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Итоговый язык интерфейса (с учётом «Авто»).
    pub language: crate::i18n::Lang,
    /// Настройка: `auto`, `en` или `ru`.
    pub language_setting: String,
    pub device: LocalDevice,
    pub clipboard_enabled: bool,
    /// Удалось ли подключиться к системному буферу обмена.
    pub clipboard_available: bool,
    pub download_dir: String,
    /// Настройки изменены и вступят в силу после перезапуска.
    pub restart_required: bool,
    pub devices: Vec<DeviceDto>,
    pub pairings: Vec<PairingDto>,
    pub offers: Vec<OfferDto>,
    pub transfers: Vec<TransferDto>,
    pub activity: Vec<ActivityDto>,
    pub shortcuts: ShortcutsDto,
}

/// Состояние HTTP-интерфейса для «Команд» iOS.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutsDto {
    pub enabled: bool,
    pub running: bool,
    /// Готовые ссылки (с токеном) для каждого адреса в сети.
    pub urls: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDevice {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub listen_addr: String,
    pub fingerprint: String,
    /// `ip:port` в локальной сети — для QR-кода подключения телефона.
    pub lan_addresses: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceStatus {
    /// Есть активная сессия.
    Connected,
    /// Спарено и видно в сети (сейчас подключится автоматически).
    Online,
    /// Не спарено, видно в сети — можно спарить.
    Discovered,
    /// Спарено, но не в сети.
    Offline,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceDto {
    pub id: String,
    pub name: String,
    pub platform: Option<String>,
    pub status: DeviceStatus,
    pub paired: bool,
    pub address: Option<String>,
    /// Идёт подключение/спаривание, инициированное пользователем.
    pub connecting: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingDto {
    pub id: u64,
    pub code: String,
    pub device_name: Option<String>,
    pub platform: Option<String>,
    pub address: String,
    /// Подключились к нам (иначе — мы инициаторы).
    pub inbound: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDto {
    /// Уже санитизированное имя — так файл и будет сохранён.
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferDto {
    pub transfer_id: String,
    pub from_id: String,
    pub from_name: String,
    pub files: Vec<FileDto>,
    pub total_size: u64,
    pub received_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferState {
    /// Ждём ответа получателя.
    Waiting,
    Active,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Send,
    Receive,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferDto {
    pub id: String,
    pub peer_id: String,
    pub peer_name: String,
    pub direction: Direction,
    pub state: TransferState,
    pub files: Vec<String>,
    pub total: u64,
    pub done: u64,
    pub resumed: u64,
    pub saved: Vec<String>,
    pub error: Option<String>,
    pub started_at: u64,
    pub finished_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ActivityKind {
    Sent,
    Received,
    Skipped,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityDto {
    pub id: u64,
    pub at: u64,
    pub kind: ActivityKind,
    pub peer_name: Option<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ToastKind {
    Info,
    Error,
}

/// Короткое сообщение для UI (событие `eco://toast`).
#[derive(Debug, Clone, Serialize)]
pub struct Toast {
    pub kind: ToastKind,
    pub message: String,
}
