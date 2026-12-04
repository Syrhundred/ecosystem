//! Приём: accept (с докачкой) → чанки → потоковая проверка SHA-256 →
//! атомарное переименование `.part` в итоговое имя.
//!
//! Недокачанные файлы лежат в `<каталог>/.eco-partial/<sha256>.part`. Ключ —
//! хеш содержимого, поэтому повторная отправка того же файла (даже новой
//! передачей, после обрыва или перезапуска) продолжится с места остановки.
//! Префикс `.part` перехешируется при старте: доверять ему без проверки нельзя.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use eco_protocol::{Body, FileCancelReason, FileMeta, FileTransferPayload, MessageId, Sha256Hex};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncSeekExt, AsyncWriteExt, BufWriter};
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::events::{Destination, IncomingOffer, TransferDirection, TransferEvent};
use crate::files::{hash_prefix, reserve_unique_path};
use crate::manager::{InCtl, Shared};
use crate::progress::Throttle;

const PARTIAL_DIR: &str = ".eco-partial";

enum Writer {
    Disk { file: BufWriter<tokio::fs::File>, part: PathBuf },
    Memory(Vec<u8>),
}

struct Sink {
    meta: FileMeta,
    received: u64,
    last_ack: u64,
    hasher: Sha256,
    writer: Option<Writer>,
    done: bool,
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

fn io_failure(context: &str) -> impl Fn(std::io::Error) -> Failure + '_ {
    move |e| Failure::new(format!("{context}: {e}"), Some(FileCancelReason::IoError))
}

pub(crate) async fn run(
    shared: Arc<Shared>,
    offer: IncomingOffer,
    offer_message: MessageId,
    chunk_size: u32,
    destination: Destination,
    mut rx: mpsc::Receiver<InCtl>,
) {
    let (peer, transfer_id) = (offer.from.clone(), offer.transfer_id.clone());
    let result = receive(&shared, &offer, &offer_message, chunk_size, destination, &mut rx).await;
    shared.remove_route(&(peer.clone(), transfer_id.clone()));

    let direction = TransferDirection::Receive;
    match result {
        Ok(()) => shared.emit(TransferEvent::Completed { transfer_id, peer, direction }),
        Err(f) => {
            if let Some(reason) = f.notify {
                let _ = shared
                    .send(&peer, FileTransferPayload::Cancel { transfer_id: transfer_id.clone(), reason })
                    .await;
            }
            log::info!("incoming transfer {transfer_id} failed: {}", f.reason);
            shared.emit(TransferEvent::Failed { transfer_id, peer, direction, reason: f.reason });
        }
    }
}

async fn receive(
    shared: &Shared,
    offer: &IncomingOffer,
    offer_message: &MessageId,
    chunk_size: u32,
    destination: Destination,
    rx: &mut mpsc::Receiver<InCtl>,
) -> Result<(), Failure> {
    let peer = &offer.from;
    let transfer_id = &offer.transfer_id;
    let cfg = &shared.config;

    // ── подготовка приёмников (с докачкой для диска) ────────────────────────
    let mut sinks = Vec::with_capacity(offer.files.len());
    let dir = match &destination {
        Destination::Directory(dir) => {
            let partial = dir.join(PARTIAL_DIR);
            tokio::fs::create_dir_all(&partial).await.map_err(io_failure("cannot create download dir"))?;
            Some(dir.clone())
        }
        Destination::Memory => None,
    };
    let mut seen_hashes = HashSet::new();
    for meta in &offer.files {
        let (writer, received, hasher) = match &dir {
            Some(dir) => {
                // Одинаковые файлы в одном предложении не должны делить .part.
                let part_name = if seen_hashes.insert(meta.sha256.clone()) {
                    format!("{}.part", meta.sha256)
                } else {
                    format!("{}-{}.part", meta.sha256, meta.index)
                };
                let part = dir.join(PARTIAL_DIR).join(part_name);
                open_part(&part, meta.size).await?
            }
            None => (Writer::Memory(Vec::with_capacity(meta.size as usize)), 0, Sha256::new()),
        };
        sinks.push(Sink { meta: meta.clone(), received, last_ack: received, hasher, writer: Some(writer), done: false });
    }

    let resume_from: BTreeMap<u32, u64> =
        sinks.iter().filter(|s| s.received > 0).map(|s| (s.meta.index, s.received)).collect();
    let resumed: u64 = resume_from.values().sum();
    let accept = FileTransferPayload::Accept {
        transfer_id: transfer_id.clone(),
        resume_from: (!resume_from.is_empty()).then_some(resume_from),
    };
    shared
        .node
        .reply(peer, offer_message, Body::FileTransfer(accept))
        .await
        .map_err(|e| Failure::new(format!("failed to accept: {e}"), None))?;
    shared.emit(TransferEvent::Started {
        transfer_id: transfer_id.clone(),
        peer: peer.clone(),
        direction: TransferDirection::Receive,
        total: offer.total_size,
        resumed_bytes: resumed,
    });

    let mut in_memory = BTreeMap::new();
    let mut total_received = resumed;
    let mut progress = Throttle::default();

    // Пустые и уже полностью докачанные файлы завершаем сразу.
    for sink in sinks.iter_mut().filter(|s| s.received == s.meta.size) {
        finalize(shared, offer, sink, dir.as_ref(), &mut in_memory).await?;
    }

    // ── приём чанков ─────────────────────────────────────────────────────────
    while !sinks.iter().all(|s| s.done) {
        let ctl = match timeout(cfg.idle_timeout, rx.recv()).await {
            Ok(Some(ctl)) => ctl,
            Ok(None) => return Err(Failure::new("transfer manager dropped", None)),
            Err(_) => return Err(Failure::new("sender went silent", Some(FileCancelReason::Timeout))),
        };
        let (file_index, offset, data) = match ctl {
            InCtl::Chunk { file_index, offset, data } => (file_index, offset, data),
            InCtl::Cancel(reason) => return Err(Failure::new(format!("cancelled by peer ({reason:?})"), None)),
            InCtl::Disconnected => return Err(Failure::new("peer disconnected", None)),
            InCtl::LocalCancel => return Err(Failure::new("cancelled", Some(FileCancelReason::User))),
        };

        let sink = sinks
            .get_mut(file_index as usize)
            .filter(|s| !s.done)
            .ok_or_else(|| Failure::new(format!("chunk for invalid file {file_index}"), Some(FileCancelReason::IoError)))?;
        // Чанки файла идут строго подряд: offset обязан совпасть с принятым.
        if offset != sink.received
            || data.len() > chunk_size as usize
            || offset + data.len() as u64 > sink.meta.size
        {
            return Err(Failure::new(
                format!("unexpected chunk: file {file_index} offset {offset} len {}", data.len()),
                Some(FileCancelReason::IoError),
            ));
        }

        sink.hasher.update(&data);
        match sink.writer.as_mut().expect("present until finalize") {
            Writer::Disk { file, .. } => file.write_all(&data).await.map_err(io_failure("write failed"))?,
            Writer::Memory(buf) => buf.extend_from_slice(&data),
        }
        sink.received += data.len() as u64;
        total_received += data.len() as u64;

        let file_done = sink.received == sink.meta.size;
        if file_done || sink.received - sink.last_ack >= cfg.ack_every_bytes {
            // Подтверждаем только то, что реально ушло в ОС.
            if let Some(Writer::Disk { file, .. }) = sink.writer.as_mut() {
                file.flush().await.map_err(io_failure("flush failed"))?;
            }
            sink.last_ack = sink.received;
            let ack = FileTransferPayload::Ack { transfer_id: transfer_id.clone(), file_index, received: sink.received };
            shared.send(peer, ack).await.map_err(|e| Failure::new(format!("ack failed: {e}"), None))?;
        }
        if progress.ready(total_received == offer.total_size) {
            shared.emit(TransferEvent::Progress {
                transfer_id: transfer_id.clone(),
                peer: peer.clone(),
                direction: TransferDirection::Receive,
                done: total_received,
                total: offer.total_size,
            });
        }
        if file_done {
            finalize(shared, offer, sink, dir.as_ref(), &mut in_memory).await?;
        }
    }

    if dir.is_none() {
        shared.emit(TransferEvent::ReceivedInMemory {
            transfer_id: transfer_id.clone(),
            peer: peer.clone(),
            files: in_memory,
        });
    }
    Ok(())
}

/// Открывает `.part` для дозаписи; возвращает уже принятый объём и хешер,
/// прогретый существующим префиксом.
async fn open_part(part: &PathBuf, size: u64) -> Result<(Writer, u64, Sha256), Failure> {
    let existing = match tokio::fs::metadata(part).await {
        Ok(m) if m.len() <= size => m.len(),
        _ => 0, // нет файла или он длиннее ожидаемого — начинаем заново
    };
    let hasher = if existing > 0 {
        hash_prefix(part.clone(), existing).await.map_err(io_failure("cannot read partial file"))?
    } else {
        Sha256::new()
    };
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(part)
        .await
        .map_err(io_failure("cannot open partial file"))?;
    file.set_len(existing).await.map_err(io_failure("cannot truncate partial file"))?;
    file.seek(std::io::SeekFrom::End(0)).await.map_err(io_failure("seek failed"))?;
    Ok((Writer::Disk { file: BufWriter::with_capacity(1 << 20, file), part: part.clone() }, existing, hasher))
}

async fn finalize(
    shared: &Shared,
    offer: &IncomingOffer,
    sink: &mut Sink,
    dir: Option<&PathBuf>,
    in_memory: &mut BTreeMap<u32, Vec<u8>>,
) -> Result<(), Failure> {
    sink.done = true;
    let digest = Sha256Hex::from_digest(&std::mem::take(&mut sink.hasher).finalize());
    let verified = digest == sink.meta.sha256;
    let index = sink.meta.index;

    match sink.writer.take().expect("finalized once") {
        Writer::Disk { mut file, part } => {
            file.flush().await.map_err(io_failure("flush failed"))?;
            file.get_mut().sync_all().await.map_err(io_failure("fsync failed"))?;
            drop(file);
            if verified {
                let dir = dir.expect("disk writer implies directory");
                let target = reserve_unique_path(dir, &sink.meta.name).await.map_err(io_failure("cannot create file"))?;
                tokio::fs::rename(&part, &target).await.map_err(io_failure("cannot move file into place"))?;
                shared.emit(TransferEvent::FileSaved {
                    transfer_id: offer.transfer_id.clone(),
                    peer: offer.from.clone(),
                    file_index: index,
                    path: target,
                });
            } else {
                // Битые данные для докачки не годятся.
                let _ = tokio::fs::remove_file(&part).await;
            }
        }
        Writer::Memory(bytes) => {
            if verified {
                in_memory.insert(index, bytes);
            }
        }
    }

    let complete = FileTransferPayload::Complete { transfer_id: offer.transfer_id.clone(), file_index: index, verified };
    shared.send(&offer.from, complete).await.map_err(|e| Failure::new(format!("complete failed: {e}"), None))?;
    if verified {
        Ok(())
    } else {
        Err(Failure::new(format!("SHA-256 mismatch in file {index}"), Some(FileCancelReason::HashMismatch)))
    }
}
