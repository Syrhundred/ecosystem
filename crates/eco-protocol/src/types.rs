//! Базовые типы (зеркало `packages/protocol/src/types.ts`).

use serde::{Deserialize, Serialize};

use crate::ids::DeviceId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Linux,
    Windows,
    Macos,
    Android,
    Ios,
}

impl Platform {
    /// Платформа, под которую собран текущий бинарник.
    pub const fn current() -> Self {
        if cfg!(target_os = "windows") {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::Macos
        } else if cfg!(target_os = "android") {
            Platform::Android
        } else if cfg!(target_os = "ios") {
            Platform::Ios
        } else {
            Platform::Linux
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Platform::Linux => "linux",
            Platform::Windows => "windows",
            Platform::Macos => "macos",
            Platform::Android => "android",
            Platform::Ios => "ios",
        }
    }
}

/// MIME-типы содержимого буфера обмена.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ClipboardMime {
    #[serde(rename = "text/plain")]
    TextPlain,
    #[serde(rename = "text/html")]
    TextHtml,
    #[serde(rename = "image/png")]
    ImagePng,
}

impl ClipboardMime {
    pub const ALL: [ClipboardMime; 3] =
        [ClipboardMime::TextPlain, ClipboardMime::TextHtml, ClipboardMime::ImagePng];

    pub const fn as_str(self) -> &'static str {
        match self {
            ClipboardMime::TextPlain => "text/plain",
            ClipboardMime::TextHtml => "text/html",
            ClipboardMime::ImagePng => "image/png",
        }
    }

    pub const fn is_text(self) -> bool {
        matches!(self, ClipboardMime::TextPlain | ClipboardMime::TextHtml)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub id: DeviceId,
    pub name: String,
    pub platform: Platform,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub app_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub clipboard: ClipboardCapabilities,
    pub files: FileCapabilities,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardCapabilities {
    pub mime_types: Vec<ClipboardMime>,
    pub max_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileCapabilities {
    pub enabled: bool,
    pub max_chunk_bytes: u64,
    /// 0 — без ограничений.
    pub max_transfer_bytes: u64,
}

impl Default for Capabilities {
    /// Возможности десктопа по умолчанию.
    fn default() -> Self {
        Self {
            clipboard: ClipboardCapabilities {
                mime_types: ClipboardMime::ALL.to_vec(),
                max_bytes: crate::constants::CLIPBOARD_MAX_BYTES as u64,
            },
            files: FileCapabilities {
                enabled: true,
                max_chunk_bytes: 64 * 1024,
                max_transfer_bytes: 0,
            },
        }
    }
}
