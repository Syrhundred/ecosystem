//! Подтверждение спаривания: брокер решений пользователя и одноразовые
//! токены, которые позволяют обойтись без такого решения.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use eco_protocol::pairing::PAIRING_TOKEN_LENGTH;
use subtle::ConstantTimeEq;
use tokio::sync::{mpsc, oneshot};

use crate::events::{NodeEvent, PairingRequest};

/// Сколько ждать, пока пользователь сверит коды.
pub const PAIRING_TIMEOUT: Duration = Duration::from_secs(120);

/// Сколько живёт токен из QR-кода, если окно с кодом забыли закрыть.
pub const PAIRING_TOKEN_TTL: Duration = Duration::from_secs(300);

const BASE62: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// Одноразовый токен спаривания, показанный в QR-коде.
///
/// Сверка 6-значного кода нужна из-за асимметрии: инициатор знает ключ пира
/// заранее (отпечаток в том же QR-коде), а пир о ключе инициатора ничего не
/// знает и потому спрашивает человека. Токен снимает асимметрию: предъявить
/// его может только тот, кто видел экран, — то есть тот же человек. Поэтому
/// HANDSHAKE с валидным токеном спаривается молча.
///
/// Токен одноразовый: повтор (запись трафика тут ни при чём — Noise его
/// шифрует, но экран могли сфотографировать) второй раз не сработает.
#[derive(Default)]
pub struct PairingTokens {
    active: Mutex<Option<ActiveToken>>,
}

struct ActiveToken {
    value: String,
    expires_at: Instant,
}

impl PairingTokens {
    /// Выпускает новый токен, отменяя предыдущий.
    pub fn issue(&self) -> String {
        let mut bytes = [0u8; PAIRING_TOKEN_LENGTH];
        getrandom::fill(&mut bytes).expect("system RNG");
        let value: String = bytes.iter().map(|b| BASE62[(*b % 62) as usize] as char).collect();
        *self.active.lock().unwrap() = Some(ActiveToken { value: value.clone(), expires_at: Instant::now() + PAIRING_TOKEN_TTL });
        value
    }

    /// Отзывает текущий токен (окно с QR-кодом закрыли).
    pub fn clear(&self) {
        *self.active.lock().unwrap() = None;
    }

    /// Проверяет и гасит токен. `false`, если токена нет, он истёк или не совпал.
    pub fn redeem(&self, presented: &str) -> bool {
        let mut active = self.active.lock().unwrap();
        let Some(token) = active.as_ref() else { return false };
        if token.expires_at <= Instant::now() {
            *active = None;
            return false;
        }
        // Постоянное время: длина токена фиксирована, так что она ничего не выдаёт.
        if !bool::from(presented.as_bytes().ct_eq(token.value.as_bytes())) {
            return false;
        }
        *active = None;
        true
    }
}

#[derive(Default)]
pub(crate) struct PairingBroker {
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, oneshot::Sender<bool>>>,
}

impl PairingBroker {
    /// Публикует запрос и ждёт решения. `false` — отказ, таймаут или нет подписчика.
    /// Если future отменён (пир отключился), приложение получит `PairingCancelled`.
    pub async fn ask(&self, events: &mpsc::Sender<NodeEvent>, mut request: PairingRequest) -> bool {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        request.id = id;
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let _guard = PendingGuard { broker: self, id, events };

        if events.send(NodeEvent::PairingRequested(request)).await.is_err() {
            return false;
        }
        matches!(tokio::time::timeout(PAIRING_TIMEOUT, rx).await, Ok(Ok(true)))
    }

    /// Ответ пользователя. `false`, если запрос уже неактуален.
    pub fn respond(&self, id: u64, accept: bool) -> bool {
        match self.pending.lock().unwrap().remove(&id) {
            Some(tx) => tx.send(accept).is_ok(),
            None => false,
        }
    }
}

struct PendingGuard<'a> {
    broker: &'a PairingBroker,
    id: u64,
    events: &'a mpsc::Sender<NodeEvent>,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        // Запись осталась — ответа не было (таймаут или отмена).
        if self.broker.pending.lock().unwrap().remove(&self.id).is_some() {
            let _ = self.events.try_send(NodeEvent::PairingCancelled { id: self.id });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_base62_of_fixed_length() {
        let tokens = PairingTokens::default();
        let a = tokens.issue();
        assert_eq!(a.len(), PAIRING_TOKEN_LENGTH);
        assert!(a.bytes().all(|b| b.is_ascii_alphanumeric()));
        assert!(eco_protocol::pairing::is_pairing_token(&a));
    }

    #[test]
    fn redeem_accepts_once_and_rejects_the_rest() {
        let tokens = PairingTokens::default();
        let token = tokens.issue();
        assert!(!tokens.redeem("wrong"));
        assert!(tokens.redeem(&token));
        assert!(!tokens.redeem(&token), "token must be single-use");
    }

    #[test]
    fn issuing_again_revokes_the_previous_token() {
        let tokens = PairingTokens::default();
        let old = tokens.issue();
        let new = tokens.issue();
        assert_ne!(old, new);
        assert!(!tokens.redeem(&old));
        assert!(tokens.redeem(&new));
    }

    #[test]
    fn nothing_is_accepted_without_an_active_token() {
        let tokens = PairingTokens::default();
        assert!(!tokens.redeem(""));
        let token = tokens.issue();
        tokens.clear();
        assert!(!tokens.redeem(&token));
    }
}
