//! Интеграционные тесты узлов на loopback (mDNS выключен).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eco_net::{ConnectOptions, Identity, NetError, Node, NodeConfig, NodeEvent, TrustStore};
use eco_protocol::clipboard::{build_clipboard_update, BuildOptions, Representation};
use eco_protocol::{Body, ClipboardMime, HandshakeRejectReason};
use tokio::sync::mpsc;
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);

struct TestNode {
    node: Node,
    events: mpsc::UnboundedReceiver<NodeEvent>,
    codes: Arc<Mutex<Vec<String>>>,
}

fn config(name: &str, allow_pairing: bool) -> NodeConfig {
    let mut c = NodeConfig::new(Identity::generate().unwrap(), name);
    c.listen_addr = SocketAddr::from(([127, 0, 0, 1], 0));
    c.discovery = false;
    c.auto_connect = false;
    c.allow_pairing = allow_pairing;
    c
}

/// Запускает узел, который автоматически отвечает на запросы спаривания
/// (`accept`) и запоминает показанные коды; остальные события — в `events`.
async fn start(config: NodeConfig, accept: bool) -> TestNode {
    let (node, mut raw) = Node::start(config).await.unwrap();
    let (tx, events) = mpsc::unbounded_channel();
    let codes = Arc::new(Mutex::new(Vec::new()));
    let (n, c) = (node.clone(), codes.clone());
    tokio::spawn(async move {
        while let Some(ev) = raw.recv().await {
            match ev {
                NodeEvent::PairingRequested(req) => {
                    c.lock().unwrap().push(req.code.clone());
                    n.respond_pairing(req.id, accept);
                }
                other => {
                    let _ = tx.send(other);
                }
            }
        }
    });
    TestNode { node, events, codes }
}

async fn expect_event<T>(rx: &mut mpsc::UnboundedReceiver<NodeEvent>, mut pick: impl FnMut(NodeEvent) -> Option<T>) -> T {
    timeout(WAIT, async {
        loop {
            let ev = rx.recv().await.expect("event stream closed");
            if let Some(v) = pick(ev) {
                return v;
            }
        }
    })
    .await
    .expect("timed out waiting for event")
}

fn clipboard_text(node: &Node, text: &str) -> Body {
    let draft = build_clipboard_update(
        vec![Representation { mime: ClipboardMime::TextPlain, bytes: text.as_bytes().to_vec() }],
        BuildOptions::new(node.device().id.clone(), 1),
    )
    .unwrap();
    assert!(draft.deferred.is_none());
    Body::ClipboardUpdate(draft.payload)
}

#[tokio::test]
async fn pairing_then_bidirectional_messaging() {
    let mut a = start(config("A", true), true).await;
    let mut b = start(config("B", true), true).await;

    let peer = a.node.connect(b.node.local_addr()).await.unwrap();
    assert_eq!(peer.device.id, b.node.device().id);
    expect_event(&mut b.events, |e| matches!(e, NodeEvent::PeerConnected(_)).then_some(())).await;

    // Одинаковый код на обоих устройствах — основа защиты от MITM.
    let (ca, cb) = (a.codes.lock().unwrap().clone(), b.codes.lock().unwrap().clone());
    assert_eq!(ca.len(), 1);
    assert_eq!(ca, cb);
    assert_eq!(ca[0].len(), 6);

    // Спаривание сохранено с обеих сторон, ключ привязан к DeviceId.
    assert_eq!(a.node.trust().list()[0].device_id, b.node.device().id);
    assert_eq!(b.node.trust().list()[0].device_id, a.node.device().id);

    // 200 KB текста — больше одного Noise-сообщения, проверяем фрагментацию.
    let big = "Съешь же ещё этих мягких французских булок. ".repeat(2400);
    assert!(big.len() > 150_000 && big.len() < 256 * 1024);
    assert_eq!(a.node.broadcast(clipboard_text(&a.node, &big)).await, 1);
    let (from, msg) = expect_event(&mut b.events, |e| match e {
        NodeEvent::Message { from, message } => Some((from, message)),
        _ => None,
    })
    .await;
    assert_eq!(from, a.node.device().id);
    let Body::ClipboardUpdate(p) = msg.body else { panic!("expected CLIPBOARD_UPDATE") };
    let reps = eco_protocol::clipboard::resolve_clipboard_update(&p, &Default::default()).unwrap();
    assert_eq!(reps[0].bytes, big.as_bytes());

    // И в обратную сторону.
    b.node.send(&a.node.device().id, clipboard_text(&b.node, "pong")).await.unwrap();
    expect_event(&mut a.events, |e| matches!(e, NodeEvent::Message { .. }).then_some(())).await;
}

/// Связка «отпечаток + одноразовый токен» из QR-кода: спариваются молча.
#[tokio::test]
async fn qr_token_pairs_without_asking_anyone() {
    // accept = false: если хоть одна сторона спросит пользователя, он откажет
    // и тест упадёт — значит, вопроса действительно не было.
    let mut a = start(config("A", true), false).await;
    let b = start(config("B", true), false).await;

    let options = ConnectOptions {
        expected_fingerprint: Some(b.node.fingerprint()),
        pairing_token: Some(b.node.issue_pairing_token()),
    };
    let peer = a.node.connect_with(b.node.local_addr(), options).await.unwrap();
    assert_eq!(peer.device.name, "B");

    let device = expect_event(&mut a.events, |e| match e {
        NodeEvent::PeerConnected(p) => Some(p.device),
        _ => None,
    })
    .await;
    assert_eq!(device.name, "B");

    assert!(a.codes.lock().unwrap().is_empty(), "initiator must not ask the user");
    assert!(b.codes.lock().unwrap().is_empty(), "responder must not ask the user");
    assert_eq!(a.node.trust().list().len(), 1);
    assert_eq!(b.node.trust().list().len(), 1);
}

/// Токен одноразовый: второе устройство с тем же токеном спаривается обычным путём.
#[tokio::test]
async fn qr_token_works_only_once() {
    let a = start(config("A", true), false).await;
    let c = start(config("C", true), false).await;
    let b = start(config("B", true), false).await;

    let token = b.node.issue_pairing_token();
    let options = |token: String| ConnectOptions {
        expected_fingerprint: Some(b.node.fingerprint()),
        pairing_token: Some(token),
    };
    a.node.connect_with(b.node.local_addr(), options(token.clone())).await.unwrap();

    // Второй раз токен уже погашен, и B спрашивает пользователя — тот отказывает.
    let err = c.node.connect_with(b.node.local_addr(), options(token)).await.unwrap_err();
    assert!(matches!(err, NetError::Rejected(_)), "unexpected error: {err:?}");
    assert_eq!(b.node.trust().list().len(), 1, "only the first device may be remembered");
    assert!(!b.codes.lock().unwrap().is_empty(), "the second device must fall back to the code");
}

/// Чужой ключ по адресу из QR-кода: обрываемся, не показав токен.
#[tokio::test]
async fn wrong_fingerprint_stops_before_the_token_is_sent() {
    let a = start(config("A", true), false).await;
    let b = start(config("B", true), false).await;

    let token = b.node.issue_pairing_token();
    let options = ConnectOptions {
        expected_fingerprint: Some("0".repeat(32)),
        pairing_token: Some(token.clone()),
    };
    let err = a.node.connect_with(b.node.local_addr(), options).await.unwrap_err();
    assert!(matches!(err, NetError::FingerprintMismatch), "unexpected error: {err:?}");
    assert!(b.node.trust().list().is_empty());

    // Токен не израсходован: честное подключение всё ещё проходит молча.
    let options = ConnectOptions {
        expected_fingerprint: Some(b.node.fingerprint()),
        pairing_token: Some(token),
    };
    a.node.connect_with(b.node.local_addr(), options).await.unwrap();
    assert!(b.codes.lock().unwrap().is_empty());
}

/// Без токена всё как раньше — сверка кода на обоих устройствах.
#[tokio::test]
async fn pairing_without_a_token_still_asks_both_sides() {
    let a = start(config("A", true), true).await;
    let b = start(config("B", true), true).await;

    a.node.connect(b.node.local_addr()).await.unwrap();
    let (a_codes, b_codes) = (a.codes.lock().unwrap().clone(), b.codes.lock().unwrap().clone());
    assert_eq!(a_codes.len(), 1);
    assert_eq!(a_codes, b_codes, "SAS codes must match on both screens");
}

#[tokio::test]
async fn declined_pairing_is_rejected_and_not_remembered() {
    let a = start(config("A", true), true).await;
    let b = start(config("B", true), false).await;

    let err = a.node.connect(b.node.local_addr()).await.unwrap_err();
    assert!(matches!(err, NetError::Rejected(HandshakeRejectReason::Unpaired)), "{err:?}");
    assert!(a.node.trust().list().is_empty());
    assert!(b.node.trust().list().is_empty());
    assert!(a.node.peers().is_empty());
}

#[tokio::test]
async fn paired_devices_reconnect_without_prompt() {
    let mut a = start(config("A", true), true).await;
    let mut b = start(config("B", true), true).await;
    a.node.connect(b.node.local_addr()).await.unwrap();
    expect_event(&mut b.events, |e| matches!(e, NodeEvent::PeerConnected(_)).then_some(())).await;

    a.node.disconnect(&b.node.device().id).await.unwrap();
    expect_event(&mut a.events, |e| matches!(e, NodeEvent::PeerDisconnected { .. }).then_some(())).await;
    expect_event(&mut b.events, |e| matches!(e, NodeEvent::PeerDisconnected { .. }).then_some(())).await;

    a.node.connect(b.node.local_addr()).await.unwrap();
    assert_eq!(a.codes.lock().unwrap().len(), 1, "no second pairing prompt expected");
    assert_eq!(b.codes.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn unknown_device_is_refused_when_pairing_disabled() {
    let a = start(config("A", true), true).await;
    let b = start(config("B", false), true).await;

    let err = a.node.connect(b.node.local_addr()).await.unwrap_err();
    assert!(matches!(err, NetError::Rejected(HandshakeRejectReason::Unpaired)), "{err:?}");
    assert!(b.codes.lock().unwrap().is_empty(), "B must not even ask its user");
}

#[tokio::test]
async fn duplicate_connection_is_refused_and_original_survives() {
    let a = start(config("A", true), true).await;
    let mut b = start(config("B", true), true).await;
    a.node.connect(b.node.local_addr()).await.unwrap();

    let err = a.node.connect(b.node.local_addr()).await.unwrap_err();
    assert!(matches!(err, NetError::AlreadyConnected(_)), "{err:?}");

    a.node.send(&b.node.device().id, clipboard_text(&a.node, "still here")).await.unwrap();
    expect_event(&mut b.events, |e| matches!(e, NodeEvent::Message { .. }).then_some(())).await;
}

#[tokio::test]
async fn pings_keep_idle_connection_alive() {
    let mut ca = config("A", true);
    let mut cb = config("B", true);
    for c in [&mut ca, &mut cb] {
        c.ping_interval = Duration::from_millis(50);
        c.ping_timeout = Duration::from_millis(300);
    }
    let a = start(ca, true).await;
    let b = start(cb, true).await;
    a.node.connect(b.node.local_addr()).await.unwrap();

    // Втрое дольше таймаута: без PING/PONG соединение бы закрылось.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(a.node.peers().len(), 1);
    assert_eq!(b.node.peers().len(), 1);
}

#[test]
fn identity_and_trust_store_persist() {
    let dir = std::env::temp_dir().join(format!("eco-net-test-{}", std::process::id()));
    let id_path = dir.join("identity.json");
    let first = Identity::load_or_create(&id_path).unwrap();
    let second = Identity::load_or_create(&id_path).unwrap();
    assert_eq!(first.device_id, second.device_id);
    assert_eq!(first.public_key, second.public_key);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&id_path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "private key file must be owner-only");
    }

    let trust_path = dir.join("trust.json");
    let store = TrustStore::open(&trust_path).unwrap();
    store
        .add(eco_net::PairedDevice {
            device_id: first.device_id.clone(),
            name: "X".into(),
            platform: eco_protocol::Platform::Linux,
            public_key: first.public_key.iter().map(|b| format!("{b:02x}")).collect(),
            paired_at: 1,
        })
        .unwrap();
    let reopened = TrustStore::open(&trust_path).unwrap();
    assert!(reopened.find_by_key(&first.public_key).is_some());
    assert!(reopened.has_fingerprint(&first.fingerprint()));
    let _ = std::fs::remove_dir_all(dir);
}

/// Регрессия: приложение перестало читать события (канал переполнен), а
/// пир продолжает слать сообщения — `shutdown` всё равно обязан завершиться.
#[tokio::test]
async fn shutdown_completes_when_app_stops_reading_events() {
    let (ia, ib) = (Identity::generate().unwrap(), Identity::generate().unwrap());
    let paired = |id: &Identity, name: &str| eco_net::PairedDevice {
        device_id: id.device_id.clone(),
        name: name.into(),
        platform: eco_protocol::Platform::Linux,
        public_key: id.public_key.iter().map(|b| format!("{b:02x}")).collect(),
        paired_at: 1,
    };
    // Заранее спаренные — без запросов подтверждения.
    let (ta, tb) = (Arc::new(TrustStore::in_memory()), Arc::new(TrustStore::in_memory()));
    ta.add(paired(&ib, "B")).unwrap();
    tb.add(paired(&ia, "A")).unwrap();

    let mut ca = config("A", false);
    ca.identity = ia;
    ca.trust = ta;
    let mut cb = config("B", false);
    cb.identity = ib;
    cb.trust = tb;
    let (a, _a_events) = Node::start(ca).await.unwrap();
    let (b, _b_events_never_read) = Node::start(cb).await.unwrap();
    a.connect(b.local_addr()).await.unwrap();

    let b_id = b.device().id.clone();
    let flood = {
        let a = a.clone();
        tokio::spawn(async move {
            for i in 0..2_000 {
                if a.send(&b_id, clipboard_text(&a, &format!("msg {i}"))).await.is_err() {
                    break;
                }
            }
        })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;

    timeout(Duration::from_secs(3), b.shutdown()).await.expect("shutdown must not hang");
    // Сессия B закрылась — A это замечает.
    timeout(Duration::from_secs(3), async {
        while !a.peers().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("A must see the disconnect");
    flood.abort();
}
