//! Идентичность устройства: DeviceId + статическая пара ключей X25519 для Noise.
//!
//! Ключ — это и есть «личность» устройства: спаривание запоминает публичный
//! ключ пира, а Noise XX доказывает владение приватным при каждом подключении.
//!
//! Хранение: JSON-файл с правами 0600 (Unix). Для продакшена приватный ключ
//! стоит перенести в системное хранилище (Keychain / Credential Manager /
//! Secret Service, крейт `keyring`), интерфейс `Identity` от этого не изменится.

use std::fmt;
use std::path::Path;

use eco_protocol::constants::NOISE_PATTERN;
use eco_protocol::DeviceId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{NetError, Result};

#[derive(Clone)]
pub struct Identity {
    pub device_id: DeviceId,
    pub(crate) private_key: [u8; 32],
    pub public_key: [u8; 32],
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("device_id", &self.device_id)
            .field("fingerprint", &self.fingerprint())
            .finish_non_exhaustive() // приватный ключ в логи не попадает
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdentityFile {
    device_id: DeviceId,
    private_key: String,
    public_key: String,
}

impl Identity {
    /// Новая случайная идентичность.
    pub fn generate() -> Result<Self> {
        let kp = snow::Builder::new(NOISE_PATTERN.parse()?).generate_keypair()?;
        Ok(Self {
            device_id: DeviceId::random(),
            private_key: kp.private.try_into().map_err(|_| NetError::Storage("bad key length".into()))?,
            public_key: kp.public.try_into().map_err(|_| NetError::Storage("bad key length".into()))?,
        })
    }

    /// Загружает идентичность из файла или создаёт новую при первом запуске.
    pub fn load_or_create(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(json) => {
                let f: IdentityFile = serde_json::from_str(&json)
                    .map_err(|e| NetError::Storage(format!("{}: {e}", path.display())))?;
                Ok(Self {
                    device_id: f.device_id,
                    private_key: hex32(&f.private_key)?,
                    public_key: hex32(&f.public_key)?,
                })
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let id = Self::generate()?;
                id.save(path)?;
                Ok(id)
            }
            Err(e) => Err(e.into()),
        }
    }

    fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(&IdentityFile {
            device_id: self.device_id.clone(),
            private_key: hex(&self.private_key),
            public_key: hex(&self.public_key),
        })
        .expect("serializable");
        crate::trust::write_private_file(path, json.as_bytes())
    }

    /// Отпечаток публичного ключа — публикуется в mDNS TXT (`fp`).
    pub fn fingerprint(&self) -> String {
        key_fingerprint(&self.public_key)
    }
}

/// Имя устройства по умолчанию: hostname (или запасное имя).
pub fn default_device_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Ecosystem device".into())
}

/// Первые 16 байт SHA-256 публичного ключа, hex (32 символа).
pub fn key_fingerprint(public_key: &[u8]) -> String {
    hex(&Sha256::digest(public_key)[..16])
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn hex32(s: &str) -> Result<[u8; 32]> {
    let bytes: Vec<u8> = (0..s.len())
        .step_by(2)
        .map(|i| s.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok()))
        .collect::<Option<_>>()
        .ok_or_else(|| NetError::Storage("invalid hex key".into()))?;
    bytes.try_into().map_err(|_| NetError::Storage("key must be 32 bytes".into()))
}
