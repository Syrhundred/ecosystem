//! Ядро приложения на телефоне: узел сети, передачи, синхронизация буфера
//! и состояние UI.
//!
//! Это близнец `apps/desktop/src-tauri/src/core.rs`, и **порядок обработки
//! событий здесь — контракт**: узел → передачи → буфер → UI, а после каждого
//! изменения UI получает снимок целиком. Правите здесь — посмотрите туда (и
//! наоборот). Общий редьюсер вынесем в отдельный крейт, когда форма снимка на
//! обеих платформах перестанет меняться: пока она расходится осмысленно
//! (у телефона нет папки загрузок, трея и «Команд», зато есть состояние
//! «сервис остановлен»).
//!
//! Чего здесь нет по сравнению с десктопом: трея, уведомлений, настроек на
//! диске и локализации. Уведомления — дело Kotlin (он переживает JS-контекст),
//! настройки — SharedPreferences, тексты — `packages/i18n`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use eco_clipboard::{ClipboardContent, ClipboardError, ClipboardSink, WriteOptions};
use eco_net::{Identity, Node, NodeConfig, NodeEvent, TrustStore};
use eco_protocol::filename::sanitize_file_name;
use eco_protocol::messages::now_ms;
use eco_protocol::{DeviceId, FileTransferPurpose, TransferId};
use eco_sync::{ClipboardSync, ContentSummary, SyncActivity};
use eco_transfer::{
    Destination, IncomingOffer, TransferConfig, TransferDirection, TransferEvent, TransferManager,
};

use crate::dto::*;
use crate::sink::{EventKind, EventSink, SinkThread};

/// Картинки крупнее не уезжают в снимок как base64: снимок отправляется в UI
/// целиком на каждое изменение, и мегабайты в каждом из них телефон не
/// переживёт. Превью крупных картинок появится вместе с файловым кэшем.
pub const MAX_PREVIEW_BYTES: usize = 128 * 1024;

const MAX_CLIPBOARD_ENTRIES: usize = 15;
const MAX_FINISHED_TRANSFERS: usize = 20;

/// Всё, чего ядро не может узнать само: у Android нет ни hostname
/// (`default_device_name()` вернул бы «localhost»), ни путей — их знает
/// только `Context`.
#[derive(Debug, Clone)]
pub struct CoreConfig {
    /// `context.filesDir`: identity.json и trusted-devices.json.
    pub data_dir: PathBuf,
    /// Куда складывать принятые файлы.
    pub download_dir: PathBuf,
    pub device_name: String,
    pub model: Option<String>,
    pub app_version: String,
    /// 47001, как у десктопа; 0 — любой свободный.
    pub port: u16,
    /// Публиковать себя и искать других через mDNS.
    pub discovery: bool,
    pub clipboard_enabled: bool,
    /// Автоматически принимать спаривание и файлы — только для сквозных
    /// тестов (замена `ECO_DEV_AUTO_ACCEPT`: переменные окружения на Android
    /// задать неоткуда).
    pub auto_accept: bool,
}

impl CoreConfig {
    pub fn new(data_dir: PathBuf, download_dir: PathBuf, device_name: impl Into<String>) -> Self {
        Self {
            data_dir,
            download_dir,
            device_name: device_name.into(),
            model: None,
            app_version: env!("CARGO_PKG_VERSION").into(),
            port: 47001,
            discovery: true,
            clipboard_enabled: true,
            auto_accept: false,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("failed to start: {0}")]
    Start(String),
    #[error("{0}")]
    BadArgument(String),
}

/// Состояние, которое ядро держит само (узел и передачи о нём не знают).
#[derive(Default)]
pub(crate) struct UiState {
    pairings: Vec<PairingDto>,
    offers: Vec<(IncomingOffer, OfferDto)>,
    transfers: Vec<TransferDto>,
    clipboard: Vec<ClipboardEntryDto>,
    connecting: HashSet<DeviceId>,
    errors: HashMap<DeviceId, String>,
    /// Содержимое, только что записанное в системный буфер. Приёмник знает
    /// *что* пришло, но не знает *от кого*, а `SyncActivity::Applied` —
    /// наоборот; оба события происходят в одной итерации цикла, поэтому
    /// содержимое кладётся сюда и забирается в `on_activity`.
    applied: Option<ClipboardContent>,
    seq: u64,
}

pub struct Core {
    node: Node,
    transfers: TransferManager,
    sync: ClipboardSync,
    ui: Arc<Mutex<UiState>>,
    out: SinkThread,
    download_dir: PathBuf,
    auto_accept: bool,
    running: AtomicBool,
}

impl Core {
    pub async fn start(
        config: CoreConfig,
        events: Box<dyn EventSink>,
        clipboard: Option<Box<dyn ClipboardSink>>,
    ) -> Result<Arc<Self>, CoreError> {
        let err = |e: &dyn std::fmt::Display| CoreError::Start(e.to_string());

        std::fs::create_dir_all(&config.data_dir).map_err(|e| err(&e))?;
        let identity =
            Identity::load_or_create(&config.data_dir.join("identity.json")).map_err(|e| err(&e))?;
        let trust = Arc::new(
            TrustStore::open(config.data_dir.join("trusted-devices.json")).map_err(|e| err(&e))?,
        );

        let make_config = |port: u16| {
            let mut c = NodeConfig::new(identity.clone(), config.device_name.clone());
            c.model = config.model.clone();
            c.app_version = config.app_version.clone();
            c.trust = trust.clone();
            c.listen_addr = std::net::SocketAddr::from(([0, 0, 0, 0], port));
            c.discovery = config.discovery;
            c.auto_connect = config.discovery;
            c
        };

        // Постоянный порт нужен, чтобы нас находили по запомненному адресу.
        // Занят — берём любой свободный, как это делает десктоп.
        let (node, node_events) = match Node::start(make_config(config.port)).await {
            Ok(started) => started,
            Err(e) if config.port != 0 => {
                log::warn!("port {} unavailable ({e}); using a random port", config.port);
                Node::start(make_config(0)).await.map_err(|e| err(&e))?
            }
            Err(e) => return Err(err(&e)),
        };

        let (transfers, transfer_events) =
            TransferManager::new(node.clone(), TransferConfig::default());

        let ui: Arc<Mutex<UiState>> = Arc::default();
        // Приёмник заворачиваем в свой: так лента буфера видит содержимое,
        // даже если системная запись потом не удалась.
        let sink: Arc<dyn ClipboardSink> =
            Arc::new(RecordingSink { inner: clipboard, ui: ui.clone() });
        let (sync, activity) = ClipboardSync::start_with(node.clone(), transfers.clone(), Some(sink));
        sync.set_enabled(config.clipboard_enabled);

        let core = Arc::new(Self {
            node,
            transfers,
            sync,
            ui,
            out: SinkThread::spawn(events),
            download_dir: config.download_dir,
            auto_accept: config.auto_accept,
            running: AtomicBool::new(true),
        });
        tokio::spawn(core.clone().event_loop(node_events, transfer_events, activity));
        core.emit_state();
        Ok(core)
    }

    // ─── цикл событий ───────────────────────────────────────────────────────

    async fn event_loop(
        self: Arc<Self>,
        mut node_events: tokio::sync::mpsc::Receiver<NodeEvent>,
        mut transfer_events: tokio::sync::mpsc::UnboundedReceiver<TransferEvent>,
        mut activity: tokio::sync::mpsc::UnboundedReceiver<SyncActivity>,
    ) {
        loop {
            tokio::select! {
                Some(event) = node_events.recv() => {
                    // Порядок важен: передачи → буфер → UI.
                    let Some(event) = self.transfers.handle_event(event).await else { continue };
                    if self.sync.handle_event(&event).await {
                        continue;
                    }
                    self.on_node_event(event).await;
                }
                Some(event) = transfer_events.recv() => {
                    if self.sync.handle_transfer_event(&event).await {
                        continue; // передача содержимого буфера — не «файлы»
                    }
                    self.on_transfer_event(event).await;
                }
                Some(a) = activity.recv() => self.on_activity(a),
                else => break,
            }
            self.emit_state();
        }
    }

    async fn on_node_event(&self, event: NodeEvent) {
        match event {
            NodeEvent::PairingRequested(req) => {
                let name = req.device.as_ref().map(|d| d.name.clone()).or(req.name_hint.clone());
                let dto = PairingDto {
                    id: req.id,
                    code: req.code.clone(),
                    name: name.clone(),
                    address: req.addr.to_string(),
                    platform: req.device.as_ref().map(|d| d.platform.as_str().to_owned()),
                    inbound: req.direction == eco_net::Direction::Inbound,
                };
                self.ui.lock().unwrap().pairings.push(dto);
                self.attention(format!(
                    "{}: {}",
                    name.unwrap_or_else(|| req.addr.to_string()),
                    req.code
                ));
                if self.auto_accept {
                    self.node.respond_pairing(req.id, true);
                }
            }
            NodeEvent::PairingCancelled { id } => {
                self.ui.lock().unwrap().pairings.retain(|p| p.id != id)
            }
            NodeEvent::PeerConnected(p) => {
                let mut ui = self.ui.lock().unwrap();
                ui.connecting.remove(&p.device.id);
                ui.errors.remove(&p.device.id);
            }
            NodeEvent::Message { message, .. } => {
                if let eco_protocol::Body::Error(e) = message.body {
                    log::warn!("peer error: {:?} {}", e.code, e.message);
                }
            }
            // Остальное (discovery, disconnect) отражается в снимке автоматически.
            _ => {}
        }
    }

    async fn on_transfer_event(&self, event: TransferEvent) {
        match event {
            TransferEvent::Offered(offer) => {
                let from_name = self.peer_name(&offer.from);
                let dto = OfferDto {
                    transfer_id: offer.transfer_id.to_string(),
                    from_id: offer.from.to_string(),
                    from_name: from_name.clone(),
                    files: offer
                        .files
                        .iter()
                        .map(|f| FileDto { name: sanitize_file_name(&f.name), size: f.size })
                        .collect(),
                    total_size: offer.total_size,
                };
                let files = offer.files.len();
                let id = offer.transfer_id.to_string();
                self.ui.lock().unwrap().offers.push((offer, dto));
                self.attention(format!("{from_name}: {files} file(s)"));
                if self.auto_accept {
                    let _ = self.accept_offer(&id).await;
                }
            }
            TransferEvent::Started { transfer_id, peer, direction, total, resumed_bytes } => {
                let mut ui = self.ui.lock().unwrap();
                let id = transfer_id.to_string();
                if let Some(t) = ui.transfers.iter_mut().find(|t| t.id == id) {
                    t.state = TransferState::Active;
                    t.total = total;
                    t.done = resumed_bytes;
                } else {
                    // Входящая: имена файлов берём из предложения.
                    let files = ui
                        .offers
                        .iter()
                        .position(|(o, _)| o.transfer_id == transfer_id)
                        .map(|i| {
                            ui.offers.remove(i).1.files.into_iter().map(|f| f.name).collect()
                        })
                        .unwrap_or_default();
                    let peer_name = self.peer_name(&peer);
                    ui.transfers.insert(
                        0,
                        TransferDto {
                            id,
                            peer_id: peer.to_string(),
                            peer_name,
                            direction: match direction {
                                TransferDirection::Send => Direction::Send,
                                TransferDirection::Receive => Direction::Receive,
                            },
                            state: TransferState::Active,
                            files,
                            total,
                            done: resumed_bytes,
                            saved: Vec::new(),
                            error: None,
                            started_at: now_ms(),
                            finished_at: None,
                        },
                    );
                }
            }
            TransferEvent::Progress { transfer_id, done, total, .. } => {
                let id = transfer_id.to_string();
                if let Some(t) = self.ui.lock().unwrap().transfers.iter_mut().find(|t| t.id == id) {
                    t.done = done;
                    t.total = total;
                }
            }
            TransferEvent::FileSaved { transfer_id, path, .. } => {
                let id = transfer_id.to_string();
                let mut ui = self.ui.lock().unwrap();
                if let Some(t) = ui.transfers.iter_mut().find(|t| t.id == id) {
                    t.saved.push(SavedFileDto {
                        name: path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        uri: path.to_string_lossy().into_owned(),
                    });
                }
            }
            TransferEvent::Completed { transfer_id, .. } => {
                let id = transfer_id.to_string();
                {
                    let mut ui = self.ui.lock().unwrap();
                    if let Some(t) = ui.transfers.iter_mut().find(|t| t.id == id) {
                        t.state = TransferState::Done;
                        t.done = t.total;
                        t.finished_at = Some(now_ms());
                    }
                }
                self.trim_transfers();
            }
            TransferEvent::Failed { transfer_id, reason, .. } => {
                let id = transfer_id.to_string();
                let mut ui = self.ui.lock().unwrap();
                ui.offers.retain(|(o, _)| o.transfer_id != transfer_id);
                if let Some(t) = ui.transfers.iter_mut().find(|t| t.id == id) {
                    t.state = TransferState::Failed;
                    t.error = Some(reason);
                    t.finished_at = Some(now_ms());
                }
            }
            TransferEvent::ReceivedInMemory { .. } => {}
        }
    }

    fn on_activity(&self, activity: SyncActivity) {
        match activity {
            // Отправленное кладём в ленту в `share`: там есть содержимое.
            SyncActivity::Sent { .. } => {}
            SyncActivity::Applied { from, summary, .. }
            | SyncActivity::Received { from, summary, .. } => {
                let peer = self.peer_name(&from);
                let mut ui = self.ui.lock().unwrap();
                // Содержимое положил приёмник в этой же итерации цикла;
                // если приёмника нет, показываем хотя бы превью из сводки.
                let entry = match ui.applied.take() {
                    Some(content) => {
                        entry_from_content(&content, ClipboardDirection::Received, Some(peer))
                    }
                    None => ClipboardEntryDto {
                        id: 0,
                        at: now_ms(),
                        direction: ClipboardDirection::Received,
                        peer_name: Some(peer),
                        text: summary.text_preview.clone(),
                        image_base64: None,
                    },
                };
                push_entry(&mut ui, entry);
            }
            SyncActivity::Skipped { reason } => {
                log::info!("clipboard skipped: {reason:?}");
                self.toast(EventKind::Error, format!("{reason:?}"));
            }
        }
    }

    // ─── действия ───────────────────────────────────────────────────────────

    pub fn respond_pairing(&self, id: u64, accept: bool) -> bool {
        self.ui.lock().unwrap().pairings.retain(|p| p.id != id);
        let ok = self.node.respond_pairing(id, accept);
        self.emit_state();
        ok
    }

    /// Подключение к найденному через mDNS устройству (со спариванием, если новое).
    pub fn pair_device(self: &Arc<Self>, device_id: &str) -> Result<(), CoreError> {
        let id: DeviceId = device_id.parse().map_err(CoreError::BadArgument)?;
        let addrs = self
            .node
            .discovered()
            .into_iter()
            .find(|p| p.device_id == id)
            .map(|p| p.addrs)
            .ok_or_else(|| CoreError::BadArgument("device is not visible on the network".into()))?;
        self.connect_in_background(Some(id), addrs);
        Ok(())
    }

    pub fn connect_address(self: &Arc<Self>, address: &str) -> Result<(), CoreError> {
        let addr = address
            .trim()
            .parse()
            .map_err(|_| CoreError::BadArgument(format!("bad address: {address}")))?;
        self.connect_in_background(None, vec![addr]);
        Ok(())
    }

    fn connect_in_background(self: &Arc<Self>, id: Option<DeviceId>, addrs: Vec<std::net::SocketAddr>) {
        if let Some(id) = &id {
            self.ui.lock().unwrap().connecting.insert(id.clone());
        }
        self.emit_state();
        let core = self.clone();
        tokio::spawn(async move {
            let mut last_err = "no addresses".to_owned();
            let mut ok = false;
            for addr in addrs {
                match core.node.connect(addr).await {
                    Ok(_) => {
                        ok = true;
                        break;
                    }
                    Err(e) => last_err = e.to_string(),
                }
            }
            {
                let mut ui = core.ui.lock().unwrap();
                if let Some(id) = &id {
                    ui.connecting.remove(id);
                    if ok {
                        ui.errors.remove(id);
                    } else {
                        ui.errors.insert(id.clone(), last_err.clone());
                    }
                }
            }
            if !ok {
                core.toast(EventKind::Error, last_err);
            }
            core.emit_state();
        });
    }

    pub async fn unpair(&self, device_id: &str) -> Result<(), CoreError> {
        let id: DeviceId = device_id.parse().map_err(CoreError::BadArgument)?;
        self.node.unpair(&id).await.map_err(|e| CoreError::BadArgument(e.to_string()))?;
        self.emit_state();
        Ok(())
    }

    pub async fn disconnect(&self, device_id: &str) -> Result<(), CoreError> {
        let id: DeviceId = device_id.parse().map_err(CoreError::BadArgument)?;
        self.node.disconnect(&id).await.map_err(|e| CoreError::BadArgument(e.to_string()))?;
        self.emit_state();
        Ok(())
    }

    /// Файлы к отправке — уже скопированные в кэш реальные пути: `content://`
    /// разрешает Kotlin, `eco-transfer` умеет только файлы на диске.
    pub async fn send_files(&self, device_id: &str, paths: Vec<PathBuf>) -> Result<(), CoreError> {
        let id: DeviceId = device_id.parse().map_err(CoreError::BadArgument)?;
        let paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
        if paths.is_empty() {
            return Err(CoreError::BadArgument("nothing to send".into()));
        }
        let transfer_id = self
            .transfers
            .send_files(&id, &paths)
            .await
            .map_err(|e| CoreError::BadArgument(e.to_string()))?;
        let files = paths
            .iter()
            .filter_map(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .collect();
        let total = paths.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum();
        {
            let mut ui = self.ui.lock().unwrap();
            // Started мог прийти раньше, чем мы сюда добрались, — не дублируем.
            if !ui.transfers.iter().any(|t| t.id == transfer_id.to_string()) {
                let peer_name = self.peer_name(&id);
                ui.transfers.insert(
                    0,
                    TransferDto {
                        id: transfer_id.to_string(),
                        peer_id: id.to_string(),
                        peer_name,
                        direction: Direction::Send,
                        state: TransferState::Waiting,
                        files,
                        total,
                        done: 0,
                        saved: Vec::new(),
                        error: None,
                        started_at: now_ms(),
                        finished_at: None,
                    },
                );
            }
        }
        self.emit_state();
        Ok(())
    }

    pub async fn accept_offer(&self, transfer_id: &str) -> Result<(), CoreError> {
        let offer = self.find_offer(transfer_id)?;
        self.transfers
            .accept(&offer.from, &offer.transfer_id, Destination::Directory(self.download_dir.clone()))
            .await
            .map_err(|e| CoreError::BadArgument(e.to_string()))
    }

    pub async fn reject_offer(&self, transfer_id: &str) -> Result<(), CoreError> {
        let offer = self.find_offer(transfer_id)?;
        self.ui.lock().unwrap().offers.retain(|(o, _)| o.transfer_id != offer.transfer_id);
        let result = self
            .transfers
            .reject(&offer.from, &offer.transfer_id, eco_protocol::FileRejectReason::Declined)
            .await
            .map_err(|e| CoreError::BadArgument(e.to_string()));
        self.emit_state();
        result
    }

    pub async fn cancel_transfer(&self, transfer_id: &str) -> Result<(), CoreError> {
        let (peer, id) = {
            let ui = self.ui.lock().unwrap();
            let t = ui
                .transfers
                .iter()
                .find(|t| t.id == transfer_id)
                .ok_or_else(|| CoreError::BadArgument("transfer is gone".into()))?;
            (
                t.peer_id.parse::<DeviceId>().map_err(CoreError::BadArgument)?,
                t.id.parse::<TransferId>().map_err(CoreError::BadArgument)?,
            )
        };
        self.transfers.cancel(&peer, &id).await.map_err(|e| CoreError::BadArgument(e.to_string()))
    }

    pub fn clear_finished(&self) {
        self.ui
            .lock()
            .unwrap()
            .transfers
            .retain(|t| matches!(t.state, TransferState::Waiting | TransferState::Active));
        self.emit_state();
    }

    /// Локальная копия на телефоне → всем подключённым. Читать буфер в фоне
    /// Android не даёт, поэтому вызывает это UI, пока он на экране.
    pub async fn share_clipboard(&self, content: ClipboardContent) -> usize {
        let peers = self.sync.share(content.clone(), now_ms()).await;
        if peers > 0 {
            let entry = entry_from_content(&content, ClipboardDirection::Sent, None);
            push_entry(&mut self.ui.lock().unwrap(), entry);
        }
        self.emit_state();
        peers
    }

    /// Пауза синхронизации в обе стороны (переключатель «Автокопирование»).
    pub fn set_auto_copy(&self, enabled: bool) {
        self.sync.set_enabled(enabled);
        self.emit_state();
    }

    /// Идемпотентно: снимает анонс mDNS, закрывает сессии, гасит узел.
    pub async fn shutdown(&self) {
        if !self.running.swap(false, Ordering::SeqCst) {
            return;
        }
        self.node.shutdown().await;
        self.emit_state();
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    // ─── снимок ─────────────────────────────────────────────────────────────

    pub fn snapshot(&self) -> Snapshot {
        let ui = self.ui.lock().unwrap();
        Snapshot {
            device: LocalDevice {
                id: self.node.device().id.to_string(),
                name: self.node.device().name.clone(),
                fingerprint: self.node.fingerprint(),
                platform: self.node.device().platform.as_str().into(),
                listen_addr: self.node.local_addr().to_string(),
                running: self.is_running(),
            },
            peers: self.peers(&ui),
            pairing: ui.pairings.first().cloned(),
            offers: ui.offers.iter().map(|(_, d)| d.clone()).collect(),
            transfers: ui.transfers.clone(),
            clipboard: ui.clipboard.clone(),
            auto_copy: self.sync.is_enabled(),
        }
    }

    pub fn snapshot_json(&self) -> String {
        serde_json::to_string(&self.snapshot()).expect("snapshot is serializable")
    }

    fn emit_state(&self) {
        self.out.state(self.snapshot_json());
    }

    /// Асинхронное действие провалилось — показываем это пользователю.
    /// Действия с телефона запускаются «выстрелил и забыл», поэтому иначе об
    /// ошибке никто не узнает.
    pub(crate) fn report(&self, result: Result<(), CoreError>) {
        if let Err(e) = result {
            log::warn!("action failed: {e}");
            self.toast(EventKind::Error, e.to_string());
            self.emit_state();
        }
    }

    fn toast(&self, kind: EventKind, message: String) {
        self.out.event(kind, serde_json::json!({ "message": message }).to_string());
    }

    /// Требуется решение пользователя: Kotlin поднимает экран или показывает
    /// уведомление с кнопками — приложение может быть свёрнуто.
    fn attention(&self, message: String) {
        self.toast(EventKind::Attention, message);
    }

    /// Все известные устройства: подключённые, видимые в сети и спаренные.
    fn peers(&self, ui: &UiState) -> Vec<PeerDto> {
        let mut out: HashMap<DeviceId, PeerDto> = HashMap::new();
        for p in self.node.peers() {
            out.insert(
                p.device.id.clone(),
                PeerDto {
                    id: p.device.id.to_string(),
                    name: p.device.name.clone(),
                    platform: Some(p.device.platform.as_str().into()),
                    status: PeerStatus::Connected,
                    address: Some(p.addr.to_string()),
                    error: None,
                    error_code: None,
                    paired: true,
                },
            );
        }
        for d in self.node.discovered() {
            if out.contains_key(&d.device_id) {
                continue;
            }
            let paired = self.node.trust().has_fingerprint(&d.fingerprint);
            let connecting = ui.connecting.contains(&d.device_id);
            out.insert(
                d.device_id.clone(),
                PeerDto {
                    id: d.device_id.to_string(),
                    name: d.name.clone(),
                    platform: d.platform.map(|p| p.as_str().to_owned()),
                    status: match (connecting, paired) {
                        (true, _) => PeerStatus::Connecting,
                        (false, true) => PeerStatus::Online,
                        (false, false) => PeerStatus::Discovered,
                    },
                    address: d.addrs.first().map(|a| a.to_string()),
                    error: ui.errors.get(&d.device_id).cloned(),
                    error_code: None,
                    paired,
                },
            );
        }
        for t in self.node.trust().list() {
            out.entry(t.device_id.clone()).or_insert_with(|| PeerDto {
                id: t.device_id.to_string(),
                name: t.name.clone(),
                platform: Some(t.platform.as_str().into()),
                status: if ui.connecting.contains(&t.device_id) {
                    PeerStatus::Connecting
                } else {
                    PeerStatus::Offline
                },
                address: None,
                error: ui.errors.get(&t.device_id).cloned(),
                error_code: None,
                paired: true,
            });
        }
        let mut peers: Vec<_> = out.into_values().collect();
        peers.sort_by(|a, b| {
            a.status.cmp(&b.status).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        peers
    }

    fn peer_name(&self, id: &DeviceId) -> String {
        self.node
            .peers()
            .into_iter()
            .find(|p| &p.device.id == id)
            .map(|p| p.device.name)
            .or_else(|| self.node.trust().find_by_id(id).map(|d| d.name))
            .unwrap_or_else(|| id.as_str()[..8].to_owned())
    }

    fn find_offer(&self, transfer_id: &str) -> Result<IncomingOffer, CoreError> {
        self.ui
            .lock()
            .unwrap()
            .offers
            .iter()
            .find(|(o, _)| {
                o.transfer_id.as_str() == transfer_id && o.purpose == FileTransferPurpose::File
            })
            .map(|(o, _)| o.clone())
            .ok_or_else(|| CoreError::BadArgument("offer is gone".into()))
    }

    fn trim_transfers(&self) {
        let mut ui = self.ui.lock().unwrap();
        let mut finished = 0;
        ui.transfers.retain(|t| {
            if matches!(t.state, TransferState::Done | TransferState::Failed) {
                finished += 1;
                finished <= MAX_FINISHED_TRANSFERS
            } else {
                true
            }
        });
    }
}

/// Приёмник, который попутно кладёт пришедшее в ленту буфера.
///
/// Запись в ленту происходит **до** системной записи: пользователь должен
/// увидеть, что пришло, даже если системный буфер отказал.
struct RecordingSink {
    inner: Option<Box<dyn ClipboardSink>>,
    ui: Arc<Mutex<UiState>>,
}

impl ClipboardSink for RecordingSink {
    fn write(
        &self,
        content: ClipboardContent,
        options: WriteOptions,
    ) -> Result<(), ClipboardError> {
        self.ui.lock().unwrap().applied = Some(content.clone());
        match &self.inner {
            Some(sink) => sink.write(content, options),
            // Ядро без системного буфера (тесты, режим «только сеть»):
            // содержимое всё равно видно в ленте.
            None => Ok(()),
        }
    }
}

fn entry_from_content(
    content: &ClipboardContent,
    direction: ClipboardDirection,
    peer_name: Option<String>,
) -> ClipboardEntryDto {
    let image_base64 = content
        .image
        .as_ref()
        .filter(|img| img.png.len() <= MAX_PREVIEW_BYTES)
        .map(|img| B64.encode(&img.png));
    ClipboardEntryDto {
        id: 0, // проставит push_entry
        at: now_ms(),
        direction,
        peer_name,
        text: content.text.clone(),
        image_base64,
    }
}

fn push_entry(ui: &mut UiState, mut entry: ClipboardEntryDto) {
    ui.seq += 1;
    entry.id = ui.seq;
    ui.clipboard.insert(0, entry);
    ui.clipboard.truncate(MAX_CLIPBOARD_ENTRIES);
}

/// Сводка содержимого — для логов и как запасной текст ленты.
#[allow(dead_code)]
fn summary_text(summary: &ContentSummary) -> String {
    match (&summary.text_preview, summary.image) {
        (Some(text), _) => text.clone(),
        (None, Some((w, h, _))) => format!("{w}×{h}"),
        (None, None) => String::new(),
    }
}
