//! Логические фреймы внутри защищённого канала (зеркало `binary.ts`):
//!
//! ```text
//! 0x00  JSON:        [0x00][UTF-8 JSON Message]
//! 0x01  FILE_CHUNK:  [0x01][transferId: 16][fileIndex: u32 BE][offset: u64 BE][data…]
//! ```

use crate::codec::{self, DecodeError};
use crate::ids::TransferId;
use crate::messages::{ErrorCode, Message};

pub const FRAME_JSON: u8 = 0x00;
pub const FRAME_FILE_CHUNK: u8 = 0x01;
pub const FILE_CHUNK_HEADER_BYTES: usize = 1 + 16 + 4 + 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChunk<'a> {
    pub transfer_id: TransferId,
    pub file_index: u32,
    pub offset: u64,
    pub data: &'a [u8],
}

#[derive(Debug)]
pub enum Frame<'a> {
    Json(Message),
    Chunk(FileChunk<'a>),
}

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("empty frame")]
    Empty,
    #[error("unknown frame kind 0x{0:02x}")]
    UnknownKind(u8),
    #[error("truncated FILE_CHUNK header")]
    Truncated,
    #[error(transparent)]
    Message(#[from] DecodeError),
}

impl FrameError {
    /// Код для ERROR-ответа пиру.
    pub fn error_code(&self) -> ErrorCode {
        match self {
            FrameError::Message(e) => e.code,
            _ => ErrorCode::BadMessage,
        }
    }
}

pub fn encode_json_frame(message: &Message) -> Vec<u8> {
    let json = codec::encode(message);
    let mut out = Vec::with_capacity(1 + json.len());
    out.push(FRAME_JSON);
    out.extend_from_slice(json.as_bytes());
    out
}

pub fn encode_file_chunk(chunk: &FileChunk<'_>) -> Vec<u8> {
    let mut out = Vec::with_capacity(FILE_CHUNK_HEADER_BYTES + chunk.data.len());
    out.push(FRAME_FILE_CHUNK);
    out.extend_from_slice(&chunk.transfer_id.to_bytes());
    out.extend_from_slice(&chunk.file_index.to_be_bytes());
    out.extend_from_slice(&chunk.offset.to_be_bytes());
    out.extend_from_slice(chunk.data);
    out
}

pub fn decode_frame(frame: &[u8]) -> Result<Frame<'_>, FrameError> {
    match frame.first() {
        None => Err(FrameError::Empty),
        Some(&FRAME_JSON) => Ok(Frame::Json(codec::decode_bytes(&frame[1..])?)),
        Some(&FRAME_FILE_CHUNK) => {
            if frame.len() < FILE_CHUNK_HEADER_BYTES {
                return Err(FrameError::Truncated);
            }
            let id: [u8; 16] = frame[1..17].try_into().expect("length checked");
            Ok(Frame::Chunk(FileChunk {
                transfer_id: TransferId::from_bytes(id),
                file_index: u32::from_be_bytes(frame[17..21].try_into().expect("length checked")),
                offset: u64::from_be_bytes(frame[21..29].try_into().expect("length checked")),
                data: &frame[FILE_CHUNK_HEADER_BYTES..],
            }))
        }
        Some(&kind) => Err(FrameError::UnknownKind(kind)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::DeviceId;
    use crate::messages::{Body, PingPayload};

    #[test]
    fn chunk_roundtrip() {
        let chunk = FileChunk {
            transfer_id: TransferId::random(),
            file_index: 7,
            offset: (1 << 40) + 5,
            data: &[1, 2, 3, 4],
        };
        let bytes = encode_file_chunk(&chunk);
        assert_eq!(bytes.len(), 29 + 4);
        match decode_frame(&bytes).unwrap() {
            Frame::Chunk(back) => assert_eq!(back, chunk),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn json_roundtrip() {
        let msg = Message::new(DeviceId::random(), Body::Ping(PingPayload { seq: 42 }));
        match decode_frame(&encode_json_frame(&msg)).unwrap() {
            Frame::Json(back) => assert_eq!(back, msg),
            other => panic!("unexpected {other:?}"),
        }
    }
}
