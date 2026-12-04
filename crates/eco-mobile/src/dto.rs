//! Снимок состояния для UI.
//!
//! Зеркало `ClientState` из `packages/client/src/client.ts`: ровно такой же
//! JSON строит TS-клиент на iOS, поэтому экран на React Native одинаково
//! работает с обоими бэкендами. Правило то же, что у десктопа
//! (`apps/desktop/src-tauri/src/dto.rs` ↔ `apps/desktop/src/api.ts`):
//! эти структуры и TS-интерфейсы правятся **парой**.
//!
//! Поля, которых у TS-клиента ещё нет, помечены «сверх ClientState» — лишние
//! ключи в JSON он игнорирует, а в TS-типы они приедут вместе с нативным
//! бэкендом.

use serde::Serialize;

/// Полное состояние: UI ничего не хранит сам и после каждого изменения
/// получает снимок целиком. Поэтому активность можно убить и пересоздать —
/// сервис просто отдаст текущий снимок заново.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub device: LocalDevice,
    pub peers: Vec<PeerDto>,
    /// Запрос спаривания, который сейчас показывает UI. У ядра их может быть
    /// несколько, но экран показывает по одному — как и TS-клиент.
    pub pairing: Option<PairingDto>,
    pub offers: Vec<OfferDto>,
    pub transfers: Vec<TransferDto>,
    pub clipboard: Vec<ClipboardEntryDto>,
    pub auto_copy: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDevice {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    /// Сверх ClientState.
    pub platform: String,
    /// Сверх ClientState: адрес, на котором ядро принимает входящие.
    pub listen_addr: String,
    /// Сверх ClientState: ядро запущено. На телефоне сервис можно остановить,
    /// не закрывая экран, — у TS-клиента такого состояния нет.
    pub running: bool,
}

/// Порядок вариантов = порядок сортировки списка устройств.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PeerStatus {
    /// Есть активная сессия.
    Connected,
    Connecting,
    /// Сверх ClientState: спарено и видно в сети — подключится само.
    Online,
    /// Сверх ClientState: не спарено, видно в сети — можно спарить.
    Discovered,
    Offline,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerDto {
    pub id: String,
    pub name: String,
    pub platform: Option<String>,
    pub status: PeerStatus,
    pub address: Option<String>,
    /// Английский текст последней ошибки подключения.
    pub error: Option<String>,
    /// Код ошибки для перевода в UI. Ядро кодов пока не различает —
    /// текст уходит в `error`, перевод по коду появится вместе с UI.
    pub error_code: Option<String>,
    /// Сверх ClientState: ключ устройства в списке спаренных.
    pub paired: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingDto {
    pub id: u64,
    /// Шесть цифр, которые надо сверить на обоих экранах.
    pub code: String,
    pub name: Option<String>,
    pub address: String,
    /// Сверх ClientState.
    pub platform: Option<String>,
    /// Сверх ClientState: подключились **к нам**. На телефоне это новый
    /// случай — в Expo Go он был невозможен.
    pub inbound: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDto {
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Send,
    Receive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferState {
    Waiting,
    Active,
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedFileDto {
    /// Путь или `content://` — то, что UI отдаст системному «Поделиться».
    pub uri: String,
    pub name: String,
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
    pub saved: Vec<SavedFileDto>,
    pub error: Option<String>,
    pub started_at: u64,
    pub finished_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipboardDirection {
    Sent,
    Received,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardEntryDto {
    pub id: u64,
    pub at: u64,
    pub direction: ClipboardDirection,
    pub peer_name: Option<String>,
    pub text: Option<String>,
    /// PNG в base64 — для превью и повторного копирования.
    ///
    /// Крупные картинки сюда не попадают (`None`): снимок уходит в UI целиком
    /// на каждое изменение, и мегабайты base64 в каждом из них телефон не
    /// переживёт. Порог — [`super::core::MAX_PREVIEW_BYTES`].
    pub image_base64: Option<String>,
}
