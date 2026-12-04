//! Отправка: offer → ожидание accept → чанки с управлением потоком →
//! ожидание `complete` по каждому файлу.
//!
//! Управление потоком (credit-based): в полёте не больше `window_bytes`
//! сверх подтверждённого получателем. Медленный диск телефона не переполнит
//! его память, а быстрый получатель не будет ждать лишнего.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use eco_protocol::binary::{encode_file_chunk, FileChunk};
use eco_protocol::{DeviceId, FileCancelReason, FileTransferPayload, TransferId};
use tokio::io::{AsyncReadExt, AsyncSeekExt, BufReader};
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::events::{TransferDirection, TransferEvent};
use crate::manager::{OutCtl, Shared};
use crate::progress::Throttle;

pub(crate) enum Source {
    Path(PathBuf),
    Bytes(Arc<Vec<u8>>),
}

enum Reader {
    File(BufReader<tokio::fs::File>),
    Bytes { data: Arc<Vec<u8>>, pos: usize },
}

impl Reader {
    async fn open(source: &Source, start: u64) -> std::io::Result<Self> {
        Ok(match source {
            Source::Path(p) => {
                let mut f = tokio::fs::File::open(p).await?;
                f.seek(std::io::SeekFrom::Start(start)).await?;
                Reader::File(BufReader::with_capacity(1 << 20, f))
            }
            Source::Bytes(data) => Reader::Bytes { data: data.clone(), pos: start as usize },
        })
    }

    /// Заполняет `buf` целиком (или до конца источника).
    async fn read_chunk(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Reader::File(r) => {
                let mut filled = 0;
                while filled < buf.len() {
                    let n = r.read(&mut buf[filled..]).await?;
                    if n == 0 {
                        break;
                    }
                    filled += n;
                }
                Ok(filled)
            }
            Reader::Bytes { data, pos } => {
                let n = buf.len().min(data.len().saturating_sub(*pos));
                buf[..n].copy_from_slice(&data[*pos..*pos + n]);
                *pos += n;
                Ok(n)
            }
        }
    }
}

struct Failure {
    reason: String,
    notify: Option<FileCancelReason>,
}

impl Failure {
    fn new(reason: impl Into<String>, notify: Option<FileCancelReason>) -> Self {
        Self { reason: reason.into(), notify }
    }
}

pub(crate) async fn run(
    shared: Arc<Shared>,
    peer: DeviceId,
    offer: FileTransferPayload,
    sources: Vec<Source>,
    mut rx: mpsc::Receiver<OutCtl>,
) {
    let transfer_id = offer.transfer_id().clone();
    let result = send(&shared, &peer, offer, &sources, &mut rx).await;
    shared.remove_route(&(peer.clone(), transfer_id.clone()));

    let direction = TransferDirection::Send;
    match result {
        Ok(()) => shared.emit(TransferEvent::Completed { transfer_id, peer, direction }),
        Err(f) => {
            if let Some(reason) = f.notify {
                let _ = shared
                    .send(&peer, FileTransferPayload::Cancel { transfer_id: transfer_id.clone(), reason })
                    .await;
            }
            log::info!("outgoing transfer {transfer_id} failed: {}", f.reason);
            shared.emit(TransferEvent::Failed { transfer_id, peer, direction, reason: f.reason });
        }
    }
}

/// Состояние отправки, общее для обработки управляющих сообщений.
struct State {
    sizes: Vec<u64>,
    sent: Vec<u64>,
    acked: Vec<u64>,
    completed: Vec<Option<bool>>,
    total: u64,
    progress: Throttle,
}

impl State {
    fn in_flight(&self) -> u64 {
        self.sent.iter().sum::<u64>() - self.acked.iter().sum::<u64>()
    }

    fn all_completed(&self) -> bool {
        self.completed.iter().all(Option::is_some)
    }

    /// Применяет управляющее сообщение; `Err` — передачу надо прекратить.
    fn apply(&mut self, ctl: OutCtl, shared: &Shared, peer: &DeviceId, id: &TransferId) -> Result<(), Failure> {
        match ctl {
            OutCtl::Ack { file_index, received } => {
                if let Some(i) = self.index(file_index) {
                    // Подтверждать больше отправленного нельзя — не даём пиру раздуть окно.
                    self.acked[i] = self.acked[i].max(received.min(self.sent[i]));
                }
            }
            OutCtl::Complete { file_index, verified } => {
                if let Some(i) = self.index(file_index) {
                    self.completed[i] = Some(verified);
                    self.acked[i] = self.sent[i];
                    if !verified {
                        return Err(Failure::new(format!("receiver reported hash mismatch for file {i}"), None));
                    }
                }
            }
            OutCtl::Cancel(reason) => return Err(Failure::new(format!("cancelled by peer ({reason:?})"), None)),
            OutCtl::Disconnected => return Err(Failure::new("peer disconnected", None)),
            OutCtl::LocalCancel => return Err(Failure::new("cancelled", Some(FileCancelReason::User))),
            OutCtl::Accept { .. } | OutCtl::Reject(_) => {} // повторные ответы игнорируем
        }
        let done: u64 = self.acked.iter().sum();
        if self.progress.ready(done == self.total) {
            shared.emit(TransferEvent::Progress {
                transfer_id: id.clone(),
                peer: peer.clone(),
                direction: TransferDirection::Send,
                done,
                total: self.total,
            });
        }
        Ok(())
    }

    fn index(&self, file_index: u32) -> Option<usize> {
        let i = file_index as usize;
        (i < self.sizes.len()).then_some(i)
    }
}

async fn send(
    shared: &Shared,
    peer: &DeviceId,
    offer: FileTransferPayload,
    sources: &[Source],
    rx: &mut mpsc::Receiver<OutCtl>,
) -> Result<(), Failure> {
    let FileTransferPayload::Offer { ref transfer_id, ref files, total_size, chunk_size, .. } = offer else {
        unreachable!("run() is always started with an offer");
    };
    let transfer_id = transfer_id.clone();
    let sizes: Vec<u64> = files.iter().map(|f| f.size).collect();
    let cfg = &shared.config;

    shared
        .send(peer, offer.clone())
        .await
        .map_err(|e| Failure::new(format!("failed to send offer: {e}"), None))?;

    // ── ожидание решения ────────────────────────────────────────────────────
    let decision_deadline = cfg.offer_timeout + cfg.idle_timeout;
    let resume_from = timeout(decision_deadline, async {
        loop {
            match rx.recv().await {
                Some(OutCtl::Accept { resume_from }) => return Ok(resume_from),
                Some(OutCtl::Reject(reason)) => return Err(Failure::new(format!("rejected ({reason:?})"), None)),
                Some(OutCtl::Cancel(reason)) => {
                    return Err(Failure::new(format!("cancelled by peer ({reason:?})"), None))
                }
                Some(OutCtl::Disconnected) | None => return Err(Failure::new("peer disconnected", None)),
                Some(OutCtl::LocalCancel) => return Err(Failure::new("cancelled", Some(FileCancelReason::User))),
                Some(_) => continue,
            }
        }
    })
    .await
    .map_err(|_| Failure::new("no answer to offer", Some(FileCancelReason::Timeout)))??;

    let starts: Vec<u64> =
        sizes.iter().enumerate().map(|(i, &s)| resume_from.get(&(i as u32)).copied().unwrap_or(0).min(s)).collect();
    let mut st = State {
        sent: starts.clone(),
        acked: starts.clone(),
        completed: vec![None; sizes.len()],
        sizes,
        total: total_size,
        progress: Throttle::default(),
    };
    shared.emit(TransferEvent::Started {
        transfer_id: transfer_id.clone(),
        peer: peer.clone(),
        direction: TransferDirection::Send,
        total: total_size,
        resumed_bytes: starts.iter().sum(),
    });

    // ── чанки ────────────────────────────────────────────────────────────────
    let mut buf = vec![0u8; chunk_size as usize];
    let mut last_activity = Instant::now();
    for (i, source) in sources.iter().enumerate() {
        let size = st.sizes[i];
        let mut offset = starts[i];
        if offset >= size {
            continue;
        }
        let mut reader = Reader::open(source, offset)
            .await
            .map_err(|e| Failure::new(format!("cannot read file {i}: {e}"), Some(FileCancelReason::IoError)))?;

        while offset < size {
            // Сначала разбираем всё, что уже пришло (ack/cancel), без ожидания.
            while let Ok(ctl) = rx.try_recv() {
                st.apply(ctl, shared, peer, &transfer_id)?;
                last_activity = Instant::now();
            }
            // Окно исчерпано — ждём подтверждений.
            while st.in_flight() >= cfg.window_bytes {
                let left = cfg.idle_timeout.saturating_sub(last_activity.elapsed());
                match timeout(left, rx.recv()).await {
                    Ok(Some(ctl)) => {
                        st.apply(ctl, shared, peer, &transfer_id)?;
                        last_activity = Instant::now();
                    }
                    Ok(None) => return Err(Failure::new("transfer manager dropped", None)),
                    Err(_) => return Err(Failure::new("receiver stopped acknowledging", Some(FileCancelReason::Timeout))),
                }
            }

            let want = (size - offset).min(chunk_size as u64) as usize;
            let n = reader
                .read_chunk(&mut buf[..want])
                .await
                .map_err(|e| Failure::new(format!("read error in file {i}: {e}"), Some(FileCancelReason::IoError)))?;
            if n == 0 {
                return Err(Failure::new(format!("file {i} shrank while sending"), Some(FileCancelReason::IoError)));
            }
            let frame = encode_file_chunk(&FileChunk {
                transfer_id: transfer_id.clone(),
                file_index: i as u32,
                offset,
                data: &buf[..n],
            });
            shared
                .node
                .send_raw(peer, frame)
                .await
                .map_err(|e| Failure::new(format!("send failed: {e}"), None))?;
            offset += n as u64;
            st.sent[i] = offset;
        }
    }

    // ── ожидание проверки хешей получателем ────────────────────────────────
    while !st.all_completed() {
        match timeout(cfg.idle_timeout, rx.recv()).await {
            Ok(Some(ctl)) => st.apply(ctl, shared, peer, &transfer_id)?,
            Ok(None) => return Err(Failure::new("transfer manager dropped", None)),
            Err(_) => return Err(Failure::new("no completion from receiver", Some(FileCancelReason::Timeout))),
        }
    }
    Ok(())
}
