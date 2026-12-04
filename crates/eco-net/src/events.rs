//! Публичные события узла — всё, что UI/приложение должно знать о сети.

use std::net::SocketAddr;

use eco_protocol::{Capabilities, DeviceId, DeviceInfo, Message, Platform, TransferId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Мы подключились к пиру.
    Outbound,
    /// Пир подключился к нам.
    Inbound,
}

/// Установленное соединение с пиром.
#[derive(Debug, Clone)]
pub struct PeerInfo {
    pub device: DeviceInfo,
    pub capabilities: Capabilities,
    /// Согласованная версия протокола.
    pub protocol: u32,
    pub addr: SocketAddr,
    pub direction: Direction,
    pub fingerprint: String,
}

/// Устройство, найденное через mDNS (ещё не подключено).
#[derive(Debug, Clone)]
pub struct DiscoveredPeer {
    pub device_id: DeviceId,
    pub name: String,
    pub platform: Option<Platform>,
    pub protocol_version: Option<u32>,
    pub fingerprint: String,
    pub addrs: Vec<SocketAddr>,
    /// Отпечаток ключа есть в trust store.
    pub paired: bool,
}

/// Запрос подтверждения спаривания. Покажите `code` пользователю; на втором
/// устройстве он должен быть таким же. Ответ — `Node::respond_pairing(id, …)`.
#[derive(Debug, Clone)]
pub struct PairingRequest {
    pub id: u64,
    /// 6 цифр, одинаковые на обоих устройствах, если нет MITM.
    pub code: String,
    pub direction: Direction,
    pub addr: SocketAddr,
    pub fingerprint: String,
    /// Известно на стороне ответчика (пришло в HANDSHAKE).
    pub device: Option<DeviceInfo>,
    /// Имя из mDNS на стороне инициатора, если подключение шло через discovery.
    pub name_hint: Option<String>,
}

#[derive(Debug)]
pub enum NodeEvent {
    PeerDiscovered(DiscoveredPeer),
    PeerLost { device_id: DeviceId },
    PairingRequested(PairingRequest),
    /// Запрос больше не актуален (таймаут, пир отключился).
    PairingCancelled { id: u64 },
    /// Устройство спарено без вопроса: оно предъявило одноразовый токен из
    /// нашего QR-кода. Показать постфактум, спрашивать уже не о чем.
    PairedByToken { device: DeviceInfo },
    PeerConnected(PeerInfo),
    PeerDisconnected { device_id: DeviceId, reason: String },
    /// Прикладное сообщение (CLIPBOARD_UPDATE, FILE_TRANSFER, ERROR).
    /// PING/PONG и HANDSHAKE обрабатываются внутри.
    Message { from: DeviceId, message: Message },
    /// Бинарный чанк файла (обработку передач добавит следующий шаг).
    FileChunk { from: DeviceId, transfer_id: TransferId, file_index: u32, offset: u64, data: Vec<u8> },
}
