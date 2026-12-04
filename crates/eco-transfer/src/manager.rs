//! Маршрутизатор передач. Каждая передача — отдельная задача (`outgoing.rs` /
//! `incoming.rs`) со своим каналом управления; менеджер лишь раскладывает
//! входящие FILE_TRANSFER-сообщения и чанки по ключу `(пир, transferId)`.
//! Ключ включает пира: чужое устройство не может вмешаться в передачу,
//! даже зная её id.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eco_net::{Node, NodeEvent};
use eco_protocol::constants::{
    CLIPBOARD_MAX_BYTES, FILE_CHUNK_BYTES, FILE_TRANSFER_ACK_EVERY_BYTES, FILE_TRANSFER_WINDOW_BYTES,
};
use eco_protocol::hash::sha256_hex;
use eco_protocol::{
    Body, DeviceId, ErrorCode, ErrorPayload, FileCancelReason, FileMeta, FileRejectReason, FileTransferPayload,
    FileTransferPurpose, Message, MessageId, TransferId,
};
use tokio::sync::mpsc;

use crate::events::{Destination, IncomingOffer, TransferDirection, TransferEvent};
use crate::files::{guess_mime, hash_file};
use crate::{incoming, outgoing};

#[derive(Debug, Clone)]
pub struct TransferConfig {
    /// Потолок приёма в память (`Destination::Memory`).
    pub max_in_memory_bytes: u64,
    /// Потолок входящей передачи целиком; 0 — без ограничений.
    pub max_transfer_bytes: u64,
    /// Максимальный чанк, который мы принимаем (должен совпадать с `Capabilities.files.maxChunkBytes`).
    pub max_chunk_bytes: u32,
    /// Размер чанка при отправке (урезается до лимита пира).
    pub chunk_size: u32,
    pub window_bytes: u64,
    pub ack_every_bytes: u64,
    /// Сколько ждать решения по предложению.
    pub offer_timeout: Duration,
    /// Максимальная пауза без данных/подтверждений.
    pub idle_timeout: Duration,
}

impl Default for TransferConfig {
    fn default() -> Self {
        Self {
            max_in_memory_bytes: CLIPBOARD_MAX_BYTES as u64,
            max_transfer_bytes: 0,
            max_chunk_bytes: 64 * 1024,
            chunk_size: FILE_CHUNK_BYTES as u32,
            window_bytes: FILE_TRANSFER_WINDOW_BYTES,
            ack_every_bytes: FILE_TRANSFER_ACK_EVERY_BYTES,
            offer_timeout: Duration::from_secs(120),
            idle_timeout: Duration::from_secs(30),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error(transparent)]
    Net(#[from] eco_net::NetError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("peer {0} is not connected")]
    NotConnected(DeviceId),
    #[error("peer does not accept files")]
    FilesDisabled,
    #[error("no pending offer {0}")]
    UnknownOffer(TransferId),
    #[error("no active transfer {0}")]
    UnknownTransfer(TransferId),
    #[error("transfer {0} already exists")]
    Duplicate(TransferId),
    #[error("transfer of {size} bytes exceeds the in-memory limit of {limit}")]
    TooLarge { size: u64, limit: u64 },
    #[error("nothing to send")]
    Empty,
}

/// Файл в памяти для `send_in_memory`.
#[derive(Debug, Clone)]
pub struct InMemoryFile {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

pub(crate) type Key = (DeviceId, TransferId);

pub(crate) enum OutCtl {
    Accept { resume_from: BTreeMap<u32, u64> },
    Reject(FileRejectReason),
    Ack { file_index: u32, received: u64 },
    Complete { file_index: u32, verified: bool },
    Cancel(FileCancelReason),
    Disconnected,
    LocalCancel,
}

pub(crate) enum InCtl {
    Chunk { file_index: u32, offset: u64, data: Vec<u8> },
    Cancel(FileCancelReason),
    Disconnected,
    LocalCancel,
}

enum Route {
    Outgoing(mpsc::Sender<OutCtl>),
    Pending { offer: IncomingOffer, message_id: MessageId, chunk_size: u32 },
    Incoming(mpsc::Sender<InCtl>),
}

/// Снимок маршрута без удержания блокировки (для последующих `await`).
enum RouteKind {
    Out(mpsc::Sender<OutCtl>),
    In(mpsc::Sender<InCtl>),
    Pending,
}

impl RouteKind {
    fn of(route: &Route) -> Self {
        match route {
            Route::Outgoing(tx) => RouteKind::Out(tx.clone()),
            Route::Incoming(tx) => RouteKind::In(tx.clone()),
            Route::Pending { .. } => RouteKind::Pending,
        }
    }
}

pub(crate) struct Shared {
    pub node: Node,
    pub config: TransferConfig,
    pub events: mpsc::UnboundedSender<TransferEvent>,
    routes: Mutex<HashMap<Key, Route>>,
}

impl Shared {
    pub fn emit(&self, event: TransferEvent) {
        let _ = self.events.send(event);
    }

    pub fn remove_route(&self, key: &Key) {
        self.routes.lock().unwrap().remove(key);
    }

    pub async fn send(&self, to: &DeviceId, payload: FileTransferPayload) -> eco_net::Result<()> {
        self.node.send(to, Body::FileTransfer(payload)).await
    }
}

#[derive(Clone)]
pub struct TransferManager {
    shared: Arc<Shared>,
}

impl TransferManager {
    pub fn new(node: Node, config: TransferConfig) -> (Self, mpsc::UnboundedReceiver<TransferEvent>) {
        let (events, rx) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared { node, config, events, routes: Mutex::default() });
        (Self { shared }, rx)
    }

    /// Обрабатывает событие узла. Возвращает событие обратно, если оно не
    /// относится к передачам (`PeerDisconnected` возвращается всегда — он
    /// нужен и приложению).
    pub async fn handle_event(&self, event: NodeEvent) -> Option<NodeEvent> {
        match event {
            NodeEvent::Message { from, message } if matches!(message.body, Body::FileTransfer(_)) => {
                self.on_message(from, message).await;
                None
            }
            NodeEvent::FileChunk { from, transfer_id, file_index, offset, data } => {
                let tx = match self.shared.routes.lock().unwrap().get(&(from.clone(), transfer_id.clone())) {
                    Some(Route::Incoming(tx)) => Some(tx.clone()),
                    _ => None,
                };
                match tx {
                    // Ожидание места в канале задачи = backpressure до сети.
                    Some(tx) => {
                        let _ = tx.send(InCtl::Chunk { file_index, offset, data }).await;
                    }
                    None => log::debug!("chunk for unknown transfer {transfer_id} from {from}"),
                }
                None
            }
            NodeEvent::PeerDisconnected { ref device_id, .. } => {
                self.on_disconnect(device_id).await;
                Some(event)
            }
            other => Some(other),
        }
    }

    /// Отправляет файлы с диска. Возвращает id передачи сразу после отправки
    /// предложения; дальнейший ход — через события.
    pub async fn send_files(&self, to: &DeviceId, paths: &[PathBuf]) -> Result<TransferId, TransferError> {
        if paths.is_empty() {
            return Err(TransferError::Empty);
        }
        let chunk_size = self.peer_chunk_size(to)?;
        let mut files = Vec::with_capacity(paths.len());
        let mut sources = Vec::with_capacity(paths.len());
        for (index, path) in paths.iter().enumerate() {
            let (sha256, size) = hash_file(path.clone()).await?;
            let modified_at = std::fs::metadata(path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64);
            files.push(FileMeta {
                index: index as u32,
                name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into()),
                size,
                mime: guess_mime(path).into(),
                sha256,
                modified_at,
            });
            sources.push(outgoing::Source::Path(path.clone()));
        }
        let transfer_id = TransferId::random();
        self.start_outgoing(to, transfer_id.clone(), FileTransferPurpose::File, files, sources, chunk_size)?;
        Ok(transfer_id)
    }

    /// Отправляет байты из памяти с заданным `transfer_id` (для deferred-частей
    /// CLIPBOARD_UPDATE id задан заранее — он уже указан в сообщении).
    pub async fn send_in_memory(
        &self,
        to: &DeviceId,
        transfer_id: TransferId,
        purpose: FileTransferPurpose,
        files: Vec<InMemoryFile>,
    ) -> Result<(), TransferError> {
        if files.is_empty() {
            return Err(TransferError::Empty);
        }
        let chunk_size = self.peer_chunk_size(to)?;
        let metas = files
            .iter()
            .enumerate()
            .map(|(i, f)| FileMeta {
                index: i as u32,
                name: f.name.clone(),
                size: f.bytes.len() as u64,
                mime: f.mime.clone(),
                sha256: sha256_hex(&f.bytes),
                modified_at: None,
            })
            .collect();
        let sources = files.into_iter().map(|f| outgoing::Source::Bytes(Arc::new(f.bytes))).collect();
        self.start_outgoing(to, transfer_id, purpose, metas, sources, chunk_size)
    }

    /// Принимает предложение.
    pub async fn accept(&self, from: &DeviceId, transfer_id: &TransferId, destination: Destination) -> Result<(), TransferError> {
        let key = (from.clone(), transfer_id.clone());
        let (tx, rx) = mpsc::channel(64);
        let (offer, message_id, chunk_size) = {
            let mut routes = self.shared.routes.lock().unwrap();
            let Some(Route::Pending { offer, .. }) = routes.get(&key) else {
                return Err(TransferError::UnknownOffer(transfer_id.clone()));
            };
            if matches!(destination, Destination::Memory) && offer.total_size > self.shared.config.max_in_memory_bytes {
                return Err(TransferError::TooLarge {
                    size: offer.total_size,
                    limit: self.shared.config.max_in_memory_bytes,
                });
            }
            let Some(Route::Pending { offer, message_id, chunk_size }) = routes.insert(key, Route::Incoming(tx)) else {
                unreachable!("checked above");
            };
            (offer, message_id, chunk_size)
        };
        tokio::spawn(incoming::run(self.shared.clone(), offer, message_id, chunk_size, destination, rx));
        Ok(())
    }

    /// Отклоняет предложение.
    pub async fn reject(&self, from: &DeviceId, transfer_id: &TransferId, reason: FileRejectReason) -> Result<(), TransferError> {
        let removed = self.shared.routes.lock().unwrap().remove(&(from.clone(), transfer_id.clone()));
        let Some(Route::Pending { message_id, .. }) = removed else {
            return Err(TransferError::UnknownOffer(transfer_id.clone()));
        };
        let body = Body::FileTransfer(FileTransferPayload::Reject { transfer_id: transfer_id.clone(), reason });
        self.shared.node.reply(from, &message_id, body).await?;
        Ok(())
    }

    /// Отменяет активную передачу (любого направления) или ожидающее предложение.
    pub async fn cancel(&self, peer: &DeviceId, transfer_id: &TransferId) -> Result<(), TransferError> {
        let key = (peer.clone(), transfer_id.clone());
        let kind = self.shared.routes.lock().unwrap().get(&key).map(RouteKind::of);
        match kind {
            Some(RouteKind::Out(tx)) => {
                let _ = tx.send(OutCtl::LocalCancel).await;
                Ok(())
            }
            Some(RouteKind::In(tx)) => {
                let _ = tx.send(InCtl::LocalCancel).await;
                Ok(())
            }
            Some(RouteKind::Pending) => self.reject(peer, transfer_id, FileRejectReason::Declined).await,
            None => Err(TransferError::UnknownTransfer(transfer_id.clone())),
        }
    }

    /// Ожидающие решения предложения (например, для UI после перезапуска окна).
    pub fn pending_offers(&self) -> Vec<IncomingOffer> {
        self.shared
            .routes
            .lock()
            .unwrap()
            .values()
            .filter_map(|r| match r {
                Route::Pending { offer, .. } => Some(offer.clone()),
                _ => None,
            })
            .collect()
    }

    fn peer_chunk_size(&self, to: &DeviceId) -> Result<u32, TransferError> {
        let peer = self
            .shared
            .node
            .peers()
            .into_iter()
            .find(|p| &p.device.id == to)
            .ok_or_else(|| TransferError::NotConnected(to.clone()))?;
        if !peer.capabilities.files.enabled {
            return Err(TransferError::FilesDisabled);
        }
        let peer_max = peer.capabilities.files.max_chunk_bytes.min(u32::MAX as u64) as u32;
        Ok(self.shared.config.chunk_size.min(peer_max).max(1))
    }

    fn start_outgoing(
        &self,
        to: &DeviceId,
        transfer_id: TransferId,
        purpose: FileTransferPurpose,
        files: Vec<FileMeta>,
        sources: Vec<outgoing::Source>,
        chunk_size: u32,
    ) -> Result<(), TransferError> {
        let key = (to.clone(), transfer_id.clone());
        let (tx, rx) = mpsc::channel(64);
        {
            let mut routes = self.shared.routes.lock().unwrap();
            if routes.contains_key(&key) {
                return Err(TransferError::Duplicate(transfer_id));
            }
            routes.insert(key, Route::Outgoing(tx));
        }
        let offer = FileTransferPayload::Offer {
            transfer_id,
            purpose,
            total_size: files.iter().map(|f| f.size).sum(),
            files,
            chunk_size,
        };
        tokio::spawn(outgoing::run(self.shared.clone(), to.clone(), offer, sources, rx));
        Ok(())
    }

    async fn on_message(&self, from: DeviceId, message: Message) {
        let Body::FileTransfer(payload) = message.body else { return };
        let key = (from.clone(), payload.transfer_id().clone());

        if let FileTransferPayload::Offer { transfer_id, purpose, files, total_size, chunk_size } = payload {
            return self.on_offer(from, message.id, transfer_id, purpose, files, total_size, chunk_size).await;
        }

        let kind = self.shared.routes.lock().unwrap().get(&key).map(RouteKind::of);
        match (kind, payload) {
            (Some(RouteKind::Out(tx)), p) => {
                let ctl = match p {
                    FileTransferPayload::Accept { resume_from, .. } => {
                        OutCtl::Accept { resume_from: resume_from.unwrap_or_default() }
                    }
                    FileTransferPayload::Reject { reason, .. } => OutCtl::Reject(reason),
                    FileTransferPayload::Ack { file_index, received, .. } => OutCtl::Ack { file_index, received },
                    FileTransferPayload::Complete { file_index, verified, .. } => OutCtl::Complete { file_index, verified },
                    FileTransferPayload::Cancel { reason, .. } => OutCtl::Cancel(reason),
                    FileTransferPayload::Offer { .. } => unreachable!("handled above"),
                };
                let _ = tx.send(ctl).await;
            }
            (Some(RouteKind::In(tx)), FileTransferPayload::Cancel { reason, .. }) => {
                let _ = tx.send(InCtl::Cancel(reason)).await;
            }
            (Some(RouteKind::Pending), FileTransferPayload::Cancel { .. }) => {
                self.shared.remove_route(&key);
                self.shared.emit(TransferEvent::Failed {
                    transfer_id: key.1,
                    peer: key.0,
                    direction: TransferDirection::Receive,
                    reason: "offer withdrawn by sender".into(),
                });
            }
            _ => log::debug!("unexpected FILE_TRANSFER message for {} from {from}", key.1),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn on_offer(
        &self,
        from: DeviceId,
        message_id: MessageId,
        transfer_id: TransferId,
        purpose: FileTransferPurpose,
        files: Vec<FileMeta>,
        total_size: u64,
        chunk_size: u32,
    ) {
        let cfg = &self.shared.config;
        let reply_reject = |reason| {
            Body::FileTransfer(FileTransferPayload::Reject { transfer_id: transfer_id.clone(), reason })
        };

        // Структурные ошибки — ERROR (это баг отправителя), лимиты — reject.
        let invalid = if files.len() > 10_000 {
            Some("too many files")
        } else if files.iter().enumerate().any(|(i, f)| f.index as usize != i) {
            Some("file indices must be 0..n in order")
        } else if files.iter().map(|f| f.size).try_fold(0u64, u64::checked_add) != Some(total_size) {
            Some("totalSize does not match the sum of file sizes")
        } else if chunk_size > cfg.max_chunk_bytes {
            Some("chunkSize exceeds our maxChunkBytes")
        } else {
            None
        };
        if let Some(problem) = invalid {
            let err = ErrorPayload { code: ErrorCode::BadMessage, message: problem.into(), fatal: false };
            let _ = self.shared.node.reply(&from, &message_id, Body::Error(err)).await;
            return;
        }
        let too_large = (cfg.max_transfer_bytes != 0 && total_size > cfg.max_transfer_bytes)
            || (purpose == FileTransferPurpose::Clipboard && total_size > cfg.max_in_memory_bytes);
        if too_large {
            let _ = self.shared.node.reply(&from, &message_id, reply_reject(FileRejectReason::TooLarge)).await;
            return;
        }

        let key = (from.clone(), transfer_id.clone());
        let offer = IncomingOffer { from: from.clone(), transfer_id: transfer_id.clone(), purpose, files, total_size };
        let duplicate = {
            let mut routes = self.shared.routes.lock().unwrap();
            let duplicate = routes.contains_key(&key);
            if !duplicate {
                routes.insert(key.clone(), Route::Pending { offer: offer.clone(), message_id: message_id.clone(), chunk_size });
            }
            duplicate
        };
        if duplicate {
            let err = ErrorPayload { code: ErrorCode::BadMessage, message: "duplicate transferId".into(), fatal: false };
            let _ = self.shared.node.reply(&from, &message_id, Body::Error(err)).await;
            return;
        }
        self.shared.emit(TransferEvent::Offered(offer));

        // Никто не ответил вовремя — отклоняем.
        let manager = self.clone();
        let timeout = cfg.offer_timeout;
        tokio::spawn(async move {
            tokio::time::sleep(timeout).await;
            if manager.reject(&key.0, &key.1, FileRejectReason::Declined).await.is_ok() {
                manager.shared.emit(TransferEvent::Failed {
                    transfer_id: key.1,
                    peer: key.0,
                    direction: TransferDirection::Receive,
                    reason: "offer timed out".into(),
                });
            }
        });
    }

    async fn on_disconnect(&self, device_id: &DeviceId) {
        let mut outgoing = Vec::new();
        let mut incoming = Vec::new();
        let mut pending = Vec::new();
        {
            let mut routes = self.shared.routes.lock().unwrap();
            routes.retain(|(peer, id), route| {
                if peer != device_id {
                    return true;
                }
                match route {
                    Route::Outgoing(tx) => outgoing.push(tx.clone()),
                    Route::Incoming(tx) => incoming.push(tx.clone()),
                    Route::Pending { .. } => {
                        pending.push(id.clone());
                        return false;
                    }
                }
                true
            });
        }
        for tx in outgoing {
            let _ = tx.send(OutCtl::Disconnected).await;
        }
        for tx in incoming {
            let _ = tx.send(InCtl::Disconnected).await;
        }
        for transfer_id in pending {
            self.shared.emit(TransferEvent::Failed {
                transfer_id,
                peer: device_id.clone(),
                direction: TransferDirection::Receive,
                reason: "peer disconnected".into(),
            });
        }
    }
}
