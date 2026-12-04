//! Защищённый канал: Noise XX поверх бинарных WebSocket-сообщений.
//!
//! ```text
//! WS binary message  = одно Noise-сообщение (≤ 65 535 байт шифротекста)
//! Noise plaintext    = [flags: u8][fragment…]    flags & 0x01 = FIN
//! Логический фрейм   = конкатенация фрагментов до FIN (≤ MAX_LOGICAL_FRAME_BYTES)
//! ```
//!
//! Фрагментация нужна потому, что Noise ограничивает сообщение 64 KiB, а
//! CLIPBOARD_UPDATE с inline-данными бывает до ~350 KiB. FILE_CHUNK подобран
//! так, чтобы всегда помещаться в один фрагмент.
//!
//! Канал не делится на reader/writer: у Noise общий объект состояния, поэтому
//! сессия работает в одной задаче через `select!` — `next_ws()` отменяем
//! безопасно, а сборка фрагментов хранится в самом канале.

use eco_protocol::constants::{MAX_LOGICAL_FRAME_BYTES, NOISE_MAX_MESSAGE_BYTES, NOISE_PATTERN};
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::WebSocketStream;

use crate::error::{NetError, Result};
use crate::identity::Identity;

/// Пролог привязывает хендшейк к нашему протоколу: клиент другого протокола
/// (или другой версии транспорта) не сможет завершить Noise.
const PROLOGUE: &[u8] = b"ecosystem/noise/v1";
const AEAD_TAG: usize = 16;
const FLAG_FIN: u8 = 0x01;
/// Максимум полезных данных в одном фрагменте.
const MAX_FRAGMENT: usize = NOISE_MAX_MESSAGE_BYTES - AEAD_TAG - 1;

/// Ограничения WebSocket под наш формат: одно WS-сообщение = одно Noise-сообщение.
pub(crate) fn ws_config() -> WebSocketConfig {
    let mut cfg = WebSocketConfig::default();
    cfg.max_message_size = Some(NOISE_MAX_MESSAGE_BYTES + 1024);
    cfg.max_frame_size = Some(NOISE_MAX_MESSAGE_BYTES + 1024);
    cfg
}

pub(crate) struct SecureChannel<T> {
    ws: WebSocketStream<T>,
    noise: snow::TransportState,
    remote_static: [u8; 32],
    handshake_hash: Vec<u8>,
    reassembly: Vec<u8>,
    /// Переиспользуемый буфер под шифротекст/открытый текст.
    buf: Vec<u8>,
}

/// Результат разбора одного входящего WS-сообщения.
pub(crate) enum Incoming {
    /// Собран полный логический фрейм.
    Frame(Vec<u8>),
    /// Фрагмент принят, ждём продолжения (или это WS ping/pong).
    Pending,
    /// Пир закрыл WebSocket.
    Closed,
}

impl<T: AsyncRead + AsyncWrite + Unpin> SecureChannel<T> {
    /// Инициатор XX: `→ e`, `← e, ee, s, es`, `→ s, se`.
    pub async fn initiator(mut ws: WebSocketStream<T>, identity: &Identity) -> Result<Self> {
        let mut hs = builder(identity)?.build_initiator()?;
        let mut buf = vec![0u8; NOISE_MAX_MESSAGE_BYTES];

        let n = hs.write_message(&[], &mut buf)?;
        ws.send(WsMessage::binary(buf[..n].to_vec())).await?;

        let msg = recv_binary(&mut ws).await?;
        hs.read_message(&msg, &mut buf)?;

        let n = hs.write_message(&[], &mut buf)?;
        ws.send(WsMessage::binary(buf[..n].to_vec())).await?;

        Self::finish(ws, hs, buf)
    }

    /// Ответчик XX.
    pub async fn responder(mut ws: WebSocketStream<T>, identity: &Identity) -> Result<Self> {
        let mut hs = builder(identity)?.build_responder()?;
        let mut buf = vec![0u8; NOISE_MAX_MESSAGE_BYTES];

        let msg = recv_binary(&mut ws).await?;
        hs.read_message(&msg, &mut buf)?;

        let n = hs.write_message(&[], &mut buf)?;
        ws.send(WsMessage::binary(buf[..n].to_vec())).await?;

        let msg = recv_binary(&mut ws).await?;
        hs.read_message(&msg, &mut buf)?;

        Self::finish(ws, hs, buf)
    }

    fn finish(ws: WebSocketStream<T>, hs: snow::HandshakeState, buf: Vec<u8>) -> Result<Self> {
        let remote_static: [u8; 32] = hs
            .get_remote_static()
            .and_then(|k| k.try_into().ok())
            .ok_or_else(|| NetError::Protocol("peer sent no static key".into()))?;
        let handshake_hash = hs.get_handshake_hash().to_vec();
        Ok(Self {
            ws,
            noise: hs.into_transport_mode()?,
            remote_static,
            handshake_hash,
            reassembly: Vec::new(),
            buf,
        })
    }

    /// Статический публичный ключ пира (аутентифицирован Noise).
    pub fn remote_static(&self) -> &[u8; 32] {
        &self.remote_static
    }

    /// Хеш хендшейка — вход для кода спаривания.
    pub fn handshake_hash(&self) -> &[u8] {
        &self.handshake_hash
    }

    /// Шифрует и отправляет логический фрейм (с фрагментацией).
    pub async fn send(&mut self, frame: &[u8]) -> Result<()> {
        if frame.len() > MAX_LOGICAL_FRAME_BYTES {
            return Err(NetError::Protocol(format!("frame of {} bytes exceeds limit", frame.len())));
        }
        let mut plain = Vec::with_capacity(MAX_FRAGMENT + 1);
        let mut chunks = frame.chunks(MAX_FRAGMENT).peekable();
        // Пустой фрейм — один пустой FIN-фрагмент.
        let empty = [];
        if chunks.peek().is_none() {
            return self.send_fragment(&mut plain, &empty, true).await;
        }
        while let Some(chunk) = chunks.next() {
            let fin = chunks.peek().is_none();
            self.send_fragment(&mut plain, chunk, fin).await?;
        }
        Ok(())
    }

    async fn send_fragment(&mut self, plain: &mut Vec<u8>, data: &[u8], fin: bool) -> Result<()> {
        plain.clear();
        plain.push(if fin { FLAG_FIN } else { 0 });
        plain.extend_from_slice(data);
        let n = self.noise.write_message(plain, &mut self.buf)?;
        self.ws.send(WsMessage::binary(self.buf[..n].to_vec())).await?;
        Ok(())
    }

    /// Следующее WS-сообщение (cancel-safe, для `select!`).
    pub async fn next_ws(&mut self) -> Option<Result<WsMessage>> {
        self.ws.next().await.map(|r| r.map_err(NetError::from))
    }

    /// Расшифровывает WS-сообщение и собирает фрагменты.
    pub fn process(&mut self, msg: WsMessage) -> Result<Incoming> {
        let data = match msg {
            WsMessage::Binary(data) => data,
            WsMessage::Close(_) => return Ok(Incoming::Closed),
            // tungstenite отвечает на ping сам.
            WsMessage::Ping(_) | WsMessage::Pong(_) => return Ok(Incoming::Pending),
            WsMessage::Text(_) | WsMessage::Frame(_) => {
                return Err(NetError::Protocol("unexpected non-binary WebSocket message".into()))
            }
        };

        let n = self.noise.read_message(&data, &mut self.buf)?;
        let (flags, fragment) = self.buf[..n]
            .split_first()
            .ok_or_else(|| NetError::Protocol("empty Noise payload".into()))?;

        if self.reassembly.len() + fragment.len() > MAX_LOGICAL_FRAME_BYTES {
            return Err(NetError::Protocol("logical frame too large".into()));
        }
        self.reassembly.extend_from_slice(fragment);

        if flags & FLAG_FIN != 0 {
            Ok(Incoming::Frame(std::mem::take(&mut self.reassembly)))
        } else {
            Ok(Incoming::Pending)
        }
    }

    /// Ждёт полный логический фрейм (для фаз, где `select!` не нужен).
    pub async fn recv(&mut self) -> Result<Vec<u8>> {
        loop {
            let msg = self.next_ws().await.ok_or(NetError::Closed)??;
            match self.process(msg)? {
                Incoming::Frame(f) => return Ok(f),
                Incoming::Pending => continue,
                Incoming::Closed => return Err(NetError::Closed),
            }
        }
    }

    pub async fn close(&mut self) {
        let _ = self.ws.close(None).await;
    }
}

fn builder(identity: &Identity) -> Result<snow::Builder<'_>> {
    Ok(snow::Builder::new(NOISE_PATTERN.parse()?)
        .local_private_key(&identity.private_key)?
        .prologue(PROLOGUE)?)
}

async fn recv_binary<T: AsyncRead + AsyncWrite + Unpin>(ws: &mut WebSocketStream<T>) -> Result<Vec<u8>> {
    loop {
        match ws.next().await.ok_or(NetError::Closed)?? {
            WsMessage::Binary(b) => return Ok(b.to_vec()),
            WsMessage::Ping(_) | WsMessage::Pong(_) => continue,
            WsMessage::Close(_) => return Err(NetError::Closed),
            _ => return Err(NetError::Protocol("unexpected message during Noise handshake".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio_tungstenite::tungstenite::protocol::Role;

    use super::*;

    async fn pair() -> (SecureChannel<tokio::io::DuplexStream>, SecureChannel<tokio::io::DuplexStream>) {
        let (a, b) = tokio::io::duplex(1 << 20);
        let wa = WebSocketStream::from_raw_socket(a, Role::Client, Some(ws_config())).await;
        let wb = WebSocketStream::from_raw_socket(b, Role::Server, Some(ws_config())).await;
        let (ia, ib) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        let (ca, cb) = tokio::join!(SecureChannel::initiator(wa, &ia), SecureChannel::responder(wb, &ib));
        let (ca, cb) = (ca.unwrap(), cb.unwrap());
        // Каждая сторона видит настоящий ключ другой, хеши хендшейка совпадают.
        assert_eq!(ca.remote_static(), &ib.public_key);
        assert_eq!(cb.remote_static(), &ia.public_key);
        assert_eq!(ca.handshake_hash(), cb.handshake_hash());
        (ca, cb)
    }

    #[tokio::test]
    async fn fragmentation_boundaries() {
        let (mut a, mut b) = pair().await;
        for len in [0, 1, MAX_FRAGMENT - 1, MAX_FRAGMENT, MAX_FRAGMENT + 1, 3 * MAX_FRAGMENT + 7] {
            let frame: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            a.send(&frame).await.unwrap();
            assert_eq!(b.recv().await.unwrap(), frame, "len {len}");
        }
    }

    #[tokio::test]
    async fn oversized_frame_is_refused_by_sender() {
        let (mut a, _b) = pair().await;
        assert!(a.send(&vec![0; MAX_LOGICAL_FRAME_BYTES + 1]).await.is_err());
    }

    #[tokio::test]
    async fn tampered_ciphertext_is_rejected() {
        let (a, b) = tokio::io::duplex(1 << 20);
        let wa = WebSocketStream::from_raw_socket(a, Role::Client, Some(ws_config())).await;
        let wb = WebSocketStream::from_raw_socket(b, Role::Server, Some(ws_config())).await;
        let (ia, ib) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        let (ca, cb) = tokio::join!(SecureChannel::initiator(wa, &ia), SecureChannel::responder(wb, &ib));
        let (mut ca, mut cb) = (ca.unwrap(), cb.unwrap());

        // Шифруем вручную и портим один байт шифротекста.
        let mut buf = vec![0u8; NOISE_MAX_MESSAGE_BYTES];
        let n = ca.noise.write_message(&[FLAG_FIN, 1, 2, 3], &mut buf).unwrap();
        buf[n / 2] ^= 0x01;
        ca.ws.send(WsMessage::binary(buf[..n].to_vec())).await.unwrap();

        let msg = cb.next_ws().await.unwrap().unwrap();
        assert!(cb.process(msg).is_err(), "AEAD must reject modified ciphertext");
    }
}
