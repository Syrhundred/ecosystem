//! Пользовательские настройки (`settings.json` в каталоге данных приложения).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Имя, под которым устройство видно в сети (применяется после перезапуска).
    pub device_name: String,
    pub download_dir: PathBuf,
    pub clipboard_enabled: bool,
    /// HTTP-интерфейс для «Команд» iOS (выключен по умолчанию: это HTTP без Noise).
    pub shortcuts_enabled: bool,
    /// Токен доступа для «Команд»; генерируется при первом включении.
    pub shortcuts_token: String,
    /// `auto` (по языку системы), `en` или `ru`.
    pub language: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            device_name: eco_net::default_device_name(),
            download_dir: PathBuf::from("."),
            clipboard_enabled: true,
            shortcuts_enabled: false,
            shortcuts_token: String::new(),
            language: "auto".into(),
        }
    }
}

impl Settings {
    /// Читает настройки; отсутствующий или битый файл — значения по умолчанию.
    pub fn load(path: &Path, default_download_dir: PathBuf) -> Self {
        let fallback = || Settings { download_dir: default_download_dir.clone(), ..Default::default() };
        match std::fs::read_to_string(path) {
            Ok(json) => serde_json::from_str::<Settings>(&json)
                .map(|mut s| {
                    if s.download_dir == Path::new(".") {
                        s.download_dir = default_download_dir.clone();
                    }
                    s
                })
                .unwrap_or_else(|e| {
                    log::warn!("ignoring invalid {}: {e}", path.display());
                    fallback()
                }),
            Err(_) => fallback(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).expect("serializable"))?;
        std::fs::rename(tmp, path)
    }
}
