//! # eco-protocol
//!
//! Rust-зеркало `@ecosystem/protocol`: типы сообщений (serde), валидация,
//! `contentHash`, бинарные фреймы, сборка CLIPBOARD_UPDATE, код спаривания.
//!
//! Источник истины по форме сообщений — TypeScript (`packages/protocol`),
//! спецификация — `docs/protocol.md`. Совместимость двух реализаций
//! проверяется общими фикстурами `fixtures/protocol/*.json`
//! (`tests/conformance.rs` здесь и `conformance.test.ts` в TS).

pub mod binary;
pub mod clipboard;
pub mod codec;
pub mod constants;
pub mod filename;
pub mod hash;
pub mod ids;
pub mod messages;
pub mod pairing;
pub mod types;

pub use codec::{decode, encode, DecodeError};
pub use ids::{DeviceId, MessageId, Sha256Hex, TransferId};
pub use messages::*;
pub use types::*;
