//! # eco-transfer
//!
//! Движок `FILE_TRANSFER` поверх `eco-net`:
//!
//! * offer / accept / reject с таймаутом решения;
//! * бинарные FILE_CHUNK с управлением потоком по `ack` (окно 4 MiB);
//! * потоковая проверка SHA-256 и атомарное сохранение (`.part` → итоговое имя);
//! * докачка: недокачанный файл продолжается при повторной отправке того же
//!   содержимого, даже новой передачей;
//! * приём в память — для крупных частей содержимого буфера обмена;
//! * санитизация имён (`eco_protocol::filename`), уникальные имена при коллизиях.
//!
//! ```no_run
//! # async fn demo(node: eco_net::Node, mut events: tokio::sync::mpsc::Receiver<eco_net::NodeEvent>) {
//! use eco_transfer::{Destination, TransferConfig, TransferEvent, TransferManager};
//!
//! let (transfers, mut transfer_events) = TransferManager::new(node, TransferConfig::default());
//! loop {
//!     tokio::select! {
//!         Some(ev) = events.recv() => {
//!             // Менеджер забирает FILE_TRANSFER и чанки, остальное возвращает.
//!             let Some(ev) = transfers.handle_event(ev).await else { continue };
//!             println!("{ev:?}");
//!         }
//!         Some(ev) = transfer_events.recv() => {
//!             if let TransferEvent::Offered(offer) = ev {
//!                 let dir = Destination::Directory("Downloads".into());
//!                 transfers.accept(&offer.from, &offer.transfer_id, dir).await.unwrap();
//!             }
//!         }
//!     }
//! }
//! # }
//! ```

mod events;
mod files;
mod incoming;
mod manager;
mod outgoing;
mod progress;

pub use events::{Destination, IncomingOffer, TransferDirection, TransferEvent};
pub use manager::{InMemoryFile, TransferConfig, TransferError, TransferManager};
