//! Сквозной тест фасада без телефона и без FFI: `EcoCore` (как в сервисе
//! Android) против настоящего `eco_net::Node` (как на компьютере) в одном
//! процессе. Проверяются спаривание, снимок состояния и буфер обмена в обе
//! стороны.
//!
//! Это основная страховка этапа: собрать и запустить APK на этой машине
//! нельзя, поэтому всё, кроме самой границы FFI, должно проверяться здесь.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eco_mobile::{ClipboardContent, ClipboardData, ClipboardSink, CoreConfig, EcoCore, EventKind, EventSink, WriteOptions};
use eco_net::{Identity, Node, NodeConfig, NodeEvent};
use eco_protocol::clipboard::{build_clipboard_update, BuildOptions, Representation};
use eco_protocol::{Body, ClipboardMime, DeviceId};
use tokio::sync::mpsc;
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);

/// Приёмник событий: копит снимки, как это делал бы Kotlin.
#[derive(Clone, Default)]
struct FakeSink {
    snapshots: Arc<Mutex<Vec<String>>>,
    events: Arc<Mutex<Vec<String>>>,
}

impl EventSink for FakeSink {
    fn on_state(&self, snapshot_json: String) {
        self.snapshots.lock().unwrap().push(snapshot_json);
    }
    fn on_event(&self, kind: EventKind, payload_json: String) {
        self.events.lock().unwrap().push(format!("{}:{payload_json}", kind.as_str()));
    }
}

impl FakeSink {
    fn last(&self) -> Option<serde_json::Value> {
        self.snapshots.lock().unwrap().last().map(|s| serde_json::from_str(s).unwrap())
    }
}

/// Системный буфер телефона: на Android здесь Kotlin, в тесте — вектор.
#[derive(Clone, Default)]
struct FakeClipboard {
    written: Arc<Mutex<Vec<ClipboardContent>>>,
}

impl ClipboardSink for FakeClipboard {
    fn write(
        &self,
        content: ClipboardContent,
        _options: WriteOptions,
    ) -> Result<(), eco_mobile::ClipboardError> {
        self.written.lock().unwrap().push(content);
        Ok(())
    }
}

/// Ждём условие, опрашивая его: ядро живёт в своих потоках.
#[track_caller]
fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if ready() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for {what}");
}

async fn expect_event<T>(
    rx: &mut mpsc::UnboundedReceiver<NodeEvent>,
    mut pick: impl FnMut(NodeEvent) -> Option<T>,
) -> T {
    timeout(WAIT, async {
        loop {
            let ev = rx.recv().await.expect("event stream closed");
            if let Some(v) = pick(ev) {
                return v;
            }
        }
    })
    .await
    .expect("timed out waiting for node event")
}

/// Узел «компьютера»: автоматически подтверждает спаривание.
async fn start_peer() -> (Node, mpsc::UnboundedReceiver<NodeEvent>) {
    let mut config = NodeConfig::new(Identity::generate().unwrap(), "Workstation");
    config.listen_addr = SocketAddr::from(([127, 0, 0, 1], 0));
    config.discovery = false;
    config.auto_connect = false;
    let (node, mut raw) = Node::start(config).await.unwrap();

    let (tx, events) = mpsc::unbounded_channel();
    let n = node.clone();
    tokio::spawn(async move {
        while let Some(ev) = raw.recv().await {
            match ev {
                NodeEvent::PairingRequested(req) => {
                    n.respond_pairing(req.id, true);
                }
                other => {
                    let _ = tx.send(other);
                }
            }
        }
    });
    (node, events)
}

#[test]
fn pairs_with_a_desktop_node_and_syncs_the_clipboard_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let sink = FakeSink::default();
    let clipboard = FakeClipboard::default();

    // mDNS в тесте выключен: узлы находят друг друга по адресу loopback.
    let mut config = CoreConfig::new(
        dir.path().join("data"),
        dir.path().join("downloads"),
        "Pixel",
    );
    config.port = 0;
    config.discovery = false;
    config.auto_accept = true;

    let core = EcoCore::start(
        config,
        Box::new(sink.clone()),
        Some(Box::new(clipboard.clone())),
    )
    .expect("core starts");

    // Стартовое состояние читаем синхронным методом — именно так это делает
    // Kotlin, когда экран появляется: подписка на события живёт не дольше
    // JS-контекста, а снимок нужен сразу.
    let snapshot: serde_json::Value = serde_json::from_str(&core.snapshot_json()).unwrap();
    assert_eq!(snapshot["device"]["name"], "Pixel");
    assert_eq!(snapshot["device"]["platform"], "linux", "в тесте ядро собрано под хост");
    assert_eq!(snapshot["device"]["running"], true);
    assert!(snapshot["peers"].as_array().unwrap().is_empty());
    assert_eq!(snapshot["autoCopy"], true);

    wait_for("first snapshot pushed to the app", || sink.last().is_some());

    let core_id: DeviceId = snapshot["device"]["id"].as_str().unwrap().parse().unwrap();
    let core_port = snapshot["device"]["listenAddr"]
        .as_str()
        .unwrap()
        .rsplit(':')
        .next()
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let core_addr = SocketAddr::from(([127, 0, 0, 1], core_port));

    // Рантайм «компьютера» — отдельный: у ядра он свой собственный.
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (peer, mut peer_events) = rt.block_on(start_peer());

    // ── спаривание ──────────────────────────────────────────────────────────
    rt.block_on(peer.connect(core_addr)).expect("peer connects to the core");

    wait_for("peer to appear as connected", || {
        sink.last().is_some_and(|s| {
            s["peers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "Workstation" && p["status"] == "connected" && p["paired"] == true)
        })
    });

    // ── компьютер → телефон ─────────────────────────────────────────────────
    let from_desktop = "скопировано на компьютере";
    let draft = build_clipboard_update(
        vec![Representation {
            mime: ClipboardMime::TextPlain,
            bytes: from_desktop.as_bytes().to_vec(),
        }],
        BuildOptions::new(peer.device().id.clone(), 1),
    )
    .unwrap();
    rt.block_on(peer.send(&core_id, Body::ClipboardUpdate(draft.payload))).unwrap();

    wait_for("clipboard write on the phone", || {
        clipboard.written.lock().unwrap().iter().any(|c| c.text.as_deref() == Some(from_desktop))
    });

    // Пришедшее видно и в ленте — с именем отправителя.
    wait_for("clipboard entry in the snapshot", || {
        sink.last().is_some_and(|s| {
            s["clipboard"].as_array().unwrap().iter().any(|e| {
                e["text"] == from_desktop
                    && e["direction"] == "received"
                    && e["peerName"] == "Workstation"
            })
        })
    });

    // ── телефон → компьютер ─────────────────────────────────────────────────
    let from_phone = "скопировано на телефоне";
    core.share_clipboard(ClipboardData {
        text: Some(from_phone.to_owned()),
        ..Default::default()
    });

    let hash = rt.block_on(expect_event(&mut peer_events, |ev| match ev {
        NodeEvent::Message { message, .. } => match message.body {
            Body::ClipboardUpdate(payload) => Some(payload.content_hash.to_string()),
            _ => None,
        },
        _ => None,
    }));
    assert_eq!(
        hash,
        ClipboardContent::text(from_phone).content_hash(),
        "компьютер получил ровно то, что скопировали на телефоне"
    );

    // Отправленное тоже попадает в ленту.
    wait_for("sent entry in the snapshot", || {
        sink.last().is_some_and(|s| {
            s["clipboard"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["text"] == from_phone && e["direction"] == "sent")
        })
    });

    // ── остановка ───────────────────────────────────────────────────────────
    core.shutdown();
    assert!(!core.is_running());
    // Снимки доставляются отдельным потоком (и склеиваются), поэтому
    // «сервис остановлен» приезжает в UI чуть позже самой остановки.
    wait_for("stopped state in the snapshot", || {
        sink.last().is_some_and(|s| s["device"]["running"] == false)
    });
}
