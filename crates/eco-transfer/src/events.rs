use std::collections::BTreeMap;
use std::path::PathBuf;

use eco_protocol::{DeviceId, FileMeta, FileTransferPurpose, TransferId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferDirection {
    Send,
    Receive,
}

/// Входящее предложение, ожидающее решения (`accept` / `reject`).
#[derive(Debug, Clone)]
pub struct IncomingOffer {
    pub from: DeviceId,
    pub transfer_id: TransferId,
    pub purpose: FileTransferPurpose,
    /// Имена — как прислал отправитель; при сохранении они санитизируются.
    pub files: Vec<FileMeta>,
    pub total_size: u64,
}

/// Куда принимать файлы.
#[derive(Debug, Clone)]
pub enum Destination {
    /// Сохранить в каталог (с докачкой через `.eco-partial/`).
    Directory(PathBuf),
    /// Собрать в памяти (содержимое буфера обмена); ограничено `max_in_memory_bytes`.
    Memory,
}

#[derive(Debug)]
pub enum TransferEvent {
    /// Пир предлагает файлы. Ответьте `accept`/`reject` до `offer_timeout`.
    Offered(IncomingOffer),
    /// Передача началась; `resumed_bytes` — сколько уже было у получателя.
    Started { transfer_id: TransferId, peer: DeviceId, direction: TransferDirection, total: u64, resumed_bytes: u64 },
    /// Прогресс (не чаще ~5 раз в секунду). Для отправителя — подтверждённые байты.
    Progress { transfer_id: TransferId, peer: DeviceId, direction: TransferDirection, done: u64, total: u64 },
    /// Файл проверен (SHA-256) и сохранён.
    FileSaved { transfer_id: TransferId, peer: DeviceId, file_index: u32, path: PathBuf },
    /// Приём в память завершён: байты по `FileMeta.index`.
    ReceivedInMemory { transfer_id: TransferId, peer: DeviceId, files: BTreeMap<u32, Vec<u8>> },
    Completed { transfer_id: TransferId, peer: DeviceId, direction: TransferDirection },
    Failed { transfer_id: TransferId, peer: DeviceId, direction: TransferDirection, reason: String },
}
