//! # eco-clipboard
//!
//! Кроссплатформенное отслеживание и запись системного буфера обмена для
//! десктопного ядра Ecosystem (Tauri backend).
//!
//! ```no_run
//! use eco_clipboard::{ClipboardContent, ClipboardWatcher, WatcherConfig, WriteOptions};
//!
//! let (watcher, changes) = ClipboardWatcher::spawn(WatcherConfig::default())?;
//!
//! // Данные с другого устройства → в локальный буфер (эхо не вернётся в `changes`).
//! watcher.write(ClipboardContent::text("from phone"), WriteOptions::default())?;
//!
//! // Локальные изменения → в сеть.
//! for change in changes {
//!     println!("{} → {:?}", change.content_hash, change.content);
//! }
//! # Ok::<(), eco_clipboard::ClipboardError>(())
//! ```
//!
//! ## Платформенные особенности
//!
//! **Linux / X11.** arboard говорит с X-сервером напрямую через `x11rb`
//! (то же, что делает `xclip`, но без внешнего процесса). Буфер X11 —
//! «ленивый»: данные хранит приложение-владелец, поэтому watcher держит
//! `Clipboard` в долгоживущем потоке. Если процесс завершится, записанное
//! нами содержимое пропадёт (если в системе нет clipboard-менеджера).
//!
//! **Linux / Wayland.** Обычное Wayland-приложение не может читать буфер,
//! не имея фокуса ввода. Фоновой синхронизации нужен протокол
//! `wlr-data-control` / `ext-data-control` — именно его использует
//! `wl-clipboard` (`wl-copy`/`wl-paste`), и именно его реализует
//! `wl-clipboard-rs` внутри arboard (фича `wayland-data-control`).
//! Поддерживается wlroots-композиторами (Sway, Hyprland), KDE Plasma и др.
//! Если композитор протокол не поддерживает (например, Mutter/GNOME старых
//! версий), arboard откатывается на XWayland: для текста это работает, но
//! актуальность зависит от синхронизации XWayland ↔ Wayland в композиторе.
//!
//! **Windows.** Win32 Clipboard (`clipboard-win`). Изменения детектируются
//! через `GetClipboardSequenceNumber` — без чтения содержимого. Буфер может
//! быть кратковременно занят другим процессом — запись ретраится.
//!
//! **macOS.** `NSPasteboard`; изменения — через `changeCount`.
//!
//! Событийных API (`AddClipboardFormatListener`, XFixes, data-control
//! `selection` event) arboard не предоставляет, поэтому используется опрос
//! с дешёвыми счётчиками. Это осознанный компромисс для MVP; при
//! необходимости `change.rs` можно заменить на событийные реализации,
//! не меняя публичного API.

// Часть крейта не зависит от системного буфера и собирается везде, включая
// Android: разбор PNG, модель содержимого, `contentHash` и приёмник записи.
mod content;
mod error;
mod image;
mod sink;

#[cfg(feature = "system")]
mod change;
#[cfg(feature = "system")]
mod watcher;

pub use content::{ClipboardContent, MimeType, PngImage};
pub use error::ClipboardError;
pub use sink::{ClipboardSink, WriteOptions};
#[cfg(feature = "system")]
pub use watcher::{ClipboardChange, ClipboardWatcher, WatcherConfig};
