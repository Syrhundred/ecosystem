//! Код спаривания (Short Authentication String), как «сравнение чисел» в Bluetooth.
//!
//! После Noise XX обе стороны знают *handshake hash* `h` — он зависит от
//! эфемерных и статических ключей обеих сторон. MITM, подменивший ключи,
//! получит разные `h` с каждой стороны → разные коды на экранах.
//! Пользователь сверяет 6 цифр на двух устройствах и подтверждает.
//!
//! ```text
//! code = u32_be( SHA-256("eco-pairing-v1\0" ‖ h)[0..4] ) mod 1_000_000, 6 цифр с ведущими нулями
//! ```
//!
//! Векторы — `fixtures/protocol/pairing-vectors.json` (их же проверяет TS).

use sha2::{Digest, Sha256};

const DOMAIN: &[u8] = b"eco-pairing-v1\0";

pub fn pairing_code(handshake_hash: &[u8]) -> String {
    let digest = Sha256::new().chain_update(DOMAIN).chain_update(handshake_hash).finalize();
    let n = u32::from_be_bytes(digest[..4].try_into().expect("sha256 is 32 bytes"));
    format!("{:06}", n % 1_000_000)
}

/// Длина одноразового токена спаривания: 22 символа base62 ≈ 131 бит.
///
/// Код спаривания выше аутентифицирует отвечающего перед инициатором, но не
/// наоборот — своего ключа инициатор пиру ещё не предъявлял, поэтому пир
/// спрашивает человека. Токен закрывает эту сторону: его знает только тот,
/// кто видел QR-код на экране пира. Живёт, пока открыто окно с кодом, и
/// сгорает после первого применения — см. `eco_net::pairing::PairingTokens`.
pub const PAIRING_TOKEN_LENGTH: usize = 22;

/// Проверка формата (не подлинности): длина и алфавит base62.
pub fn is_pairing_token(token: &str) -> bool {
    token.len() == PAIRING_TOKEN_LENGTH && token.bytes().all(|b| b.is_ascii_alphanumeric())
}
