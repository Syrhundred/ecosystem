//! # eco-sync
//!
//! Связывает системный буфер обмена (`eco-clipboard`) с сетью (`eco-net`,
//! `eco-transfer`):
//!
//! * локальное копирование → `CLIPBOARD_UPDATE` всем подключённым пирам,
//!   для каждого с учётом объявленных им MIME-типов и лимита размера;
//!   части больше 256 KiB (картинки) идут следом через FILE_TRANSFER
//!   (`purpose: "clipboard"`, приём в память);
//! * входящий `CLIPBOARD_UPDATE` → (докачка частей) → проверка `contentHash`
//!   → запись в буфер.
//!
//! Этот же сервис использует Tauri-приложение и headless-демон `eco-node`.
//!
//! **Защита от циклов** на двух уровнях: watcher не сообщает о собственных
//! записях, а `last_hash` отбрасывает содержимое, которое уже синхронизировано
//! (например, пришло от второго пира).

#[cfg(feature = "shortcuts")]
mod rtf;
#[cfg(feature = "shortcuts")]
pub mod shortcuts;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eco_clipboard::{ClipboardContent, ClipboardSink, WriteOptions};
#[cfg(feature = "system-clipboard")]
use eco_clipboard::{ClipboardChange, ClipboardWatcher};
use eco_net::{Node, NodeEvent, PeerInfo};
use eco_protocol::clipboard::{build_clipboard_update, resolve_clipboard_update, BuildOptions, ClipboardDraft, Representation};
use eco_protocol::{
    Body, ClipboardItem, ClipboardMime, ClipboardUpdatePayload, DeviceId, ErrorCode, ErrorPayload, FileRejectReason,
    FileTransferPurpose, TransferId,
};
use eco_transfer::{Destination, InMemoryFile, TransferEvent, TransferManager};
use tokio::sync::mpsc;

/// Сколько ждать докачки частей CLIPBOARD_UPDATE.
const PENDING_TTL: Duration = Duration::from_secs(120);

/// Что произошло с буфером — для UI/логов.
#[derive(Debug, Clone)]
pub enum SyncActivity {
    /// Локальная копия отправлена `peers` устройствам.
    Sent { content_hash: String, peers: usize, bytes: usize, summary: ContentSummary },
    /// Содержимое с устройства `from` записано в локальный буфер.
    Applied { content_hash: String, from: DeviceId, summary: ContentSummary },
    /// Содержимое принято, но буфер не подключён (`eco-node --no-clipboard`).
    Received { content_hash: String, from: DeviceId, summary: ContentSummary },
    /// Что-то не отправлено/не применено.
    Skipped { reason: SkipReason },
}

struct PendingUpdate {
    payload: ClipboardUpdatePayload,
    since: Instant,
}

#[derive(Clone)]
pub struct ClipboardSync {
    node: Node,
    transfers: TransferManager,
    sink: Option<Arc<dyn ClipboardSink>>,
    last_hash: Arc<Mutex<Option<String>>>,
    /// Входящие CLIPBOARD_UPDATE, ждущие своих FILE_TRANSFER.
    pending: Arc<Mutex<HashMap<(DeviceId, TransferId), PendingUpdate>>>,
    /// Наши (clipboard) передачи — их события не показываем как «файлы».
    own_transfers: Arc<Mutex<HashSet<(DeviceId, TransferId)>>>,
    /// Пауза синхронизации (переключатель в UI/трее).
    enabled: Arc<AtomicBool>,
    activity: mpsc::UnboundedSender<SyncActivity>,
}

impl ClipboardSync {
    /// Запускает сервис с системным буфером обмена (десктоп, `eco-node`).
    /// `clipboard = None` — только сеть (принятое содержимое сообщается через
    /// `SyncActivity::Received`, а не пишется в буфер).
    ///
    /// Приложение передаёт сюда события: `handle_event` (узел) и
    /// `handle_transfer_event` (передачи).
    #[cfg(feature = "system-clipboard")]
    pub fn start(
        node: Node,
        transfers: TransferManager,
        clipboard: Option<(Arc<ClipboardWatcher>, std::sync::mpsc::Receiver<ClipboardChange>)>,
    ) -> (Self, mpsc::UnboundedReceiver<SyncActivity>) {
        let sink = clipboard.as_ref().map(|(w, _)| w.clone() as Arc<dyn ClipboardSink>);
        let (sync, activity_rx) = Self::start_with(node, transfers, sink);
        if let Some((_, changes)) = clipboard {
            sync.spawn_change_bridge(changes);
        }
        (sync, activity_rx)
    }

    /// Запускает сервис с произвольным приёмником записи. Так его поднимает
    /// Android: буфером там владеет Kotlin, а потока локальных изменений нет
    /// вовсе — читать буфер в фоне Android не даёт, поэтому о копировании на
    /// телефоне сообщает UI вызовом [`ClipboardSync::share`].
    pub fn start_with(
        node: Node,
        transfers: TransferManager,
        sink: Option<Arc<dyn ClipboardSink>>,
    ) -> (Self, mpsc::UnboundedReceiver<SyncActivity>) {
        let (activity, activity_rx) = mpsc::unbounded_channel();
        let sync = Self {
            node,
            transfers,
            sink,
            last_hash: Arc::default(),
            pending: Arc::default(),
            own_transfers: Arc::default(),
            enabled: Arc::new(AtomicBool::new(true)),
            activity,
        };
        (sync, activity_rx)
    }

    /// Watcher отдаёт события в std-канал из своего потока — мостим в tokio.
    #[cfg(feature = "system-clipboard")]
    fn spawn_change_bridge(&self, changes: std::sync::mpsc::Receiver<ClipboardChange>) {
        let (tx, mut rx) = mpsc::unbounded_channel();
        std::thread::Builder::new()
            .name("eco-sync-bridge".into())
            .spawn(move || {
                for change in changes {
                    if tx.send(change).is_err() {
                        break;
                    }
                }
            })
            .expect("spawn bridge thread");
        let s = self.clone();
        tokio::spawn(async move {
            while let Some(change) = rx.recv().await {
                let captured_at = change.captured_at_ms();
                s.share(change.content, captured_at).await;
            }
        });
    }

    /// Включает/выключает синхронизацию в обе стороны. На паузе локальные
    /// копии не отправляются, а входящее содержимое не пишется в буфер.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        if !enabled {
            self.pending.lock().unwrap().clear();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Отправляет содержимое всем подключённым пирам. Возвращает число получателей.
    pub async fn share(&self, content: ClipboardContent, captured_at: u64) -> usize {
        if !self.is_enabled() {
            return 0;
        }
        let hash = content.content_hash();
        if !self.remember(&hash) {
            return 0;
        }
        let peers = self.node.peers();
        if peers.is_empty() {
            return 0;
        }
        let summary = ContentSummary::of(&content);
        let reps = content.into_representations();
        let bytes = reps.iter().map(|r| r.bytes.len()).sum();

        // Пиры с одинаковыми возможностями получают одно и то же сообщение.
        let mut groups: HashMap<(Vec<ClipboardMime>, bool), Vec<PeerInfo>> = HashMap::new();
        for peer in peers {
            let mut mimes = peer.capabilities.clipboard.mime_types.clone();
            mimes.sort();
            groups.entry((mimes, peer.capabilities.files.enabled)).or_default().push(peer);
        }

        let mut sent = 0;
        for ((mimes, files_enabled), group) in groups {
            let max_bytes = group.iter().map(|p| p.capabilities.clipboard.max_bytes).min().unwrap_or(0);
            let Some(draft) = self.build_for(&reps, &mimes, files_enabled, max_bytes, captured_at) else { continue };
            for peer in group {
                if self.send_draft(&peer.device.id, &draft).await {
                    sent += 1;
                }
            }
        }
        if sent > 0 {
            let _ = self.activity.send(SyncActivity::Sent { content_hash: hash, peers: sent, bytes, summary });
        }
        sent
    }

    async fn send_draft(&self, to: &DeviceId, draft: &ClipboardDraft) -> bool {
        if self.node.send(to, Body::ClipboardUpdate(draft.payload.clone())).await.is_err() {
            return false;
        }
        let Some(parts) = &draft.deferred else { return true };
        let files = parts
            .files
            .iter()
            .map(|f| InMemoryFile {
                name: format!("clipboard-{}", f.mime.as_str().replace('/', ".")),
                mime: f.mime.as_str().into(),
                bytes: f.bytes.clone(),
            })
            .collect();
        let key = (to.clone(), parts.transfer_id.clone());
        self.own_transfers.lock().unwrap().insert(key.clone());
        let result = self
            .transfers
            .send_in_memory(to, parts.transfer_id.clone(), FileTransferPurpose::Clipboard, files)
            .await;
        if let Err(e) = result {
            self.own_transfers.lock().unwrap().remove(&key);
            let _ = self.activity.send(SyncActivity::Skipped { reason: SkipReason::TransferFailed(e.to_string()) });
            return false;
        }
        true
    }

    /// CLIPBOARD_UPDATE из представлений, допустимых для группы пиров.
    fn build_for(
        &self,
        reps: &[Representation],
        mimes: &[ClipboardMime],
        files_enabled: bool,
        max_bytes: u64,
        captured_at: u64,
    ) -> Option<ClipboardDraft> {
        let mut allowed: Vec<Representation> = reps.iter().filter(|r| mimes.contains(&r.mime)).cloned().collect();
        let total: usize = allowed.iter().map(|r| r.bytes.len()).sum();
        if total as u64 > max_bytes {
            let _ = self.activity.send(SyncActivity::Skipped { reason: SkipReason::PeerLimit { bytes: total } });
            allowed.retain(|r| r.mime.is_text());
        }
        if allowed.is_empty() {
            return None;
        }
        let origin = self.node.device().id.clone();
        let draft = build_clipboard_update(allowed.clone(), BuildOptions::new(origin.clone(), captured_at)).ok()?;
        if draft.deferred.is_none() || files_enabled {
            return Some(draft);
        }
        // Пир не принимает FILE_TRANSFER — отправляем то, что влезает inline.
        allowed.retain(|r| r.mime.is_text());
        if allowed.is_empty() {
            return None;
        }
        build_clipboard_update(allowed, BuildOptions::new(origin, captured_at)).ok()
    }

    /// Обрабатывает событие узла. `true`, если событие относилось к буферу.
    pub async fn handle_event(&self, event: &NodeEvent) -> bool {
        let NodeEvent::Message { from, message } = event else { return false };
        let Body::ClipboardUpdate(payload) = &message.body else { return false };
        if !self.is_enabled() {
            return true; // на паузе — молча игнорируем
        }

        // Есть части, передаваемые отдельно, — ждём FILE_TRANSFER.
        let transfer_ids: HashSet<&TransferId> = payload
            .items
            .iter()
            .filter_map(|i| match i {
                ClipboardItem::Transfer { transfer_id, .. } => Some(transfer_id),
                _ => None,
            })
            .collect();
        match transfer_ids.len() {
            0 => {}
            1 => {
                let id = (*transfer_ids.iter().next().unwrap()).clone();
                let mut pending = self.pending.lock().unwrap();
                pending.retain(|_, p| p.since.elapsed() < PENDING_TTL);
                pending.insert((from.clone(), id), PendingUpdate { payload: payload.clone(), since: Instant::now() });
                return true;
            }
            _ => {
                let _ = self.activity.send(SyncActivity::Skipped { reason: SkipReason::MultipleTransfers });
                return true;
            }
        }

        match resolve_clipboard_update(payload, &BTreeMap::new()) {
            Some(reps) => self.apply(from, payload, reps).await,
            None => self.reply_hash_mismatch(from, message).await,
        }
        true
    }

    /// Обрабатывает событие передачи. `true`, если это передача буфера обмена.
    pub async fn handle_transfer_event(&self, event: &TransferEvent) -> bool {
        match event {
            TransferEvent::Offered(offer) if offer.purpose == FileTransferPurpose::Clipboard => {
                let key = (offer.from.clone(), offer.transfer_id.clone());
                let expected = self.is_enabled() && self.pending.lock().unwrap().contains_key(&key);
                if expected {
                    self.own_transfers.lock().unwrap().insert(key);
                    if let Err(e) = self.transfers.accept(&offer.from, &offer.transfer_id, Destination::Memory).await {
                        let _ = self.activity.send(SyncActivity::Skipped { reason: SkipReason::TransferFailed(e.to_string()) });
                    }
                } else {
                    // Передача «для буфера» без предшествующего CLIPBOARD_UPDATE.
                    let _ = self.transfers.reject(&offer.from, &offer.transfer_id, FileRejectReason::Declined).await;
                }
                true
            }
            TransferEvent::ReceivedInMemory { transfer_id, peer, files } => {
                let key = (peer.clone(), transfer_id.clone());
                let Some(pending) = self.pending.lock().unwrap().remove(&key) else { return false };
                match resolve_clipboard_update(&pending.payload, files) {
                    Some(reps) => self.apply(peer, &pending.payload, reps).await,
                    None => {
                        let _ = self.activity.send(SyncActivity::Skipped { reason: SkipReason::HashMismatch });
                    }
                }
                true
            }
            TransferEvent::Started { transfer_id, peer, .. }
            | TransferEvent::Progress { transfer_id, peer, .. }
            | TransferEvent::FileSaved { transfer_id, peer, .. } => {
                self.own_transfers.lock().unwrap().contains(&(peer.clone(), transfer_id.clone()))
            }
            TransferEvent::Completed { transfer_id, peer, .. } => {
                self.own_transfers.lock().unwrap().remove(&(peer.clone(), transfer_id.clone()))
            }
            TransferEvent::Failed { transfer_id, peer, reason, .. } => {
                let key = (peer.clone(), transfer_id.clone());
                self.pending.lock().unwrap().remove(&key);
                let ours = self.own_transfers.lock().unwrap().remove(&key);
                if ours {
                    let _ = self.activity.send(SyncActivity::Skipped { reason: SkipReason::TransferFailed(reason.clone()) });
                }
                ours
            }
            _ => false,
        }
    }

    async fn apply(&self, from: &DeviceId, payload: &ClipboardUpdatePayload, reps: Vec<Representation>) {
        let hash = payload.content_hash.to_string();
        if !self.remember(&hash) {
            return; // уже синхронизировано
        }
        let content = ClipboardContent::from_representations(reps);
        let summary = ContentSummary::of(&content);

        let Some(sink) = self.sink.clone() else {
            let _ = self.activity.send(SyncActivity::Received { content_hash: hash, from: from.clone(), summary });
            return;
        };
        let options = WriteOptions { sensitive: payload.sensitive.unwrap_or(false) };
        match tokio::task::spawn_blocking(move || sink.write(content, options)).await {
            Ok(Ok(())) => {
                let _ = self.activity.send(SyncActivity::Applied { content_hash: hash, from: from.clone(), summary });
            }
            Ok(Err(e)) => {
                let _ = self.activity.send(SyncActivity::Skipped { reason: SkipReason::WriteFailed(e.to_string()) });
            }
            Err(e) => log::warn!("clipboard write task panicked: {e}"),
        }
    }

    async fn reply_hash_mismatch(&self, from: &DeviceId, message: &eco_protocol::Message) {
        log::warn!("CLIPBOARD_UPDATE from {from}: contentHash mismatch");
        let err = ErrorPayload {
            code: ErrorCode::HashMismatch,
            message: "contentHash does not match items".into(),
            fatal: false,
        };
        let _ = self.node.reply(from, &message.id, Body::Error(err)).await;
    }

    /// Запоминает хеш; `false`, если он совпадает с последним.
    fn remember(&self, hash: &str) -> bool {
        let mut last = self.last_hash.lock().unwrap();
        if last.as_deref() == Some(hash) {
            return false;
        }
        *last = Some(hash.to_owned());
        true
    }
}

/// Почему содержимое буфера не отправлено или не применено. Текст для
/// людей формирует приложение на своём языке; `Display` — английский (логи, CLI).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// Содержимое больше лимита пира — ушла только текстовая часть.
    PeerLimit { bytes: usize },
    TransferFailed(String),
    /// После докачки частей contentHash не сошёлся.
    HashMismatch,
    WriteFailed(String),
    /// CLIPBOARD_UPDATE ссылается на несколько передач — не поддерживается.
    MultipleTransfers,
}

impl std::fmt::Display for SkipReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SkipReason::PeerLimit { bytes } => write!(f, "{bytes} bytes exceed the peer's clipboard limit; sent text only"),
            SkipReason::TransferFailed(e) => write!(f, "clipboard transfer failed: {e}"),
            SkipReason::HashMismatch => f.write_str("clipboard content hash mismatch after transfer"),
            SkipReason::WriteFailed(e) => write!(f, "failed to write clipboard: {e}"),
            SkipReason::MultipleTransfers => f.write_str("CLIPBOARD_UPDATE references several transfers; unsupported"),
        }
    }
}

/// Краткое описание содержимого для UI (целиком не раскрываем).
/// `Display` — английский формат для логов и CLI.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContentSummary {
    /// Первые 40 символов текста.
    pub text_preview: Option<String>,
    pub text_truncated: bool,
    /// Ширина, высота, размер PNG в байтах.
    pub image: Option<(u32, u32, usize)>,
    pub html: bool,
}

impl ContentSummary {
    pub fn of(content: &ClipboardContent) -> Self {
        Self {
            text_preview: content.text.as_ref().map(|t| t.chars().take(40).collect()),
            text_truncated: content.text.as_ref().is_some_and(|t| t.chars().count() > 40),
            image: content.image.as_ref().map(|i| (i.width, i.height, i.png.len())),
            html: content.html.is_some(),
        }
    }
}

impl std::fmt::Display for ContentSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut parts = Vec::new();
        if let Some((w, h, bytes)) = self.image {
            parts.push(format!("image {w}x{h} ({} KiB)", bytes / 1024));
        }
        if let Some(text) = &self.text_preview {
            parts.push(format!("text {text:?}{}", if self.text_truncated { "…" } else { "" }));
        }
        if self.html {
            parts.push("html".into());
        }
        f.write_str(&if parts.is_empty() { "empty".into() } else { parts.join(", ") })
    }
}

/// Краткое описание (английское) — для логов/CLI.
pub fn summarize(content: &ClipboardContent) -> String {
    ContentSummary::of(content).to_string()
}
