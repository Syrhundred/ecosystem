//! Сериализация и валидация. Правила идентичны `packages/protocol/src/codec.ts`:
//! serde проверяет структуру и типы, `validate` — смысловые ограничения,
//! которые в типах не выразить (длины строк, непустые списки, text/* ⇔ utf8…).

use std::collections::HashSet;

use serde_json::Value;

use crate::ids::{is_uuid, MessageId};
use crate::messages::*;
use crate::types::{Capabilities, DeviceInfo};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code:?}: {message}")]
pub struct DecodeError {
    /// `BadMessage` или `UnsupportedType` (последний — не фатален).
    pub code: ErrorCode,
    pub message: String,
    /// id исходного сообщения, если его удалось прочитать — для `replyTo` в ERROR.
    pub id: Option<MessageId>,
}

pub fn encode(message: &Message) -> String {
    serde_json::to_string(message).expect("protocol types always serialize")
}

pub fn decode(json: &str) -> Result<Message, DecodeError> {
    let value: Value = serde_json::from_str(json).map_err(|_| DecodeError {
        code: ErrorCode::BadMessage,
        message: "invalid JSON".into(),
        id: None,
    })?;
    decode_value(value)
}

pub fn decode_bytes(json: &[u8]) -> Result<Message, DecodeError> {
    let value: Value = serde_json::from_slice(json).map_err(|_| DecodeError {
        code: ErrorCode::BadMessage,
        message: "invalid JSON".into(),
        id: None,
    })?;
    decode_value(value)
}

fn decode_value(value: Value) -> Result<Message, DecodeError> {
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_uuid(s))
        .and_then(|s| s.parse::<MessageId>().ok());
    let bad = |message: String| DecodeError { code: ErrorCode::BadMessage, message, id: id.clone() };

    if !value.is_object() {
        return Err(bad("$: expected object".into()));
    }
    // Неизвестный тип отличаем от битого сообщения: его просто игнорируют.
    if let Some(t) = value.get("type").and_then(Value::as_str) {
        if !MESSAGE_TYPES.contains(&t) {
            return Err(DecodeError {
                code: ErrorCode::UnsupportedType,
                message: format!("unknown message type \"{t}\""),
                id: id.clone(),
            });
        }
    }

    let message: Message = serde_json::from_value(value).map_err(|e| bad(e.to_string()))?;
    validate(&message).map_err(bad)?;
    Ok(message)
}

// ─── Смысловая валидация ────────────────────────────────────────────────────

type VResult = Result<(), String>;

fn validate(m: &Message) -> VResult {
    if m.v < 1 {
        return Err("$.v: expected integer ≥ 1".into());
    }
    match &m.body {
        Body::Handshake(p) => {
            device_info(&p.device, "$.payload.device")?;
            version_range(p.protocol, "$.payload.protocol")?;
            capabilities(&p.capabilities, "$.payload.capabilities")?;
            ensure(
                p.pairing_token.as_deref().is_none_or(crate::pairing::is_pairing_token),
                "$.payload.pairingToken: expected 22 base62 characters",
            )
        }
        Body::HandshakeAck(HandshakeAckPayload::Accepted { device, protocol, capabilities: c, .. }) => {
            device_info(device, "$.payload.device")?;
            ensure(*protocol >= 1, "$.payload.protocol: expected integer ≥ 1")?;
            capabilities(c, "$.payload.capabilities")
        }
        Body::HandshakeAck(HandshakeAckPayload::Rejected { protocol, .. }) => {
            protocol.map_or(Ok(()), |r| version_range(r, "$.payload.protocol"))
        }
        Body::ClipboardUpdate(p) => clipboard_update(p),
        Body::FileTransfer(p) => file_transfer(p),
        Body::Ping(_) | Body::Pong(_) | Body::Error(_) => Ok(()),
    }
}

fn ensure(cond: bool, msg: &str) -> VResult {
    if cond {
        Ok(())
    } else {
        Err(msg.to_owned())
    }
}

/// Длины считаем в UTF-16 code units — так же, как `String.length` в JS.
fn len_between(s: &str, min: usize, max: usize, path: &str) -> VResult {
    let n = s.encode_utf16().count();
    ensure((min..=max).contains(&n), &format!("{path}: length must be in [{min}, {max}]"))
}

fn device_info(d: &DeviceInfo, path: &str) -> VResult {
    len_between(&d.name, 1, 128, &format!("{path}.name"))?;
    if let Some(model) = &d.model {
        len_between(model, 0, 128, &format!("{path}.model"))?;
    }
    len_between(&d.app_version, 1, 64, &format!("{path}.appVersion"))
}

fn version_range(r: VersionRange, path: &str) -> VResult {
    ensure(r.min >= 1 && r.max >= 1, &format!("{path}: versions must be ≥ 1"))?;
    ensure(r.min <= r.max, &format!("{path}: min > max"))
}

fn capabilities(c: &Capabilities, path: &str) -> VResult {
    ensure(c.files.max_chunk_bytes >= 1, &format!("{path}.files.maxChunkBytes: expected ≥ 1"))
}

fn clipboard_update(p: &ClipboardUpdatePayload) -> VResult {
    ensure(!p.items.is_empty(), "$.payload.items: empty")?;
    let mut seen = HashSet::new();
    for (i, item) in p.items.iter().enumerate() {
        ensure(seen.insert(item.mime()), "$.payload.items: duplicate mime")?;
        if let ClipboardItem::Inline { mime, encoding, .. } = item {
            ensure(
                mime.is_text() == (*encoding == InlineEncoding::Utf8),
                &format!("$.payload.items[{i}]: text/* must be utf8, binary must be base64"),
            )?;
        }
    }
    Ok(())
}

fn file_transfer(p: &FileTransferPayload) -> VResult {
    if let FileTransferPayload::Offer { files, chunk_size, .. } = p {
        ensure(!files.is_empty(), "$.payload.files: empty")?;
        ensure(*chunk_size >= 1, "$.payload.chunkSize: expected ≥ 1")?;
        for (i, f) in files.iter().enumerate() {
            len_between(&f.name, 1, 255, &format!("$.payload.files[{i}].name"))?;
            len_between(&f.mime, 1, 255, &format!("$.payload.files[{i}].mime"))?;
        }
    }
    Ok(())
}
