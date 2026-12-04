//! Узел сети: слушает входящие соединения, подключается к пирам (вручную и
//! автоматически по mDNS), держит реестр активных сессий.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eco_protocol::constants::{PING_INTERVAL_MS, PING_TIMEOUT_MS, WS_PATH};
use eco_protocol::{Body, Capabilities, DeviceId, DeviceInfo, MessageId, Platform};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;

use crate::channel::ws_config;
use crate::discovery::Discovery;
use crate::error::{NetError, Result};
use crate::events::{DiscoveredPeer, NodeEvent, PeerInfo};
use crate::identity::Identity;
use crate::pairing::{PairingBroker, PairingTokens};
use crate::session::{self, Established, SessionCommand, HANDSHAKE_TIMEOUT};
use crate::trust::TrustStore;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RECONNECT_TICK: Duration = Duration::from_secs(3);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

pub struct NodeConfig {
    pub identity: Identity,
    pub device_name: String,
    pub model: Option<String>,
    pub app_version: String,
    pub capabilities: Capabilities,
    /// `0.0.0.0:0` — все интерфейсы, порт выберет ОС (он попадёт в mDNS).
    pub listen_addr: SocketAddr,
    pub trust: Arc<TrustStore>,
    /// Публиковать себя и искать других через mDNS.
    pub discovery: bool,
    /// Автоматически подключаться к найденным *спаренным* устройствам.
    pub auto_connect: bool,
    /// Разрешить спаривание с новыми устройствами (иначе — только известные ключи).
    pub allow_pairing: bool,
    pub ping_interval: Duration,
    pub ping_timeout: Duration,
}

impl NodeConfig {
    pub fn new(identity: Identity, device_name: impl Into<String>) -> Self {
        Self {
            identity,
            device_name: device_name.into(),
            model: None,
            app_version: env!("CARGO_PKG_VERSION").into(),
            capabilities: Capabilities::default(),
            listen_addr: SocketAddr::from(([0, 0, 0, 0], 0)),
            trust: Arc::new(TrustStore::in_memory()),
            discovery: true,
            auto_connect: true,
            allow_pairing: true,
            ping_interval: Duration::from_millis(PING_INTERVAL_MS),
            ping_timeout: Duration::from_millis(PING_TIMEOUT_MS),
        }
    }
}

struct PeerEntry {
    info: PeerInfo,
    tx: mpsc::Sender<SessionCommand>,
}

#[derive(Default)]
struct Backoff {
    attempts: u32,
    next_attempt: Option<Instant>,
}

/// Общее состояние узла (доступно сессиям).
pub(crate) struct Inner {
    pub identity: Identity,
    pub local_device: DeviceInfo,
    pub capabilities: Capabilities,
    pub trust: Arc<TrustStore>,
    pub events: mpsc::Sender<NodeEvent>,
    pub pairing: PairingBroker,
    pub pairing_tokens: PairingTokens,
    pub allow_pairing: bool,
    pub ping_interval: Duration,
    pub ping_timeout: Duration,
    auto_connect: bool,
    local_addr: SocketAddr,
    peers: Mutex<HashMap<DeviceId, PeerEntry>>,
    connecting: Mutex<HashSet<DeviceId>>,
    pub(crate) discovered: Mutex<HashMap<DeviceId, DiscoveredPeer>>,
    backoff: Mutex<HashMap<DeviceId, Backoff>>,
    shutdown: watch::Sender<bool>,
}

/// Что известно об исходящем подключении заранее — из QR-кода пира.
///
/// Оба поля работают только вместе: без сверки отпечатка токен ушёл бы тому,
/// кто занял адрес, и был бы предъявлен настоящему пиру вместо нас.
#[derive(Debug, Clone, Default)]
pub struct ConnectOptions {
    /// Отпечаток статического ключа пира: чужой ключ по этому адресу — отказ.
    pub expected_fingerprint: Option<String>,
    /// Одноразовый токен спаривания.
    pub pairing_token: Option<String>,
}

/// Хэндл узла. Клонируется дёшево.
#[derive(Clone)]
pub struct Node {
    inner: Arc<Inner>,
    discovery: Arc<Mutex<Option<Discovery>>>,
}

impl Node {
    /// Запускает узел. События приходят в возвращённый канал — его нужно читать,
    /// иначе сессии встанут (bounded-канал даёт backpressure).
    pub async fn start(config: NodeConfig) -> Result<(Node, mpsc::Receiver<NodeEvent>)> {
        let listener = TcpListener::bind(config.listen_addr).await?;
        let local_addr = listener.local_addr()?;
        let (events_tx, events_rx) = mpsc::channel(256);
        let (shutdown, _) = watch::channel(false);

        let local_device = DeviceInfo {
            id: config.identity.device_id.clone(),
            name: config.device_name,
            platform: Platform::current(),
            model: config.model,
            app_version: config.app_version,
        };

        let inner = Arc::new(Inner {
            identity: config.identity,
            local_device,
            capabilities: config.capabilities,
            trust: config.trust,
            events: events_tx,
            pairing: PairingBroker::default(),
            pairing_tokens: PairingTokens::default(),
            allow_pairing: config.allow_pairing,
            ping_interval: config.ping_interval,
            ping_timeout: config.ping_timeout,
            auto_connect: config.auto_connect,
            local_addr,
            peers: Mutex::default(),
            connecting: Mutex::default(),
            discovered: Mutex::default(),
            backoff: Mutex::default(),
            shutdown,
        });

        tokio::spawn(accept_loop(inner.clone(), listener));

        let discovery = if config.discovery {
            let d = Discovery::start(inner.clone(), local_addr.port())?;
            if inner.auto_connect {
                tokio::spawn(reconnect_loop(inner.clone()));
            }
            Some(d)
        } else {
            None
        };

        log::info!(
            "node {} ({}) listening on {local_addr}",
            inner.local_device.name,
            inner.identity.device_id
        );
        Ok((Node { inner, discovery: Arc::new(Mutex::new(discovery)) }, events_rx))
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.inner.local_addr
    }

    pub fn device(&self) -> &DeviceInfo {
        &self.inner.local_device
    }

    /// Адреса, по которым узел доступен в локальной сети (для QR-кода):
    /// IPv4 без loopback, link-local и виртуальных мостов (Docker, VM),
    /// частные сети — первыми.
    pub fn lan_addresses(&self) -> Vec<SocketAddr> {
        let port = self.inner.local_addr.port();
        let virtual_iface = |name: &str| {
            ["docker", "br-", "veth", "virbr", "vmnet", "vboxnet", "lxc", "tun", "tap", "wg"]
                .iter()
                .any(|p| name.starts_with(p))
        };
        let mut addrs: Vec<std::net::Ipv4Addr> = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter(|i| !i.is_loopback() && !i.is_link_local() && !virtual_iface(&i.name))
            .filter_map(|i| match i.ip() {
                std::net::IpAddr::V4(v4) => Some(v4),
                std::net::IpAddr::V6(_) => None,
            })
            .collect();
        addrs.sort_by_key(|ip| (!ip.is_private(), ip.octets()[0] != 192));
        addrs.dedup();
        addrs.into_iter().map(|ip| SocketAddr::new(ip.into(), port)).collect()
    }

    /// Отпечаток нашего ключа (как в mDNS TXT `fp`) — для ручной сверки.
    pub fn fingerprint(&self) -> String {
        self.inner.identity.fingerprint()
    }

    pub fn trust(&self) -> &Arc<TrustStore> {
        &self.inner.trust
    }

    /// Подключение по адресу (минуя mDNS). Завершается, когда сессия установлена
    /// (включая спаривание, если устройство новое).
    pub async fn connect(&self, addr: SocketAddr) -> Result<PeerInfo> {
        self.inner.clone().connect(addr, None, ConnectOptions::default()).await
    }

    /// Подключение по данным из QR-кода пира: отпечаток проверяется до
    /// спаривания, токен избавляет обе стороны от сверки кода.
    pub async fn connect_with(&self, addr: SocketAddr, options: ConnectOptions) -> Result<PeerInfo> {
        self.inner.clone().connect(addr, None, options).await
    }

    /// Выпускает одноразовый токен спаривания для QR-кода. Пока он жив,
    /// HANDSHAKE с ним спаривается без подтверждения — поэтому выпускать его
    /// стоит на время показа кода и гасить [`Node::clear_pairing_token`]
    /// сразу, как код убрали с экрана.
    pub fn issue_pairing_token(&self) -> String {
        self.inner.pairing_tokens.issue()
    }

    /// Отзывает выпущенный токен.
    pub fn clear_pairing_token(&self) {
        self.inner.pairing_tokens.clear();
    }

    pub fn peers(&self) -> Vec<PeerInfo> {
        self.inner.peers.lock().unwrap().values().map(|p| p.info.clone()).collect()
    }

    pub fn discovered(&self) -> Vec<DiscoveredPeer> {
        self.inner.discovered.lock().unwrap().values().cloned().collect()
    }

    /// Отправляет сообщение одному пиру.
    pub async fn send(&self, to: &DeviceId, body: Body) -> Result<()> {
        self.send_command(to, SessionCommand::Send { body, reply_to: None }).await
    }

    pub async fn reply(&self, to: &DeviceId, reply_to: &MessageId, body: Body) -> Result<()> {
        self.send_command(to, SessionCommand::Send { body, reply_to: Some(reply_to.clone()) }).await
    }

    /// Отправляет готовый логический фрейм (FILE_CHUNK).
    pub async fn send_raw(&self, to: &DeviceId, frame: Vec<u8>) -> Result<()> {
        self.send_command(to, SessionCommand::SendRaw(frame)).await
    }

    /// Рассылает сообщение всем подключённым пирам; возвращает число получателей.
    pub async fn broadcast(&self, body: Body) -> usize {
        let targets: Vec<_> = self.inner.peers.lock().unwrap().values().map(|p| p.tx.clone()).collect();
        let mut sent = 0;
        for tx in targets {
            if tx.send(SessionCommand::Send { body: body.clone(), reply_to: None }).await.is_ok() {
                sent += 1;
            }
        }
        sent
    }

    /// Ответ пользователя на `NodeEvent::PairingRequested`.
    pub fn respond_pairing(&self, request_id: u64, accept: bool) -> bool {
        self.inner.pairing.respond(request_id, accept)
    }

    /// Разрывает соединение с пиром.
    pub async fn disconnect(&self, device_id: &DeviceId) -> Result<()> {
        self.send_command(device_id, SessionCommand::Close).await
    }

    /// Разрывает спаривание: удаляет ключ из trust store и закрывает сессию.
    pub async fn unpair(&self, device_id: &DeviceId) -> Result<bool> {
        let removed = self.inner.trust.remove(device_id)?;
        let _ = self.disconnect(device_id).await;
        Ok(removed)
    }

    /// Останавливает приём соединений, закрывает сессии и снимает mDNS-анонс.
    pub async fn shutdown(&self) {
        let _ = self.inner.shutdown.send(true);
        let peers: Vec<_> = self.inner.peers.lock().unwrap().values().map(|p| p.tx.clone()).collect();
        // try_send: сессия может стоять на полном канале; она всё равно
        // увидит сигнал остановки и закроется сама.
        for tx in peers {
            let _ = tx.try_send(SessionCommand::Close);
        }
        let discovery = self.discovery.lock().unwrap().take();
        if let Some(d) = discovery {
            d.stop();
        }
    }

    async fn send_command(&self, to: &DeviceId, cmd: SessionCommand) -> Result<()> {
        let tx = self
            .inner
            .peers
            .lock()
            .unwrap()
            .get(to)
            .map(|p| p.tx.clone())
            .ok_or_else(|| NetError::NotConnected(to.clone()))?;
        tx.send(cmd).await.map_err(|_| NetError::NotConnected(to.clone()))
    }
}

impl Inner {
    fn is_shut_down(&self) -> bool {
        *self.shutdown.borrow()
    }

    /// Отправляет событие приложению, но не зависает навсегда, если приложение
    /// перестало читать канал после остановки узла. `false` — узел остановлен.
    pub(crate) async fn emit(&self, event: NodeEvent) -> bool {
        let mut shutdown = self.shutdown.subscribe();
        if *shutdown.borrow() {
            return false;
        }
        tokio::select! {
            sent = self.events.send(event) => sent.is_ok(),
            // Флаг меняется ровно один раз: false → true.
            _ = shutdown.changed() => false,
        }
    }

    pub(crate) fn shutdown_signal(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    pub(crate) fn is_connected(&self, id: &DeviceId) -> bool {
        self.peers.lock().unwrap().contains_key(id)
    }

    async fn connect(self: Arc<Self>, addr: SocketAddr, name_hint: Option<String>, options: ConnectOptions) -> Result<PeerInfo> {
        if self.is_shut_down() {
            return Err(NetError::Shutdown);
        }
        // Для ручного подключения подсказываем имя из mDNS, если адрес известен.
        let name_hint = name_hint.or_else(|| self.discovered_name(addr));
        let url = format!("ws://{addr}{WS_PATH}");
        let (ws, _) = timeout(
            CONNECT_TIMEOUT,
            tokio_tungstenite::connect_async_with_config(url, Some(ws_config()), true),
        )
        .await
        .map_err(|_| NetError::Timeout("TCP/WebSocket connect"))??;

        let est = session::establish_outbound(&self, ws, addr, name_hint, options).await?;
        self.spawn_session(est)
    }

    fn discovered_name(&self, addr: SocketAddr) -> Option<String> {
        let same_host = |a: &SocketAddr| a.ip() == addr.ip() || addr.ip().is_loopback();
        self.discovered
            .lock()
            .unwrap()
            .values()
            .find(|p| p.addrs.iter().any(|a| a.port() == addr.port() && same_host(a)))
            .map(|p| p.name.clone())
    }

    async fn accept(self: Arc<Self>, stream: TcpStream, addr: SocketAddr) -> Result<PeerInfo> {
        stream.set_nodelay(true)?;
        let check_path = |req: &Request, resp: Response| -> std::result::Result<Response, ErrorResponse> {
            if req.uri().path() == WS_PATH {
                Ok(resp)
            } else {
                let mut err = ErrorResponse::new(Some("not found".into()));
                *err.status_mut() = StatusCode::NOT_FOUND;
                Err(err)
            }
        };
        let ws = timeout(
            HANDSHAKE_TIMEOUT,
            tokio_tungstenite::accept_hdr_async_with_config(stream, check_path, Some(ws_config())),
        )
        .await
        .map_err(|_| NetError::Timeout("WebSocket upgrade"))??;

        let est = session::establish_inbound(&self, ws, addr).await?;
        self.spawn_session(est)
    }

    /// Регистрирует установленную сессию и запускает её цикл.
    fn spawn_session<T>(self: Arc<Self>, est: Established<T>) -> Result<PeerInfo>
    where
        T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let Established { mut channel, peer } = est;
        let device_id = peer.device.id.clone();
        let (tx, mut rx) = mpsc::channel(64);

        {
            let mut peers = self.peers.lock().unwrap();
            if peers.contains_key(&device_id) {
                drop(peers);
                tokio::spawn(async move { channel.close().await });
                return Err(NetError::AlreadyConnected(device_id));
            }
            peers.insert(device_id.clone(), PeerEntry { info: peer.clone(), tx: tx.clone() });
        }
        self.backoff.lock().unwrap().remove(&device_id);
        log::info!("connected to {} ({device_id}) via {:?}", peer.device.name, peer.direction);

        let inner = self.clone();
        let info = peer.clone();
        tokio::spawn(async move {
            inner.emit(NodeEvent::PeerConnected(info.clone())).await;
            let reason = session::run(&inner, &mut channel, &info, &mut rx).await;
            {
                let mut peers = inner.peers.lock().unwrap();
                // Удаляем только свою запись (её могли уже заменить).
                if peers.get(&device_id).is_some_and(|p| p.tx.same_channel(&tx)) {
                    peers.remove(&device_id);
                }
            }
            log::info!("disconnected from {} ({device_id}): {reason}", info.device.name);
            inner.emit(NodeEvent::PeerDisconnected { device_id, reason }).await;
        });
        Ok(peer)
    }

    /// Автоподключение к спаренному устройству, найденному через mDNS.
    /// Чтобы два устройства не подключались друг к другу одновременно,
    /// инициатором всегда выступает сторона с меньшим DeviceId.
    pub(crate) fn maybe_auto_connect(self: &Arc<Self>, peer: &DiscoveredPeer) {
        if !self.auto_connect
            || self.is_shut_down()
            || !peer.paired
            || self.identity.device_id >= peer.device_id
            || self.is_connected(&peer.device_id)
        {
            return;
        }
        {
            let backoff = self.backoff.lock().unwrap();
            if backoff.get(&peer.device_id).and_then(|b| b.next_attempt).is_some_and(|t| t > Instant::now()) {
                return;
            }
        }
        if !self.connecting.lock().unwrap().insert(peer.device_id.clone()) {
            return; // уже подключаемся
        }

        let inner = self.clone();
        let peer = peer.clone();
        tokio::spawn(async move {
            let mut result = Err(NetError::Closed);
            for addr in &peer.addrs {
                result = inner.clone().connect(*addr, Some(peer.name.clone()), ConnectOptions::default()).await;
                if result.is_ok() {
                    break;
                }
            }
            inner.connecting.lock().unwrap().remove(&peer.device_id);
            if let Err(e) = result {
                let mut backoff = inner.backoff.lock().unwrap();
                let b = backoff.entry(peer.device_id.clone()).or_default();
                b.attempts += 1;
                let delay = (RECONNECT_TICK * 2u32.saturating_pow(b.attempts.min(5))).min(MAX_BACKOFF);
                b.next_attempt = Some(Instant::now() + delay);
                log::debug!("auto-connect to {} failed ({e}); retry in {delay:?}", peer.name);
            }
        });
    }
}

async fn accept_loop(inner: Arc<Inner>, listener: TcpListener) {
    let mut shutdown = inner.shutdown.subscribe();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, addr)) => {
                    let inner = inner.clone();
                    tokio::spawn(async move {
                        if let Err(e) = inner.accept(stream, addr).await {
                            log::info!("inbound connection from {addr} failed: {e}");
                        }
                    });
                }
                Err(e) => {
                    log::warn!("accept failed: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
            _ = shutdown.changed() => return,
        }
    }
}

/// Периодически переподключается к известным спаренным устройствам
/// (после обрыва mDNS повторно событий не присылает).
async fn reconnect_loop(inner: Arc<Inner>) {
    let mut shutdown = inner.shutdown.subscribe();
    let mut tick = tokio::time::interval(RECONNECT_TICK);
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let candidates: Vec<_> = inner.discovered.lock().unwrap().values().cloned().collect();
                for mut peer in candidates {
                    peer.paired = inner.trust.has_fingerprint(&peer.fingerprint);
                    inner.maybe_auto_connect(&peer);
                }
            }
            _ = shutdown.changed() => return,
        }
    }
}
