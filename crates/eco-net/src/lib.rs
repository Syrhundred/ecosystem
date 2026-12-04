//! # eco-net
//!
//! Локальная P2P-сеть Ecosystem:
//!
//! * **Discovery** — mDNS/DNS-SD (`_ecosystem._tcp`), `mdns-sd`.
//! * **Транспорт** — WebSocket (`tokio-tungstenite`), только бинарные сообщения.
//! * **Шифрование** — `Noise_XX_25519_AESGCM_SHA256` (`snow`) с фрагментацией
//!   логических фреймов поверх 64 KiB-сообщений Noise.
//! * **Доверие** — статические ключи + спаривание по 6-значному коду (SAS),
//!   trust store связывает ключ с DeviceId.
//! * **Сессии** — HANDSHAKE/ACK, согласование версии, PING/PONG, диспетчеризация.
//!
//! ```no_run
//! # async fn demo() -> eco_net::Result<()> {
//! use eco_net::{Identity, Node, NodeConfig, NodeEvent};
//!
//! let identity = Identity::load_or_create("identity.json".as_ref())?;
//! let (node, mut events) = Node::start(NodeConfig::new(identity, "Workstation")).await?;
//!
//! while let Some(event) = events.recv().await {
//!     match event {
//!         NodeEvent::PairingRequested(req) => {
//!             println!("Код спаривания: {} — совпадает на втором устройстве?", req.code);
//!             node.respond_pairing(req.id, true);
//!         }
//!         NodeEvent::Message { from, message } => println!("{from}: {}", message.type_name()),
//!         _ => {}
//!     }
//! }
//! # Ok(()) }
//! ```

mod channel;
mod discovery;
mod error;
mod events;
mod identity;
mod node;
mod pairing;
mod session;
mod trust;

pub use error::{NetError, Result};
pub use events::{Direction, DiscoveredPeer, NodeEvent, PairingRequest, PeerInfo};
pub use identity::{default_device_name, key_fingerprint, Identity};
pub use node::{ConnectOptions, Node, NodeConfig};
pub use pairing::{PAIRING_TIMEOUT, PAIRING_TOKEN_TTL};
pub use trust::{PairedDevice, TrustStore};
