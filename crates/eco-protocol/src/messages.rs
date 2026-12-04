//! Сообщения протокола. Зеркало `packages/protocol/src/messages.ts`;
//! JSON-представление обязано совпадать байт-в-байт по структуре
//! (проверяется `tests/conformance.rs` на общих фикстурах).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::constants::PROTOCOL_VERSION;
use crate::ids::{DeviceId, MessageId, Sha256Hex, TransferId};
use crate::types::{Capabilities, ClipboardMime, DeviceInfo};

/// Все известные значения `type` (для различения `unsupported_type` и `bad_message`).
pub const MESSAGE_TYPES: [&str; 7] =
    ["HANDSHAKE", "HANDSHAKE_ACK", "CLIPBOARD_UPDATE", "FILE_TRANSFER", "PING", "PONG", "ERROR"];

/// Конверт + тело. `type`/`payload` лежат на верхнем уровне JSON рядом с
/// полями конверта — отсюда `#[serde(flatten)]` над смежно-тегированным enum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub v: u32,
    pub id: MessageId,
    pub from: DeviceId,
    /// Unix ms по часам отправителя.
    pub ts: u64,
    #[serde(rename = "replyTo", default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<MessageId>,
    #[serde(flatten)]
    pub body: Body,
}

impl Message {
    /// Новое сообщение с текущим временем и случайным id.
    pub fn new(from: DeviceId, body: Body) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id: MessageId::random(),
            from,
            ts: now_ms(),
            reply_to: None,
            body,
        }
    }

    pub fn reply_to(mut self, id: &MessageId) -> Self {
        self.reply_to = Some(id.clone());
        self
    }

    pub fn with_version(mut self, v: u32) -> Self {
        self.v = v;
        self
    }

    pub fn type_name(&self) -> &'static str {
        match self.body {
            Body::Handshake(_) => "HANDSHAKE",
            Body::HandshakeAck(_) => "HANDSHAKE_ACK",
            Body::ClipboardUpdate(_) => "CLIPBOARD_UPDATE",
            Body::FileTransfer(_) => "FILE_TRANSFER",
            Body::Ping(_) => "PING",
            Body::Pong(_) => "PONG",
            Body::Error(_) => "ERROR",
        }
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Body {
    Handshake(HandshakePayload),
    HandshakeAck(HandshakeAckPayload),
    ClipboardUpdate(ClipboardUpdatePayload),
    FileTransfer(FileTransferPayload),
    Ping(PingPayload),
    Pong(PongPayload),
    Error(ErrorPayload),
}

// ─── HANDSHAKE ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionRange {
    pub min: u32,
    pub max: u32,
}

impl VersionRange {
    pub const SUPPORTED: VersionRange =
        VersionRange { min: crate::constants::MIN_PROTOCOL_VERSION, max: PROTOCOL_VERSION };

    /// Согласование: наибольшая общая версия или `None`.
    pub fn negotiate(self, other: VersionRange) -> Option<u32> {
        let v = self.max.min(other.max);
        (v >= self.min.max(other.min)).then_some(v)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandshakePayload {
    pub device: DeviceInfo,
    pub protocol: VersionRange,
    pub capabilities: Capabilities,
    /// Одноразовый токен из QR-кода пира: доказывает, что инициатор видел его
    /// экран, и заменяет сверку кода спаривания вручную. При обычном
    /// переподключении отсутствует — тогда `None` не должен попадать в JSON,
    /// иначе сломается побайтовая совместимость со старыми пирами.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing_token: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandshakeRejectReason {
    Unpaired,
    VersionMismatch,
    Blocked,
    Busy,
}

/// В TS дискриминатор — булево `accepted`. serde не умеет тегировать по bool,
/// поэтому untagged + типы-маркеры, которые принимают только `true`/`false`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HandshakeAckPayload {
    Accepted {
        accepted: True,
        device: DeviceInfo,
        protocol: u32,
        capabilities: Capabilities,
    },
    Rejected {
        accepted: False,
        reason: HandshakeRejectReason,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        protocol: Option<VersionRange>,
    },
}

macro_rules! bool_marker {
    ($name:ident, $value:literal) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
        pub struct $name;

        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_bool($value)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                if bool::deserialize(d)? == $value {
                    Ok($name)
                } else {
                    Err(serde::de::Error::custom(concat!("expected ", stringify!($value))))
                }
            }
        }
    };
}
bool_marker!(True, true);
bool_marker!(False, false);

// ─── CLIPBOARD_UPDATE ────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InlineEncoding {
    Utf8,
    Base64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "delivery", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum ClipboardItem {
    Inline { mime: ClipboardMime, encoding: InlineEncoding, data: String, size: u64 },
    Transfer { mime: ClipboardMime, size: u64, transfer_id: TransferId, file_index: u32 },
}

impl ClipboardItem {
    pub fn mime(&self) -> ClipboardMime {
        match self {
            ClipboardItem::Inline { mime, .. } | ClipboardItem::Transfer { mime, .. } => *mime,
        }
    }

    pub fn size(&self) -> u64 {
        match self {
            ClipboardItem::Inline { size, .. } | ClipboardItem::Transfer { size, .. } => *size,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardUpdatePayload {
    pub content_hash: Sha256Hex,
    pub origin: DeviceId,
    pub captured_at: u64,
    pub items: Vec<ClipboardItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitive: Option<bool>,
}

// ─── FILE_TRANSFER ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMeta {
    pub index: u32,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub sha256: Sha256Hex,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileTransferPurpose {
    File,
    Clipboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileRejectReason {
    Declined,
    TooLarge,
    NoSpace,
    Busy,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileCancelReason {
    User,
    Timeout,
    IoError,
    HashMismatch,
    Disconnected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum FileTransferPayload {
    Offer {
        transfer_id: TransferId,
        purpose: FileTransferPurpose,
        files: Vec<FileMeta>,
        total_size: u64,
        chunk_size: u32,
    },
    Accept {
        transfer_id: TransferId,
        /// Ключ — `FileMeta.index` (в JSON — строка "0", "1", …).
        #[serde(default, skip_serializing_if = "Option::is_none", with = "index_map")]
        resume_from: Option<BTreeMap<u32, u64>>,
    },
    Reject {
        transfer_id: TransferId,
        reason: FileRejectReason,
    },
    Ack {
        transfer_id: TransferId,
        file_index: u32,
        received: u64,
    },
    Complete {
        transfer_id: TransferId,
        file_index: u32,
        verified: bool,
    },
    Cancel {
        transfer_id: TransferId,
        reason: FileCancelReason,
    },
}

impl FileTransferPayload {
    pub fn transfer_id(&self) -> &TransferId {
        match self {
            FileTransferPayload::Offer { transfer_id, .. }
            | FileTransferPayload::Accept { transfer_id, .. }
            | FileTransferPayload::Reject { transfer_id, .. }
            | FileTransferPayload::Ack { transfer_id, .. }
            | FileTransferPayload::Complete { transfer_id, .. }
            | FileTransferPayload::Cancel { transfer_id, .. } => transfer_id,
        }
    }
}

/// Map с ключами-индексами. serde_json умеет читать `"0"` как `u32`, но не
/// через буфер `#[serde(flatten)]` (а `Message` использует flatten), поэтому
/// ключи парсим вручную.
mod index_map {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<BTreeMap<u32, u64>>, s: S) -> Result<S::Ok, S::Error> {
        v.as_ref()
            .map(|m| m.iter().map(|(k, v)| (k.to_string(), *v)).collect::<BTreeMap<_, _>>())
            .serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<BTreeMap<u32, u64>>, D::Error> {
        let Some(raw) = Option::<BTreeMap<String, u64>>::deserialize(d)? else {
            return Ok(None);
        };
        raw.into_iter()
            .map(|(k, v)| {
                if k.is_empty() || !k.bytes().all(|c| c.is_ascii_digit()) {
                    return Err(serde::de::Error::custom(format!("bad index key {k:?}")));
                }
                k.parse::<u32>().map(|k| (k, v)).map_err(serde::de::Error::custom)
            })
            .collect::<Result<_, _>>()
            .map(Some)
    }
}

// ─── PING / PONG / ERROR ─────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PingPayload {
    pub seq: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PongPayload {
    pub seq: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadMessage,
    UnsupportedType,
    NotHandshaken,
    HashMismatch,
    TooLarge,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub code: ErrorCode,
    pub message: String,
    pub fatal: bool,
}
