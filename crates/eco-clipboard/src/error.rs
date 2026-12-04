use thiserror::Error;

#[derive(Debug, Error)]
pub enum ClipboardError {
    /// Ошибка нативного бэкенда (X11 / Wayland / Win32 / NSPasteboard).
    #[cfg(feature = "system")]
    #[error("clipboard backend error: {0}")]
    Backend(#[from] arboard::Error),

    /// Не удалось закодировать/декодировать PNG.
    #[error("image conversion failed: {0}")]
    Image(String),

    /// Контент превышает лимит `WatcherConfig::max_image_bytes`.
    #[error("content too large: {size} bytes (limit {limit})")]
    TooLarge { size: usize, limit: usize },

    /// Нечего записывать.
    #[error("clipboard content is empty")]
    Empty,

    /// Фоновый поток watcher'а завершился (паника или `shutdown`).
    #[error("clipboard worker thread is not running")]
    WorkerGone,
}
