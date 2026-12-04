//! Список спаренных устройств: публичный ключ Noise ↔ DeviceId.
//!
//! Привязка ключа к DeviceId фиксируется при спаривании; дальше любой
//! HANDSHAKE, где `device.id` не совпадает с записью для этого ключа,
//! отклоняется — так нельзя «переименоваться» в чужое устройство.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use eco_protocol::{DeviceId, Platform};
use serde::{Deserialize, Serialize};

use crate::error::{NetError, Result};
use crate::identity::{hex, key_fingerprint};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedDevice {
    pub device_id: DeviceId,
    pub name: String,
    pub platform: Platform,
    /// X25519 public key, hex.
    pub public_key: String,
    pub paired_at: u64,
}

impl PairedDevice {
    pub fn fingerprint(&self) -> String {
        crate::identity::hex32(&self.public_key)
            .map(|k| key_fingerprint(&k))
            .unwrap_or_default()
    }
}

pub struct TrustStore {
    path: Option<PathBuf>,
    devices: Mutex<Vec<PairedDevice>>,
}

impl TrustStore {
    /// Хранилище без файла (тесты, эфемерные узлы).
    pub fn in_memory() -> Self {
        Self { path: None, devices: Mutex::new(Vec::new()) }
    }

    /// Открывает JSON-файл (отсутствующий файл = пустой список).
    pub fn open(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let devices = match std::fs::read_to_string(&path) {
            Ok(json) => serde_json::from_str(&json)
                .map_err(|e| NetError::Storage(format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self { path: Some(path), devices: Mutex::new(devices) })
    }

    pub fn list(&self) -> Vec<PairedDevice> {
        self.devices.lock().unwrap().clone()
    }

    pub fn find_by_key(&self, public_key: &[u8]) -> Option<PairedDevice> {
        let key = hex(public_key);
        self.devices.lock().unwrap().iter().find(|d| d.public_key == key).cloned()
    }

    pub fn find_by_id(&self, id: &DeviceId) -> Option<PairedDevice> {
        self.devices.lock().unwrap().iter().find(|d| &d.device_id == id).cloned()
    }

    /// Спарено ли устройство с этим отпечатком ключа (из mDNS TXT).
    pub fn has_fingerprint(&self, fingerprint: &str) -> bool {
        self.devices.lock().unwrap().iter().any(|d| d.fingerprint() == fingerprint)
    }

    /// Добавляет/обновляет запись (по DeviceId или ключу) и сохраняет файл.
    pub fn add(&self, device: PairedDevice) -> Result<()> {
        let snapshot = {
            let mut devices = self.devices.lock().unwrap();
            devices.retain(|d| d.device_id != device.device_id && d.public_key != device.public_key);
            devices.push(device);
            devices.clone()
        };
        self.persist(&snapshot)
    }

    /// Разрывает спаривание. `true`, если запись была.
    pub fn remove(&self, id: &DeviceId) -> Result<bool> {
        let (removed, snapshot) = {
            let mut devices = self.devices.lock().unwrap();
            let before = devices.len();
            devices.retain(|d| &d.device_id != id);
            (devices.len() != before, devices.clone())
        };
        if removed {
            self.persist(&snapshot)?;
        }
        Ok(removed)
    }

    fn persist(&self, devices: &[PairedDevice]) -> Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let json = serde_json::to_string_pretty(devices).expect("serializable");
        write_private_file(path, json.as_bytes())
    }
}

/// Атомарная запись (tmp + rename) с правами 0600 на Unix.
pub(crate) fn write_private_file(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}
