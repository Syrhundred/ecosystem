//! Интеграционные тесты передачи файлов между двумя узлами на loopback.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use eco_net::{Identity, Node, NodeConfig, NodeEvent};
use eco_protocol::binary::{encode_file_chunk, FileChunk};
use eco_protocol::hash::sha256_hex;
use eco_protocol::{Body, FileMeta, FileRejectReason, FileTransferPayload, FileTransferPurpose, TransferId};
use eco_transfer::{Destination, InMemoryFile, TransferConfig, TransferDirection, TransferEvent, TransferManager};
use tokio::sync::mpsc;
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(20);

struct Peer {
    node: Node,
    transfers: TransferManager,
    /// События передач (Offered, Progress, …).
    events: mpsc::UnboundedReceiver<TransferEvent>,
    /// События узла, не забранные менеджером передач.
    node_events: mpsc::UnboundedReceiver<NodeEvent>,
}

async fn peer(name: &str) -> Peer {
    let mut config = NodeConfig::new(Identity::generate().unwrap(), name);
    config.listen_addr = SocketAddr::from(([127, 0, 0, 1], 0));
    config.discovery = false;
    config.auto_connect = false;
    let (node, mut raw) = Node::start(config).await.unwrap();
    let (transfers, events) = TransferManager::new(node.clone(), TransferConfig::default());

    let (tx, node_events) = mpsc::unbounded_channel();
    let (n, t) = (node.clone(), transfers.clone());
    tokio::spawn(async move {
        while let Some(ev) = raw.recv().await {
            let Some(ev) = t.handle_event(ev).await else { continue };
            if let NodeEvent::PairingRequested(req) = &ev {
                n.respond_pairing(req.id, true);
            }
            let _ = tx.send(ev);
        }
    });
    Peer { node, transfers, events, node_events }
}

async fn connected_pair() -> (Peer, Peer) {
    let a = peer("A").await;
    let mut b = peer("B").await;
    a.node.connect(b.node.local_addr()).await.unwrap();
    wait_for(&mut b.node_events, |e| matches!(e, NodeEvent::PeerConnected(_)).then_some(())).await;
    (a, b)
}

async fn wait_for<E, T>(rx: &mut mpsc::UnboundedReceiver<E>, mut pick: impl FnMut(E) -> Option<T>) -> T {
    timeout(WAIT, async {
        loop {
            if let Some(v) = pick(rx.recv().await.expect("channel closed")) {
                return v;
            }
        }
    })
    .await
    .expect("timed out")
}

fn temp_dir(label: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "eco-transfer-{}-{}-{label}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Детерминированные «случайные» байты (xorshift) — сжатие не поможет.
fn pseudo_random(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn write_file(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, data).unwrap();
    p
}

/// Ждёт Completed/Failed для передачи; возвращает `Ok(события до конца)` или `Err(причина)`.
async fn outcome(rx: &mut mpsc::UnboundedReceiver<TransferEvent>, id: &TransferId) -> Result<Vec<TransferEvent>, String> {
    let mut seen = Vec::new();
    timeout(WAIT, async {
        loop {
            let ev = rx.recv().await.expect("closed");
            match &ev {
                TransferEvent::Completed { transfer_id, .. } if transfer_id == id => return Ok(seen),
                TransferEvent::Failed { transfer_id, reason, .. } if transfer_id == id => return Err(reason.clone()),
                _ => seen.push(ev),
            }
        }
    })
    .await
    .expect("timed out waiting for transfer outcome")
}

#[tokio::test]
async fn files_of_various_sizes_arrive_intact() {
    let (mut a, mut b) = connected_pair().await;
    let src = temp_dir("src");
    let dst = temp_dir("dst");

    // 12 MB > окна в 4 MB — без подтверждений передача бы встала.
    let payloads = [
        ("empty.txt", Vec::new()),
        ("one.bin", vec![42]),
        ("medium.bin", pseudo_random(300_000, 1)),
        ("large.bin", pseudo_random(12 * 1024 * 1024 + 123, 2)),
    ];
    let paths: Vec<_> = payloads.iter().map(|(n, d)| write_file(&src, n, d)).collect();

    let id = a.transfers.send_files(&b.node.device().id, &paths).await.unwrap();
    let offer = wait_for(&mut b.events, |e| match e {
        TransferEvent::Offered(o) => Some(o),
        _ => None,
    })
    .await;
    assert_eq!(offer.transfer_id, id);
    assert_eq!(offer.files.len(), 4);
    b.transfers.accept(&offer.from, &id, Destination::Directory(dst.clone())).await.unwrap();

    let received = outcome(&mut b.events, &id).await.unwrap();
    let sent = outcome(&mut a.events, &id).await.unwrap();

    let saved: Vec<PathBuf> = received
        .into_iter()
        .filter_map(|e| match e {
            TransferEvent::FileSaved { path, .. } => Some(path),
            _ => None,
        })
        .collect();
    assert_eq!(saved.len(), 4);
    for (name, data) in &payloads {
        assert_eq!(&std::fs::read(dst.join(name)).unwrap(), data, "{name}");
    }
    // Отправитель видел прогресс, закончившийся на 100%.
    let last = sent.iter().rev().find_map(|e| match e {
        TransferEvent::Progress { done, total, direction: TransferDirection::Send, .. } => Some((*done, *total)),
        _ => None,
    });
    let total: u64 = payloads.iter().map(|(_, d)| d.len() as u64).sum();
    assert_eq!(last, Some((total, total)));
    // Временных файлов не осталось.
    assert_eq!(std::fs::read_dir(dst.join(".eco-partial")).unwrap().count(), 0);
}

#[tokio::test]
async fn rejected_offer_fails_on_sender() {
    let (mut a, mut b) = connected_pair().await;
    let src = temp_dir("src");
    let path = write_file(&src, "x.txt", b"hello");

    let id = a.transfers.send_files(&b.node.device().id, &[path]).await.unwrap();
    let offer = wait_for(&mut b.events, |e| match e {
        TransferEvent::Offered(o) => Some(o),
        _ => None,
    })
    .await;
    b.transfers.reject(&offer.from, &id, FileRejectReason::Declined).await.unwrap();

    let reason = outcome(&mut a.events, &id).await.unwrap_err();
    assert!(reason.contains("rejected"), "{reason}");
}

#[tokio::test]
async fn in_memory_transfer_for_clipboard() {
    let (a, mut b) = connected_pair().await;
    let png = pseudo_random(1_500_000, 3);
    let id = TransferId::random();
    a.transfers
        .send_in_memory(
            &b.node.device().id,
            id.clone(),
            FileTransferPurpose::Clipboard,
            vec![InMemoryFile { name: "clipboard.png".into(), mime: "image/png".into(), bytes: png.clone() }],
        )
        .await
        .unwrap();

    let offer = wait_for(&mut b.events, |e| match e {
        TransferEvent::Offered(o) => Some(o),
        _ => None,
    })
    .await;
    assert_eq!(offer.purpose, FileTransferPurpose::Clipboard);
    b.transfers.accept(&offer.from, &id, Destination::Memory).await.unwrap();

    let events = outcome(&mut b.events, &id).await.unwrap();
    let files = events
        .into_iter()
        .find_map(|e| match e {
            TransferEvent::ReceivedInMemory { files, .. } => Some(files),
            _ => None,
        })
        .unwrap();
    assert_eq!(files[&0], png);
}

#[tokio::test]
async fn interrupted_download_resumes_from_partial_file() {
    let (mut a, mut b) = connected_pair().await;
    let src = temp_dir("src");
    let dst = temp_dir("dst");
    let data = pseudo_random(8 * 1024 * 1024, 4);
    let path = write_file(&src, "video.mp4", &data);

    // Имитируем обрыв: у получателя уже есть первые 5 MB.
    let prefix = 5 * 1024 * 1024;
    std::fs::create_dir_all(dst.join(".eco-partial")).unwrap();
    std::fs::write(dst.join(".eco-partial").join(format!("{}.part", sha256_hex(&data))), &data[..prefix]).unwrap();

    let id = a.transfers.send_files(&b.node.device().id, &[path]).await.unwrap();
    let offer = wait_for(&mut b.events, |e| match e {
        TransferEvent::Offered(o) => Some(o),
        _ => None,
    })
    .await;
    b.transfers.accept(&offer.from, &id, Destination::Directory(dst.clone())).await.unwrap();

    let sent = outcome(&mut a.events, &id).await.unwrap();
    outcome(&mut b.events, &id).await.unwrap();
    let resumed = sent.iter().find_map(|e| match e {
        TransferEvent::Started { resumed_bytes, .. } => Some(*resumed_bytes),
        _ => None,
    });
    assert_eq!(resumed, Some(prefix as u64), "sender must skip the bytes the receiver already has");
    assert_eq!(std::fs::read(dst.join("video.mp4")).unwrap(), data);
}

#[tokio::test]
async fn corrupted_partial_file_is_detected() {
    let (mut a, mut b) = connected_pair().await;
    let src = temp_dir("src");
    let dst = temp_dir("dst");
    let data = pseudo_random(2 * 1024 * 1024, 5);
    let path = write_file(&src, "doc.pdf", &data);

    // Префикс нужной длины, но с другим содержимым: итоговый хеш не сойдётся.
    std::fs::create_dir_all(dst.join(".eco-partial")).unwrap();
    let part = dst.join(".eco-partial").join(format!("{}.part", sha256_hex(&data)));
    std::fs::write(&part, vec![0u8; 1024 * 1024]).unwrap();

    let id = a.transfers.send_files(&b.node.device().id, &[path]).await.unwrap();
    let offer = wait_for(&mut b.events, |e| match e {
        TransferEvent::Offered(o) => Some(o),
        _ => None,
    })
    .await;
    b.transfers.accept(&offer.from, &id, Destination::Directory(dst.clone())).await.unwrap();

    let err = outcome(&mut b.events, &id).await.unwrap_err();
    assert!(err.contains("SHA-256"), "{err}");
    assert!(outcome(&mut a.events, &id).await.is_err());
    assert!(!dst.join("doc.pdf").exists(), "unverified data must never appear under the final name");
    assert!(!part.exists(), "corrupted partial file must be discarded");
}

#[tokio::test]
async fn receiver_cancel_stops_sender() {
    let (mut a, mut b) = connected_pair().await;
    let src = temp_dir("src");
    let dst = temp_dir("dst");
    let path = write_file(&src, "big.bin", &pseudo_random(20 * 1024 * 1024, 6));

    let id = a.transfers.send_files(&b.node.device().id, &[path]).await.unwrap();
    let offer = wait_for(&mut b.events, |e| match e {
        TransferEvent::Offered(o) => Some(o),
        _ => None,
    })
    .await;
    b.transfers.accept(&offer.from, &id, Destination::Directory(dst.clone())).await.unwrap();
    b.transfers.cancel(&offer.from, &id).await.unwrap();

    let reason = outcome(&mut a.events, &id).await.unwrap_err();
    assert!(reason.contains("cancelled by peer"), "{reason}");
    assert!(outcome(&mut b.events, &id).await.is_err());
    assert!(!dst.join("big.bin").exists());
}

#[tokio::test]
async fn name_collisions_get_numbered() {
    let (a, mut b) = connected_pair().await;
    let src = temp_dir("src");
    let dst = temp_dir("dst");
    std::fs::write(dst.join("notes.txt"), b"existing").unwrap();
    let path = write_file(&src, "notes.txt", b"new content");

    let id = a.transfers.send_files(&b.node.device().id, &[path]).await.unwrap();
    let offer = wait_for(&mut b.events, |e| match e {
        TransferEvent::Offered(o) => Some(o),
        _ => None,
    })
    .await;
    b.transfers.accept(&offer.from, &id, Destination::Directory(dst.clone())).await.unwrap();
    outcome(&mut b.events, &id).await.unwrap();

    assert_eq!(std::fs::read(dst.join("notes.txt")).unwrap(), b"existing");
    assert_eq!(std::fs::read(dst.join("notes (1).txt")).unwrap(), b"new content");
}

/// «Злой» отправитель, говорящий на протоколе напрямую через Node.
#[tokio::test]
async fn hostile_file_name_stays_inside_download_dir() {
    let (a, mut b) = connected_pair().await;
    let dst = temp_dir("dst");
    let data = b"pwned".to_vec();
    let id = TransferId::random();
    let to = b.node.device().id.clone();

    let offer = FileTransferPayload::Offer {
        transfer_id: id.clone(),
        purpose: FileTransferPurpose::File,
        files: vec![FileMeta {
            index: 0,
            name: "../../.bashrc".into(),
            size: data.len() as u64,
            mime: "text/plain".into(),
            sha256: sha256_hex(&data),
            modified_at: None,
        }],
        total_size: data.len() as u64,
        chunk_size: 1024,
    };
    a.node.send(&to, Body::FileTransfer(offer)).await.unwrap();
    let offer = wait_for(&mut b.events, |e| match e {
        TransferEvent::Offered(o) => Some(o),
        _ => None,
    })
    .await;
    b.transfers.accept(&offer.from, &id, Destination::Directory(dst.clone())).await.unwrap();

    tokio::time::sleep(Duration::from_millis(200)).await; // ждём accept
    let chunk = encode_file_chunk(&FileChunk { transfer_id: id.clone(), file_index: 0, offset: 0, data: &data });
    a.node.send_raw(&to, chunk).await.unwrap();

    let saved = outcome(&mut b.events, &id)
        .await
        .unwrap()
        .into_iter()
        .find_map(|e| match e {
            TransferEvent::FileSaved { path, .. } => Some(path),
            _ => None,
        })
        .unwrap();
    assert_eq!(saved, dst.join(".bashrc"));
    assert!(saved.starts_with(&dst));
}

#[tokio::test]
async fn malformed_offer_is_answered_with_error() {
    let (a, mut b) = connected_pair().await;
    let mut a_events = a.node_events;
    let to = b.node.device().id.clone();

    // totalSize не равен сумме размеров.
    let offer = FileTransferPayload::Offer {
        transfer_id: TransferId::random(),
        purpose: FileTransferPurpose::File,
        files: vec![FileMeta {
            index: 0,
            name: "a".into(),
            size: 10,
            mime: "text/plain".into(),
            sha256: sha256_hex(b"x"),
            modified_at: None,
        }],
        total_size: 999,
        chunk_size: 1024,
    };
    a.node.send(&to, Body::FileTransfer(offer)).await.unwrap();

    let message = wait_for(&mut a_events, |e| match e {
        NodeEvent::Message { message, .. } => Some(message),
        _ => None,
    })
    .await;
    assert!(matches!(message.body, Body::Error(ref e) if e.message.contains("totalSize")), "{message:?}");
    assert!(b.events.try_recv().is_err(), "no Offered event for an invalid offer");
}
