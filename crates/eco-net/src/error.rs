use eco_protocol::{DeviceId, HandshakeRejectReason};
use tokio_tungstenite::tungstenite;

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("WebSocket error: {0}")]
    WebSocket(Box<tungstenite::Error>),

    #[error("Noise error: {0}")]
    Noise(#[from] snow::Error),

    #[error("mDNS error: {0}")]
    Mdns(#[from] mdns_sd::Error),

    /// Пир нарушил протокол (неожиданное сообщение, подмена `from`, …).
    #[error("protocol violation: {0}")]
    Protocol(String),

    /// Пир ответил HANDSHAKE_ACK { accepted: false }.
    #[error("handshake rejected by peer: {0:?}")]
    Rejected(HandshakeRejectReason),

    /// Локальный пользователь отклонил спаривание (или не ответил вовремя).
    #[error("pairing declined")]
    PairingDeclined,

    /// Неизвестный ключ, а спаривание выключено.
    #[error("peer is not paired")]
    Unpaired,

    /// По адресу ответило устройство с другим ключом, чем обещал QR-код.
    #[error("device key does not match the QR code")]
    FingerprintMismatch,

    #[error("timed out: {0}")]
    Timeout(&'static str),

    #[error("connection closed")]
    Closed,

    #[error("peer {0} is not connected")]
    NotConnected(DeviceId),

    #[error("already connected to {0}")]
    AlreadyConnected(DeviceId),

    /// Ошибка чтения/записи файлов identity / trust store.
    #[error("storage error: {0}")]
    Storage(String),

    #[error("node is shut down")]
    Shutdown,
}

impl From<tungstenite::Error> for NetError {
    fn from(e: tungstenite::Error) -> Self {
        NetError::WebSocket(Box::new(e))
    }
}

pub type Result<T, E = NetError> = std::result::Result<T, E>;
