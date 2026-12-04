//! Ядро приложения: узел сети, передачи, синхронизация буфера и состояние UI.
//!
//! Один цикл событий обрабатывает всё (узел → передачи → буфер → UI) и после
//! каждого изменения шлёт в WebView снимок состояния. UI ничего не хранит сам,
//! поэтому окно можно закрыть и открыть снова — оно просто получит свежий снимок.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use eco_clipboard::{ClipboardWatcher, WatcherConfig};
use eco_net::{Identity, Node, NodeConfig, NodeEvent, TrustStore};
use eco_protocol::filename::sanitize_file_name;
use eco_protocol::messages::now_ms;
use eco_protocol::{DeviceId, FileTransferPurpose, TransferId};
use eco_sync::shortcuts::{generate_token, ClipboardAccess, ShortcutsEvent, ShortcutsServer};
use eco_sync::{ClipboardSync, SyncActivity};
use eco_transfer::{
    Destination, IncomingOffer, TransferConfig, TransferDirection, TransferEvent, TransferManager,
};
use tauri::{AppHandle, Emitter, Manager};

use crate::tray::TrayItems;
use tauri_plugin_notification::NotificationExt;

use crate::dto::*;
use crate::i18n::{summary as summary_text, Lang, Msg};
use crate::settings::Settings;

/// Порт по умолчанию для входящих соединений.
const DEFAULT_PORT: u16 = 47001;
/// Порт HTTP-интерфейса для «Команд» iOS.
const SHORTCUTS_PORT: u16 = 47002;
const MAX_ACTIVITY: usize = 30;
const MAX_FINISHED_TRANSFERS: usize = 30;

#[derive(Default)]
struct UiState {
    pairings: Vec<PairingDto>,
    offers: Vec<(IncomingOffer, OfferDto)>,
    transfers: Vec<TransferDto>,
    activity: VecDeque<ActivityDto>,
    /// Файлы, сохранённые приложением: только их UI может «показать в папке».
    saved_files: HashSet<PathBuf>,
    connecting: HashSet<DeviceId>,
}

pub struct Core {
    pub app: AppHandle,
    pub node: Node,
    pub transfers: TransferManager,
    pub sync: ClipboardSync,
    clipboard_available: bool,
    /// Тот же watcher, что внутри ClipboardSync, — для «Команд» iOS.
    watcher: Option<Arc<ClipboardWatcher>>,
    shortcuts: tokio::sync::Mutex<Option<ShortcutsServer>>,
    shortcuts_error: Mutex<Option<String>>,
    shortcuts_port: Mutex<Option<u16>>,
    shortcuts_events: tokio::sync::mpsc::UnboundedSender<ShortcutsEvent>,
    settings: Mutex<Settings>,
    settings_path: PathBuf,
    startup_device_name: String,
    ui: Mutex<UiState>,
    activity_seq: AtomicU64,
    /// Пункты меню трея: галочка буфера и тексты (при смене языка).
    pub tray: Mutex<Option<TrayItems>>,
}

impl Core {
    pub async fn start(app: &AppHandle) -> Result<Arc<Core>, Box<dyn std::error::Error>> {
        let data_dir = app.path().app_data_dir()?;
        let default_downloads = app
            .path()
            .download_dir()
            .unwrap_or_else(|_| data_dir.join("downloads"))
            .join("Ecosystem");
        let settings_path = data_dir.join("settings.json");
        let settings = Settings::load(&settings_path, default_downloads);

        let identity = Identity::load_or_create(&data_dir.join("identity.json"))?;
        let trust = Arc::new(TrustStore::open(data_dir.join("trusted-devices.json"))?);
        let make_config = |port: u16| {
            let mut config = NodeConfig::new(identity.clone(), settings.device_name.clone());
            config.trust = trust.clone();
            config.app_version = app.package_info().version.to_string();
            config.listen_addr = std::net::SocketAddr::from(([0, 0, 0, 0], port));
            config
        };
        // Постоянный порт: телефон (без mDNS) переподключается по запомненному
        // адресу и после перезапуска компьютера. Занят — берём любой свободный.
        let (node, node_events) = match Node::start(make_config(DEFAULT_PORT)).await {
            Ok(started) => started,
            Err(e) => {
                log::warn!("port {DEFAULT_PORT} unavailable ({e}); using a random port");
                Node::start(make_config(0)).await?
            }
        };
        let (transfers, transfer_events) = TransferManager::new(node.clone(), TransferConfig::default());

        // Без буфера обмена приложение всё равно полезно (файлы), поэтому не падаем.
        let clipboard = match ClipboardWatcher::spawn(WatcherConfig::default()) {
            Ok((watcher, changes)) => Some((Arc::new(watcher), changes)),
            Err(e) => {
                log::error!("clipboard unavailable: {e}");
                None
            }
        };
        let clipboard_available = clipboard.is_some();
        let watcher = clipboard.as_ref().map(|(w, _)| w.clone());
        let (sync, activity) = ClipboardSync::start(node.clone(), transfers.clone(), clipboard);
        sync.set_enabled(settings.clipboard_enabled);

        let (shortcuts_tx, shortcuts_rx) = tokio::sync::mpsc::unbounded_channel();
        let shortcuts_on = settings.shortcuts_enabled;
        let core = Arc::new(Core {
            app: app.clone(),
            node,
            transfers,
            sync,
            clipboard_available,
            watcher,
            shortcuts: tokio::sync::Mutex::new(None),
            shortcuts_error: Mutex::new(None),
            shortcuts_port: Mutex::new(None),
            shortcuts_events: shortcuts_tx,
            startup_device_name: settings.device_name.clone(),
            settings: Mutex::new(settings),
            settings_path,
            ui: Mutex::default(),
            activity_seq: AtomicU64::new(0),
            tray: Mutex::new(None),
        });
        if shortcuts_on {
            core.start_shortcuts().await;
        }
        tokio::spawn(core.clone().event_loop(node_events, transfer_events, activity, shortcuts_rx));
        Ok(core)
    }

    // ─── цикл событий ───────────────────────────────────────────────────────

    async fn event_loop(
        self: Arc<Self>,
        mut node_events: tokio::sync::mpsc::Receiver<NodeEvent>,
        mut transfer_events: tokio::sync::mpsc::UnboundedReceiver<TransferEvent>,
        mut activity: tokio::sync::mpsc::UnboundedReceiver<SyncActivity>,
        mut shortcuts_events: tokio::sync::mpsc::UnboundedReceiver<ShortcutsEvent>,
    ) {
        loop {
            tokio::select! {
                Some(event) = node_events.recv() => {
                    // Порядок важен: передачи → буфер → UI.
                    let Some(event) = self.transfers.handle_event(event).await else { continue };
                    if self.sync.handle_event(&event).await {
                        continue;
                    }
                    self.on_node_event(event);
                }
                Some(event) = transfer_events.recv() => {
                    if self.sync.handle_transfer_event(&event).await {
                        continue; // передача содержимого буфера — не «файлы»
                    }
                    self.on_transfer_event(event).await;
                }
                Some(a) = activity.recv() => self.on_activity(a),
                Some(e) = shortcuts_events.recv() => self.on_shortcuts_event(e),
                else => break,
            }
            self.emit_state();
        }
    }

    fn on_node_event(&self, event: NodeEvent) {
        match event {
            NodeEvent::PairingRequested(req) => {
                let name = req.device.as_ref().map(|d| d.name.clone()).or(req.name_hint.clone());
                let dto = PairingDto {
                    id: req.id,
                    code: req.code.clone(),
                    device_name: name.clone(),
                    platform: req.device.as_ref().map(|d| d.platform.as_str().to_owned()),
                    address: req.addr.to_string(),
                    inbound: req.direction == eco_net::Direction::Inbound,
                };
                self.ui.lock().unwrap().pairings.push(dto);
                let lang = self.lang();
                let who = name.unwrap_or_else(|| req.addr.to_string());
                self.attention(
                    &Msg::PairingTitle.text(lang),
                    &Msg::PairingBody { name: &who, code: &req.code }.text(lang),
                );
                if dev_auto_accept() {
                    self.node.respond_pairing(req.id, true);
                }
            }
            NodeEvent::PairedByToken { device } => {
                // Спрашивать уже нечего — сообщаем постфактум.
                let lang = self.lang();
                self.notify(
                    &Msg::PairedByTokenTitle.text(lang),
                    &Msg::PairedByTokenBody { name: &device.name }.text(lang),
                );
                self.emit_state();
            }
            NodeEvent::PairingCancelled { id } => self.ui.lock().unwrap().pairings.retain(|p| p.id != id),
            NodeEvent::PeerConnected(p) => {
                self.ui.lock().unwrap().connecting.remove(&p.device.id);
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
                    files: offer.files.iter().map(|f| FileDto { name: sanitize_file_name(&f.name), size: f.size }).collect(),
                    total_size: offer.total_size,
                    received_at: now_ms(),
                };
                let files = offer.files.len();
                let id = offer.transfer_id.to_string();
                self.ui.lock().unwrap().offers.push((offer, dto));
                let lang = self.lang();
                self.attention(&Msg::OfferTitle.text(lang), &Msg::OfferBody { name: &from_name, files }.text(lang));
                if dev_auto_accept() {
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
                    t.resumed = resumed_bytes;
                } else {
                    // Входящая: файлы берём из предложения.
                    let files = ui
                        .offers
                        .iter()
                        .position(|(o, _)| o.transfer_id == transfer_id)
                        .map(|i| ui.offers.remove(i).1.files.into_iter().map(|f| f.name).collect())
                        .unwrap_or_default();
                    let peer_name = self.peer_name(&peer);
                    ui.transfers.insert(0, TransferDto {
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
                        resumed: resumed_bytes,
                        saved: Vec::new(),
                        error: None,
                        started_at: now_ms(),
                        finished_at: None,
                    });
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
                let mut ui = self.ui.lock().unwrap();
                ui.saved_files.insert(path.clone());
                let id = transfer_id.to_string();
                if let Some(t) = ui.transfers.iter_mut().find(|t| t.id == id) {
                    t.saved.push(path.to_string_lossy().into_owned());
                }
            }
            TransferEvent::Completed { transfer_id, direction, .. } => {
                let id = transfer_id.to_string();
                let summary = {
                    let mut ui = self.ui.lock().unwrap();
                    let t = ui.transfers.iter_mut().find(|t| t.id == id);
                    t.map(|t| {
                        t.state = TransferState::Done;
                        t.done = t.total;
                        t.finished_at = Some(now_ms());
                        (t.files.len(), t.peer_name.clone())
                    })
                };
                if let (Some((files, peer)), TransferDirection::Receive) = (summary, direction) {
                    let lang = self.lang();
                    self.notify(&Msg::ReceivedTitle.text(lang), &Msg::ReceivedBody { peer: &peer, files }.text(lang));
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

    fn on_shortcuts_event(&self, event: ShortcutsEvent) {
        let lang = self.lang();
        let who = Msg::ShortcutsPeer.text(lang);
        let (kind, peer, summary) = match event {
            ShortcutsEvent::Pulled { summary, .. } => {
                (ActivityKind::Sent, None, format!("{} → {who}", summary_text(&summary, lang)))
            }
            ShortcutsEvent::Pushed { summary, .. } => (ActivityKind::Received, Some(who), summary_text(&summary, lang)),
            ShortcutsEvent::Rejected { from } => {
                (ActivityKind::Skipped, None, Msg::ShortcutsRejected { ip: from.ip().to_string() }.text(lang))
            }
        };
        self.push_activity(kind, peer, summary);
    }

    fn push_activity(&self, kind: ActivityKind, peer_name: Option<String>, summary: String) {
        let entry = ActivityDto { id: self.activity_seq.fetch_add(1, Ordering::Relaxed), at: now_ms(), kind, peer_name, summary };
        let mut ui = self.ui.lock().unwrap();
        ui.activity.push_front(entry);
        ui.activity.truncate(MAX_ACTIVITY);
    }

    fn on_activity(&self, activity: SyncActivity) {
        let lang = self.lang();
        let (kind, peer_name, summary) = match activity {
            SyncActivity::Sent { peers, summary, .. } => {
                let summary = summary_text(&summary, lang);
                (ActivityKind::Sent, None, Msg::SentTo { summary: &summary, peers }.text(lang))
            }
            SyncActivity::Applied { from, summary, .. } | SyncActivity::Received { from, summary, .. } => {
                (ActivityKind::Received, Some(self.peer_name(&from)), summary_text(&summary, lang))
            }
            SyncActivity::Skipped { reason } => (ActivityKind::Skipped, None, Msg::Skip(&reason).text(lang)),
        };
        self.push_activity(kind, peer_name, summary);
    }

    // ─── действия (вызываются командами) ────────────────────────────────────

    pub fn respond_pairing(&self, id: u64, accept: bool) -> bool {
        self.ui.lock().unwrap().pairings.retain(|p| p.id != id);
        let ok = self.node.respond_pairing(id, accept);
        self.emit_state();
        ok
    }

    /// Подключение к найденному через mDNS устройству (со спариванием, если новое).
    pub fn pair_device(self: &Arc<Self>, device_id: &str) -> Result<(), String> {
        let id: DeviceId = device_id.parse()?;
        let addrs = self
            .node
            .discovered()
            .into_iter()
            .find(|p| p.device_id == id)
            .map(|p| p.addrs)
            .ok_or_else(|| Msg::ErrNotVisible.text(self.lang()))?;
        self.connect_in_background(Some(id), addrs);
        Ok(())
    }

    pub fn connect_address(self: &Arc<Self>, address: &str) -> Result<(), String> {
        let addr = address
            .trim()
            .parse()
            .map_err(|_| Msg::ErrBadAddress(address).text(self.lang()))?;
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
            let mut last_err = Msg::ErrNoAddresses.text(core.lang());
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
            if let Some(id) = &id {
                core.ui.lock().unwrap().connecting.remove(id);
            }
            if ok {
                core.toast(ToastKind::Info, Msg::Connected.text(core.lang()));
            } else {
                core.toast(ToastKind::Error, Msg::ConnectFailed(&last_err).text(core.lang()));
            }
            core.emit_state();
        });
    }

    pub async fn unpair(&self, device_id: &str) -> Result<(), String> {
        let id: DeviceId = device_id.parse()?;
        self.node.unpair(&id).await.map_err(|e| e.to_string())?;
        self.emit_state();
        Ok(())
    }

    pub async fn send_files(&self, device_id: &str, paths: Vec<PathBuf>) -> Result<(), String> {
        let id: DeviceId = device_id.parse()?;
        let paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
        if paths.is_empty() {
            return Err(Msg::ErrFilesOnly.text(self.lang()));
        }
        let transfer_id = self.transfers.send_files(&id, &paths).await.map_err(|e| e.to_string())?;
        let files = paths.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
        let total = paths.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum();
        let mut ui = self.ui.lock().unwrap();
        // Started мог прийти раньше, чем мы сюда добрались, — не дублируем.
        if !ui.transfers.iter().any(|t| t.id == transfer_id.to_string()) {
            ui.transfers.insert(0, TransferDto {
                id: transfer_id.to_string(),
                peer_id: id.to_string(),
                peer_name: self.peer_name(&id),
                direction: Direction::Send,
                state: TransferState::Waiting,
                files,
                total,
                done: 0,
                resumed: 0,
                saved: Vec::new(),
                error: None,
                started_at: now_ms(),
                finished_at: None,
            });
        }
        drop(ui);
        self.emit_state();
        Ok(())
    }

    pub async fn accept_offer(&self, transfer_id: &str) -> Result<(), String> {
        let offer = self.find_offer(transfer_id)?;
        let dir = self.settings.lock().unwrap().download_dir.clone();
        self.transfers
            .accept(&offer.from, &offer.transfer_id, Destination::Directory(dir))
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn reject_offer(&self, transfer_id: &str) -> Result<(), String> {
        let offer = self.find_offer(transfer_id)?;
        self.ui.lock().unwrap().offers.retain(|(o, _)| o.transfer_id != offer.transfer_id);
        let result = self
            .transfers
            .reject(&offer.from, &offer.transfer_id, eco_protocol::FileRejectReason::Declined)
            .await
            .map_err(|e| e.to_string());
        self.emit_state();
        result
    }

    pub async fn cancel_transfer(&self, transfer_id: &str) -> Result<(), String> {
        let (peer, id) = {
            let ui = self.ui.lock().unwrap();
            let t = ui.transfers.iter().find(|t| t.id == transfer_id).ok_or_else(|| Msg::ErrTransferNotFound.text(self.lang()))?;
            (t.peer_id.parse::<DeviceId>()?, t.id.parse::<TransferId>()?)
        };
        self.transfers.cancel(&peer, &id).await.map_err(|e| e.to_string())
    }

    pub fn clear_finished(&self) {
        self.ui
            .lock()
            .unwrap()
            .transfers
            .retain(|t| matches!(t.state, TransferState::Waiting | TransferState::Active));
        self.emit_state();
    }

    pub fn set_clipboard_enabled(&self, enabled: bool) {
        self.sync.set_enabled(enabled);
        self.update_settings(|s| s.clipboard_enabled = enabled);
        if let Some(tray) = self.tray.lock().unwrap().as_ref() {
            let _ = tray.clipboard.set_checked(enabled);
        }
        self.emit_state();
    }

    pub fn set_download_dir(&self, dir: PathBuf) {
        self.update_settings(|s| s.download_dir = dir);
        self.emit_state();
    }

    pub fn set_device_name(&self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 63 {
            return Err(Msg::ErrBadName.text(self.lang()));
        }
        self.update_settings(|s| s.device_name = name.to_owned());
        self.emit_state();
        Ok(())
    }

    /// Итоговый язык (настройка «Авто» → язык системы).
    pub fn lang(&self) -> Lang {
        Lang::resolve(&self.settings.lock().unwrap().language)
    }

    pub fn set_language(&self, setting: &str) -> Result<(), String> {
        if !matches!(setting, "auto" | "en" | "ru") {
            return Err(format!("unknown language {setting:?}"));
        }
        self.update_settings(|s| s.language = setting.to_owned());
        if let Some(tray) = self.tray.lock().unwrap().as_ref() {
            tray.retranslate(self.lang());
        }
        self.emit_state();
        Ok(())
    }

    pub fn download_dir(&self) -> PathBuf {
        self.settings.lock().unwrap().download_dir.clone()
    }

    /// Можно ли показать этот путь в файловом менеджере (только сохранённые нами файлы).
    pub fn is_saved_file(&self, path: &Path) -> bool {
        self.ui.lock().unwrap().saved_files.contains(path)
    }

    // ─── «Команды» iOS ───────────────────────────────────────────────────────

    async fn start_shortcuts(&self) {
        let Some(watcher) = self.watcher.clone() else {
            *self.shortcuts_error.lock().unwrap() = Some(Msg::ErrClipboardUnavailable.text(self.lang()));
            return;
        };
        let token = {
            let mut settings = self.settings.lock().unwrap();
            if settings.shortcuts_token.is_empty() {
                settings.shortcuts_token = generate_token();
                if let Err(e) = settings.save(&self.settings_path) {
                    log::error!("failed to save settings: {e}");
                }
            }
            settings.shortcuts_token.clone()
        };
        let clipboard: Arc<dyn ClipboardAccess> = watcher;
        let name = self.node.device().name.clone();
        let mut result = ShortcutsServer::start(
            std::net::SocketAddr::from(([0, 0, 0, 0], SHORTCUTS_PORT)),
            token.clone(),
            name.clone(),
            clipboard.clone(),
            self.shortcuts_events.clone(),
        )
        .await;
        if result.is_err() {
            // Порт занят — любой свободный (ссылку всё равно показываем в UI).
            result = ShortcutsServer::start(
                std::net::SocketAddr::from(([0, 0, 0, 0], 0)),
                token,
                name,
                clipboard,
                self.shortcuts_events.clone(),
            )
            .await;
        }
        match result {
            Ok(server) => {
                *self.shortcuts_port.lock().unwrap() = Some(server.local_addr().port());
                *self.shortcuts_error.lock().unwrap() = None;
                *self.shortcuts.lock().await = Some(server);
            }
            Err(e) => *self.shortcuts_error.lock().unwrap() = Some(e.to_string()),
        }
    }

    pub async fn set_shortcuts_enabled(&self, enabled: bool) {
        self.update_settings(|s| s.shortcuts_enabled = enabled);
        let running = self.shortcuts.lock().await.take();
        if let Some(server) = running {
            server.stop();
        }
        *self.shortcuts_port.lock().unwrap() = None;
        *self.shortcuts_error.lock().unwrap() = None;
        if enabled {
            self.start_shortcuts().await;
        }
        self.emit_state();
    }

    /// Новый токен: старые ссылки в «Командах» перестают работать.
    pub async fn regenerate_shortcuts_token(&self) {
        let token = generate_token();
        self.update_settings(|s| s.shortcuts_token = token.clone());
        if let Some(server) = self.shortcuts.lock().await.as_ref() {
            server.set_token(token);
        }
        self.emit_state();
    }

    fn shortcuts_dto(&self, settings: &Settings) -> ShortcutsDto {
        let port = *self.shortcuts_port.lock().unwrap();
        let urls = match port {
            Some(port) if settings.shortcuts_enabled => self
                .node
                .lan_addresses()
                .iter()
                .take(4)
                .map(|a| format!("http://{}:{port}/v1/clipboard?t={}", a.ip(), settings.shortcuts_token))
                .collect(),
            _ => Vec::new(),
        };
        ShortcutsDto {
            enabled: settings.shortcuts_enabled,
            running: port.is_some(),
            urls,
            error: self.shortcuts_error.lock().unwrap().clone(),
        }
    }

    // ─── снимок и уведомления ───────────────────────────────────────────────

    pub fn snapshot(&self) -> Snapshot {
        let settings = self.settings.lock().unwrap().clone();
        let ui = self.ui.lock().unwrap();
        Snapshot {
            language: Lang::resolve(&settings.language),
            language_setting: settings.language.clone(),
            device: LocalDevice {
                id: self.node.device().id.to_string(),
                name: self.node.device().name.clone(),
                platform: self.node.device().platform.as_str().into(),
                listen_addr: self.node.local_addr().to_string(),
                fingerprint: self.node.fingerprint(),
                lan_addresses: self.node.lan_addresses().iter().take(4).map(|a| a.to_string()).collect(),
            },
            clipboard_enabled: self.sync.is_enabled(),
            clipboard_available: self.clipboard_available,
            download_dir: settings.download_dir.to_string_lossy().into_owned(),
            restart_required: settings.device_name != self.startup_device_name,
            devices: self.devices(&ui.connecting),
            pairings: ui.pairings.clone(),
            offers: ui.offers.iter().map(|(_, d)| d.clone()).collect(),
            transfers: ui.transfers.clone(),
            activity: ui.activity.iter().cloned().collect(),
            shortcuts: self.shortcuts_dto(&settings),
        }
    }

    pub fn emit_state(&self) {
        let _ = self.app.emit("eco://state", self.snapshot());
    }

    fn toast(&self, kind: ToastKind, message: String) {
        let _ = self.app.emit("eco://toast", Toast { kind, message });
    }

    /// Показывает окно (код спаривания надо видеть) и шлёт уведомление, если оно было скрыто.
    fn attention(&self, title: &str, body: &str) {
        if let Some(window) = self.app.get_webview_window("main") {
            let was_visible = window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false);
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
            if !was_visible {
                self.notify(title, body);
            }
        }
    }

    fn notify(&self, title: &str, body: &str) {
        let focused = self.app.get_webview_window("main").and_then(|w| w.is_focused().ok()).unwrap_or(false);
        if !focused {
            let _ = self.app.notification().builder().title(title).body(body).show();
        }
    }

    /// Все известные устройства: подключённые, видимые в сети и спаренные.
    fn devices(&self, connecting: &HashSet<DeviceId>) -> Vec<DeviceDto> {
        let mut out: HashMap<DeviceId, DeviceDto> = HashMap::new();
        for p in self.node.peers() {
            out.insert(p.device.id.clone(), DeviceDto {
                id: p.device.id.to_string(),
                name: p.device.name.clone(),
                platform: Some(p.device.platform.as_str().into()),
                status: DeviceStatus::Connected,
                paired: true,
                address: Some(p.addr.to_string()),
                connecting: false,
            });
        }
        for d in self.node.discovered() {
            if out.contains_key(&d.device_id) {
                continue;
            }
            let paired = self.node.trust().has_fingerprint(&d.fingerprint);
            out.insert(d.device_id.clone(), DeviceDto {
                id: d.device_id.to_string(),
                name: d.name.clone(),
                platform: d.platform.map(|p| p.as_str().to_owned()),
                status: if paired { DeviceStatus::Online } else { DeviceStatus::Discovered },
                paired,
                address: d.addrs.first().map(|a| a.to_string()),
                connecting: connecting.contains(&d.device_id),
            });
        }
        for t in self.node.trust().list() {
            out.entry(t.device_id.clone()).or_insert_with(|| DeviceDto {
                id: t.device_id.to_string(),
                name: t.name.clone(),
                platform: Some(t.platform.as_str().into()),
                status: DeviceStatus::Offline,
                paired: true,
                address: None,
                connecting: false,
            });
        }
        let mut devices: Vec<_> = out.into_values().collect();
        devices.sort_by(|a, b| a.status.cmp(&b.status).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        devices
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

    fn find_offer(&self, transfer_id: &str) -> Result<IncomingOffer, String> {
        self.ui
            .lock()
            .unwrap()
            .offers
            .iter()
            .find(|(o, _)| o.transfer_id.as_str() == transfer_id && o.purpose == FileTransferPurpose::File)
            .map(|(o, _)| o.clone())
            .ok_or_else(|| Msg::ErrOfferGone.text(self.lang()))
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

    fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let mut settings = self.settings.lock().unwrap();
        f(&mut settings);
        if let Err(e) = settings.save(&self.settings_path) {
            log::error!("failed to save settings: {e}");
        }
    }
}

/// Только для отладочных сборок: автоматически принимать спаривание и файлы
/// (`ECO_DEV_AUTO_ACCEPT=1`) — для сквозных тестов без кликов в UI.
fn dev_auto_accept() -> bool {
    cfg!(debug_assertions) && std::env::var_os("ECO_DEV_AUTO_ACCEPT").is_some()
}
