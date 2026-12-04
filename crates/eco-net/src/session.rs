//! Жизненный цикл одного соединения:
//!
//! 1. Noise XX (`channel.rs`) — теперь известен статический ключ пира.
//! 2. Прикладной хендшейк: HANDSHAKE → HANDSHAKE_ACK, проверка доверия
//!    (ключ ↔ DeviceId из trust store) или спаривание по коду.
//! 3. Основной цикл: входящие фреймы, исходящие команды, PING/PONG.
//!
//! Инициатор отправляет HANDSHAKE сразу после Noise и ждёт *одновременно*
//! решения своего пользователя и ACK пира. Благодаря этому коды спаривания
//! появляются на обоих экранах одновременно, а не по очереди.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use eco_protocol::binary::{decode_frame, encode_json_frame, Frame};
use eco_protocol::pairing::pairing_code;
use eco_protocol::{
    messages::now_ms, Body, ErrorCode, ErrorPayload, HandshakeAckPayload, HandshakePayload,
    HandshakeRejectReason, Message, MessageId, PingPayload, PongPayload, VersionRange,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;

use crate::channel::{Incoming, SecureChannel};
use crate::error::{NetError, Result};
use crate::events::{Direction, NodeEvent, PairingRequest, PeerInfo};
use crate::identity::key_fingerprint;
use crate::node::{ConnectOptions, Inner};
use crate::pairing::PAIRING_TIMEOUT;
use crate::trust::PairedDevice;

/// Таймаут каждой фазы хендшейка, не зависящей от пользователя.
pub(crate) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) enum SessionCommand {
    Send { body: Body, reply_to: Option<MessageId> },
    /// Готовый логический фрейм (FILE_CHUNK).
    SendRaw(Vec<u8>),
    Close,
}

pub(crate) struct Established<T> {
    pub channel: SecureChannel<T>,
    pub peer: PeerInfo,
}

// ─── Инициатор ───────────────────────────────────────────────────────────────

pub(crate) async fn establish_outbound<T: AsyncRead + AsyncWrite + Unpin>(
    inner: &Inner,
    ws: WebSocketStream<T>,
    addr: SocketAddr,
    name_hint: Option<String>,
    options: ConnectOptions,
) -> Result<Established<T>> {
    let mut ch = timeout(HANDSHAKE_TIMEOUT, SecureChannel::initiator(ws, &inner.identity))
        .await
        .map_err(|_| NetError::Timeout("Noise handshake"))??;

    let remote_key = *ch.remote_static();
    reject_self(inner, &remote_key)?;
    let fingerprint = key_fingerprint(&remote_key);
    // Отпечаток из QR-кода проверяем до всего остального: по адресу мог
    // ответить не тот, кому мы собирались показать токен.
    if let Some(expected) = &options.expected_fingerprint {
        if expected != &fingerprint {
            ch.close().await;
            return Err(NetError::FingerprintMismatch);
        }
    }
    let trusted = inner.trust.find_by_key(&remote_key);
    if trusted.is_none() && !inner.allow_pairing {
        ch.close().await;
        return Err(NetError::Unpaired);
    }
    // Токен имеет смысл только вместе со сверенным отпечатком (см. ConnectOptions).
    let pairing_token = options.expected_fingerprint.as_ref().and(options.pairing_token.clone());

    let hello = Message::new(
        inner.identity.device_id.clone(),
        Body::Handshake(HandshakePayload {
            device: inner.local_device.clone(),
            protocol: VersionRange::SUPPORTED,
            capabilities: inner.capabilities.clone(),
            pairing_token: pairing_token.clone(),
        }),
    );
    ch.send(&encode_json_frame(&hello)).await?;

    let code = pairing_code(ch.handshake_hash());
    let asks_user = trusted.is_none() && pairing_token.is_none();
    let local_decision = async {
        if !asks_user {
            return Ok(());
        }
        let request = PairingRequest {
            id: 0,
            code,
            direction: Direction::Outbound,
            addr,
            fingerprint: fingerprint.clone(),
            device: None,
            name_hint,
        };
        if inner.pairing.ask(&inner.events, request).await {
            Ok(())
        } else {
            Err(NetError::PairingDeclined)
        }
    };
    let ack_wait = if asks_user { PAIRING_TIMEOUT + HANDSHAKE_TIMEOUT } else { HANDSHAKE_TIMEOUT };
    let recv_ack = async {
        timeout(ack_wait, ch.recv()).await.map_err(|_| NetError::Timeout("HANDSHAKE_ACK"))?
    };

    // try_join прерывает второе ожидание, как только одно завершилось ошибкой
    // (пользователь отказался или пир закрыл соединение).
    let frame = match tokio::try_join!(local_decision, recv_ack) {
        Ok(((), frame)) => frame,
        Err(e) => {
            ch.close().await;
            return Err(e);
        }
    };

    let ack = expect_json(&frame)?;
    if ack.reply_to.as_ref() != Some(&hello.id) {
        return Err(NetError::Protocol("HANDSHAKE_ACK does not reply to our HANDSHAKE".into()));
    }
    let (device, protocol, capabilities) = match ack.body {
        Body::HandshakeAck(HandshakeAckPayload::Accepted { device, protocol, capabilities, .. }) => {
            (device, protocol, capabilities)
        }
        Body::HandshakeAck(HandshakeAckPayload::Rejected { reason, .. }) => {
            return Err(NetError::Rejected(reason))
        }
        Body::Error(e) => return Err(NetError::Protocol(format!("peer error: {}", e.message))),
        _ => return Err(NetError::Protocol(format!("expected HANDSHAKE_ACK, got {}", ack.type_name()))),
    };
    if ack.from != device.id {
        return Err(NetError::Protocol("envelope `from` differs from device.id".into()));
    }
    let supported = VersionRange::SUPPORTED;
    if !(supported.min..=supported.max).contains(&protocol) {
        return Err(NetError::Protocol(format!("peer chose unsupported protocol version {protocol}")));
    }

    match trusted {
        Some(t) if t.device_id != device.id => {
            return Err(NetError::Protocol("device id does not match the paired key".into()))
        }
        Some(_) => {}
        None => remember(inner, &device, &remote_key)?,
    }

    Ok(Established {
        channel: ch,
        peer: PeerInfo { device, capabilities, protocol, addr, direction: Direction::Outbound, fingerprint },
    })
}

// ─── Ответчик ────────────────────────────────────────────────────────────────

pub(crate) async fn establish_inbound<T: AsyncRead + AsyncWrite + Unpin>(
    inner: &Inner,
    ws: WebSocketStream<T>,
    addr: SocketAddr,
) -> Result<Established<T>> {
    let mut ch = timeout(HANDSHAKE_TIMEOUT, SecureChannel::responder(ws, &inner.identity))
        .await
        .map_err(|_| NetError::Timeout("Noise handshake"))??;

    let remote_key = *ch.remote_static();
    reject_self(inner, &remote_key)?;
    let fingerprint = key_fingerprint(&remote_key);

    let frame = timeout(HANDSHAKE_TIMEOUT, ch.recv()).await.map_err(|_| NetError::Timeout("HANDSHAKE"))??;
    let hello = expect_json(&frame)?;
    let Body::Handshake(HandshakePayload { device, protocol: range, capabilities, pairing_token }) = hello.body else {
        return Err(NetError::Protocol(format!("expected HANDSHAKE, got {}", hello.type_name())));
    };
    if hello.from != device.id {
        return Err(NetError::Protocol("envelope `from` differs from device.id".into()));
    }

    let reject = |reason, protocol| {
        Message::new(
            inner.identity.device_id.clone(),
            Body::HandshakeAck(HandshakeAckPayload::Rejected { accepted: Default::default(), reason, protocol }),
        )
        .reply_to(&hello.id)
    };

    let Some(version) = VersionRange::SUPPORTED.negotiate(range) else {
        let _ = ch.send(&encode_json_frame(&reject(HandshakeRejectReason::VersionMismatch, Some(VersionRange::SUPPORTED)))).await;
        ch.close().await;
        return Err(NetError::Protocol(format!("no common protocol version with {range:?}")));
    };

    let trusted = inner.trust.find_by_key(&remote_key);
    let verdict: Result<()> = match &trusted {
        Some(t) if t.device_id == device.id => Ok(()),
        Some(_) => Err(NetError::Protocol("device id does not match the paired key".into())),
        None if !inner.allow_pairing => Err(NetError::Unpaired),
        // Токен из QR-кода доказывает, что по ту сторону тот же человек,
        // который смотрит на наш экран: спрашивать его ещё раз не о чем.
        None if pairing_token.as_deref().is_some_and(|t| inner.pairing_tokens.redeem(t)) => {
            let paired = remember(inner, &device, &remote_key);
            if paired.is_ok() {
                let _ = inner.events.send(NodeEvent::PairedByToken { device: device.clone() }).await;
            }
            paired
        }
        None => {
            let request = PairingRequest {
                id: 0,
                code: pairing_code(ch.handshake_hash()),
                direction: Direction::Inbound,
                addr,
                fingerprint: fingerprint.clone(),
                device: Some(device.clone()),
                name_hint: None,
            };
            // Пока пользователь думает, следим, не ушёл ли пир.
            tokio::select! {
                accepted = inner.pairing.ask(&inner.events, request) => {
                    if accepted { remember(inner, &device, &remote_key) } else { Err(NetError::PairingDeclined) }
                }
                _ = wait_until_closed(&mut ch) => Err(NetError::Closed),
            }
        }
    };
    if let Err(e) = verdict {
        let _ = ch.send(&encode_json_frame(&reject(HandshakeRejectReason::Unpaired, None))).await;
        ch.close().await;
        return Err(e);
    }

    let ack = Message::new(
        inner.identity.device_id.clone(),
        Body::HandshakeAck(HandshakeAckPayload::Accepted {
            accepted: Default::default(),
            device: inner.local_device.clone(),
            protocol: version,
            capabilities: inner.capabilities.clone(),
        }),
    )
    .reply_to(&hello.id)
    .with_version(version);
    ch.send(&encode_json_frame(&ack)).await?;

    Ok(Established {
        channel: ch,
        peer: PeerInfo { device, capabilities, protocol: version, addr, direction: Direction::Inbound, fingerprint },
    })
}

fn reject_self(inner: &Inner, remote_key: &[u8; 32]) -> Result<()> {
    if remote_key == &inner.identity.public_key {
        return Err(NetError::Protocol("connected to self".into()));
    }
    Ok(())
}

fn remember(inner: &Inner, device: &eco_protocol::DeviceInfo, key: &[u8; 32]) -> Result<()> {
    inner.trust.add(PairedDevice {
        device_id: device.id.clone(),
        name: device.name.clone(),
        platform: device.platform,
        public_key: crate::identity::hex(key),
        paired_at: now_ms(),
    })
}

fn expect_json(frame: &[u8]) -> Result<Message> {
    match decode_frame(frame).map_err(|e| NetError::Protocol(e.to_string()))? {
        Frame::Json(m) => Ok(m),
        Frame::Chunk(_) => Err(NetError::Protocol("binary frame during handshake".into())),
    }
}

/// Завершается, когда пир закрыл соединение или прислал что-то неуместное.
async fn wait_until_closed<T: AsyncRead + AsyncWrite + Unpin>(ch: &mut SecureChannel<T>) {
    loop {
        match ch.next_ws().await {
            None | Some(Err(_)) => return,
            Some(Ok(msg)) => match ch.process(msg) {
                Ok(Incoming::Pending) => continue,
                _ => return,
            },
        }
    }
}

// ─── Основной цикл ───────────────────────────────────────────────────────────

/// Работает до разрыва соединения; возвращает причину для `PeerDisconnected`.
pub(crate) async fn run<T: AsyncRead + AsyncWrite + Unpin>(
    inner: &Inner,
    ch: &mut SecureChannel<T>,
    peer: &PeerInfo,
    commands: &mut mpsc::Receiver<SessionCommand>,
) -> String {
    let mut ping = tokio::time::interval(inner.ping_interval);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ping.tick().await; // первый тик мгновенный
    let mut last_seen = Instant::now();
    let mut ping_seq = 0u64;
    let mut shutdown = inner.shutdown_signal();
    if *shutdown.borrow_and_update() {
        ch.close().await;
        return "node shut down".into();
    }

    loop {
        tokio::select! {
            ws = ch.next_ws() => {
                let msg = match ws {
                    None => return "connection closed".into(),
                    Some(Err(e)) => return e.to_string(),
                    Some(Ok(m)) => m,
                };
                // Ошибка расшифровки — канал скомпрометирован или рассинхронизирован: рвём.
                match ch.process(msg) {
                    Ok(Incoming::Pending) => last_seen = Instant::now(),
                    Ok(Incoming::Closed) => return "closed by peer".into(),
                    Ok(Incoming::Frame(frame)) => {
                        last_seen = Instant::now();
                        if let Err(reason) = handle_frame(inner, ch, peer, &frame).await {
                            ch.close().await;
                            return reason;
                        }
                    }
                    Err(e) => return e.to_string(),
                }
            }
            cmd = commands.recv() => {
                let result = match cmd {
                    Some(SessionCommand::Send { body, reply_to }) => {
                        let mut m = Message::new(inner.identity.device_id.clone(), body).with_version(peer.protocol);
                        m.reply_to = reply_to;
                        ch.send(&encode_json_frame(&m)).await
                    }
                    Some(SessionCommand::SendRaw(frame)) => ch.send(&frame).await,
                    Some(SessionCommand::Close) | None => {
                        ch.close().await;
                        return "closed locally".into();
                    }
                };
                if let Err(e) = result {
                    return e.to_string();
                }
            }
            _ = shutdown.changed() => {
                ch.close().await;
                return "node shut down".into();
            }
            _ = ping.tick() => {
                if last_seen.elapsed() > inner.ping_timeout {
                    ch.close().await;
                    return "ping timeout".into();
                }
                ping_seq += 1;
                let m = Message::new(inner.identity.device_id.clone(), Body::Ping(PingPayload { seq: ping_seq }))
                    .with_version(peer.protocol);
                if let Err(e) = ch.send(&encode_json_frame(&m)).await {
                    return e.to_string();
                }
            }
        }
    }
}

/// `Err(reason)` — соединение нужно закрыть.
async fn handle_frame<T: AsyncRead + AsyncWrite + Unpin>(
    inner: &Inner,
    ch: &mut SecureChannel<T>,
    peer: &PeerInfo,
    frame: &[u8],
) -> std::result::Result<(), String> {
    let my_id = &inner.identity.device_id;
    let reply = |body: Body, to: Option<&MessageId>| {
        let mut m = Message::new(my_id.clone(), body).with_version(peer.protocol);
        m.reply_to = to.cloned();
        encode_json_frame(&m)
    };

    let message = match decode_frame(frame) {
        Ok(Frame::Json(m)) => m,
        Ok(Frame::Chunk(c)) => {
            let event = NodeEvent::FileChunk {
                from: peer.device.id.clone(),
                transfer_id: c.transfer_id,
                file_index: c.file_index,
                offset: c.offset,
                data: c.data.to_vec(),
            };
            return if inner.emit(event).await { Ok(()) } else { Err("node shut down".into()) };
        }
        Err(e) => {
            // Битое или неизвестное сообщение — сообщаем, но соединение держим:
            // одно неудачное сообщение не повод рвать синхронизацию.
            log::warn!("bad frame from {}: {e}", peer.device.name);
            let id = match &e {
                eco_protocol::binary::FrameError::Message(d) => d.id.clone(),
                _ => None,
            };
            let err = ErrorPayload { code: e.error_code(), message: e.to_string(), fatal: false };
            return send_bytes(ch, reply(Body::Error(err), id.as_ref())).await;
        }
    };

    // Сессия аутентифицирована ключом пира — подмена отправителя недопустима.
    if message.from != peer.device.id {
        return Err(format!("peer sent a message on behalf of {}", message.from));
    }

    match &message.body {
        Body::Ping(p) => send_bytes(ch, reply(Body::Pong(PongPayload { seq: p.seq }), Some(&message.id))).await,
        Body::Pong(_) => Ok(()),
        Body::Handshake(_) | Body::HandshakeAck(_) => {
            let err = ErrorPayload {
                code: ErrorCode::BadMessage,
                message: "handshake already completed".into(),
                fatal: false,
            };
            send_bytes(ch, reply(Body::Error(err), Some(&message.id))).await
        }
        Body::Error(e) if e.fatal => Err(format!("peer reported fatal error: {}", e.message)),
        _ => {
            let event = NodeEvent::Message { from: peer.device.id.clone(), message };
            if inner.emit(event).await { Ok(()) } else { Err("node shut down".into()) }
        }
    }
}

async fn send_bytes<T: AsyncRead + AsyncWrite + Unpin>(
    ch: &mut SecureChannel<T>,
    bytes: Vec<u8>,
) -> std::result::Result<(), String> {
    ch.send(&bytes).await.map_err(|e| e.to_string())
}
