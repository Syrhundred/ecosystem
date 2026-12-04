//! # eco-mobile
//!
//! Фасад ядра Ecosystem для телефона: один объект, которым владеет
//! foreground-сервис Android, и снимок состояния для UI на React Native.
//!
//! Устройство — как на десктопе: источник истины здесь, UI ничего не хранит и
//! получает снимок целиком после каждого изменения (см. [`dto::Snapshot`] и
//! близнеца `apps/desktop/src-tauri/src/core.rs`).
//!
//! ## Правило границы: `async` её не пересекает
//!
//! Все действия синхронны и возвращают управление сразу: ядро ставит работу в
//! свой tokio-рантайм, а результат приезжает следующим снимком или событием.
//! Так из задачи исчезает стыковка tokio с корутинами Kotlin — ровно то же
//! делает десктоп (`connect_in_background` + `emit_state`).
//!
//! ## Биндинги
//!
//! Наружу ядро смотрит тремя маленькими типами ([`ClipboardData`],
//! [`CoreConfig`], [`CoreError`]) и двумя трейтами обратного вызова
//! ([`EventSink`], [`ClipboardSink`]); всё остальное — JSON-строки. Это
//! сделано намеренно: генератор биндингов (uniffi) при необходимости
//! заменяется на рукописный JNI-шим примерно на 250 строк, не трогая
//! ни одного вызова ниже.

mod core;
mod dto;
mod sink;

use std::path::PathBuf;
use std::sync::Arc;

pub use crate::core::{CoreConfig, CoreError, MAX_PREVIEW_BYTES};
pub use crate::dto::*;
pub use crate::sink::{EventKind, EventSink};
pub use eco_clipboard::{ClipboardContent, ClipboardError, ClipboardSink, PngImage, WriteOptions};

use crate::core::Core;

/// Содержимое буфера обмена на границе с приложением.
///
/// Плоская запись вместо [`ClipboardContent`]: PNG приходит из Kotlin готовым,
/// а размеры ядро разберёт само из заголовка.
#[derive(Debug, Clone, Default)]
pub struct ClipboardData {
    pub text: Option<String>,
    pub html: Option<String>,
    pub png: Option<Vec<u8>>,
    /// Пароль: менеджеры истории буфера не должны его сохранять.
    pub sensitive: bool,
}

impl From<ClipboardData> for ClipboardContent {
    fn from(data: ClipboardData) -> Self {
        // Картинку прогоняем через представления протокола: там же разбирается
        // IHDR, и битый PNG отсеивается, а не уезжает в сеть.
        let mut content = match data.png {
            Some(png) => ClipboardContent::from_representations([eco_protocol::clipboard::Representation {
                mime: eco_protocol::ClipboardMime::ImagePng,
                bytes: png,
            }]),
            None => ClipboardContent::default(),
        };
        content.text = data.text;
        content.html = data.html;
        content
    }
}

impl From<&ClipboardContent> for ClipboardData {
    fn from(content: &ClipboardContent) -> Self {
        Self {
            text: content.text.clone(),
            html: content.html.clone(),
            png: content.image.as_ref().map(|i| i.png.clone()),
            sensitive: false,
        }
    }
}

/// Ядро вместе со своим рантаймом. Живёт столько же, сколько сервис.
///
/// Имени устройства здесь нет намеренно: оно уходит в mDNS и HANDSHAKE при
/// старте узла, поэтому меняется только перезапуском сервиса с новым
/// [`CoreConfig`]. Хранит его Kotlin (SharedPreferences) — ядро на Android
/// ничего в настройки не пишет, чтобы не спорить с системой, которая может
/// перезапустить сервис в любой момент.
pub struct EcoCore {
    rt: Option<tokio::runtime::Runtime>,
    core: Arc<Core>,
}

impl EcoCore {
    /// Поднимает узел и начинает слушать входящие. Блокирует вызывающий поток
    /// на время старта (bind сокета — микросекунды).
    pub fn start(
        config: CoreConfig,
        events: Box<dyn EventSink>,
        clipboard: Option<Box<dyn ClipboardSink>>,
    ) -> Result<Self, CoreError> {
        #[cfg(target_os = "android")]
        init_android_logger();

        // Два рабочих потока: нагрузка — сокеты и файлы, а батарею телефона
        // жалко. Рантайм обязан умирать не из своего же потока, поэтому
        // `shutdown` вызывается снаружи (из Kotlin).
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("eco-rt")
            .enable_all()
            .build()
            .map_err(|e| CoreError::Start(e.to_string()))?;
        let core = rt.block_on(Core::start(config, events, clipboard))?;
        Ok(Self { rt: Some(rt), core })
    }

    // ─── чтение ─────────────────────────────────────────────────────────────

    /// Текущий снимок — тот же JSON, что приходит в `EventSink::on_state`.
    /// UI запрашивает его при появлении на экране: подписка живёт не дольше
    /// JS-контекста, а сервис — дольше.
    pub fn snapshot_json(&self) -> String {
        self.core.snapshot_json()
    }

    pub fn is_running(&self) -> bool {
        self.core.is_running()
    }

    // ─── действия ───────────────────────────────────────────────────────────

    pub fn respond_pairing(&self, id: u64, accept: bool) -> bool {
        self.core.respond_pairing(id, accept)
    }

    pub fn pair_device(&self, device_id: String) -> Result<(), CoreError> {
        self.core.pair_device(&device_id)
    }

    pub fn connect_address(&self, address: String) -> Result<(), CoreError> {
        self.core.connect_address(&address)
    }

    pub fn disconnect(&self, device_id: String) {
        self.spawn(move |core| async move { core.disconnect(&device_id).await });
    }

    pub fn unpair(&self, device_id: String) {
        self.spawn(move |core| async move { core.unpair(&device_id).await });
    }

    /// `paths` — обычные файлы: `content://` в них превращает Kotlin,
    /// `eco-transfer` работает с диском.
    pub fn send_files(&self, device_id: String, paths: Vec<String>) {
        let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        self.spawn(move |core| async move { core.send_files(&device_id, paths).await });
    }

    pub fn accept_offer(&self, transfer_id: String) {
        self.spawn(move |core| async move { core.accept_offer(&transfer_id).await });
    }

    pub fn reject_offer(&self, transfer_id: String) {
        self.spawn(move |core| async move { core.reject_offer(&transfer_id).await });
    }

    pub fn cancel_transfer(&self, transfer_id: String) {
        self.spawn(move |core| async move { core.cancel_transfer(&transfer_id).await });
    }

    pub fn clear_finished(&self) {
        self.core.clear_finished();
    }

    /// Пользователь скопировал что-то на телефоне.
    pub fn share_clipboard(&self, content: ClipboardData) {
        let content: ClipboardContent = content.into();
        self.spawn(move |core| async move {
            core.share_clipboard(content).await;
            Ok(())
        });
    }

    pub fn set_auto_copy(&self, enabled: bool) {
        self.core.set_auto_copy(enabled);
    }

    /// Идемпотентно: снимает анонс mDNS и закрывает сессии. Вызывается из
    /// `onDestroy` сервиса и по кнопке «Стоп» в уведомлении.
    pub fn shutdown(&self) {
        let core = self.core.clone();
        if let Some(rt) = &self.rt {
            rt.block_on(async move {
                // Зависшая сессия не должна держать сервис: ждём ограниченно.
                let _ = tokio::time::timeout(std::time::Duration::from_secs(2), core.shutdown()).await;
            });
        }
    }

    /// Ставит действие в рантайм и показывает ошибку, если оно не удалось.
    fn spawn<F, Fut>(&self, f: F)
    where
        F: FnOnce(Arc<Core>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<(), CoreError>> + Send,
    {
        let core = self.core.clone();
        if let Some(rt) = &self.rt {
            rt.spawn(async move {
                let result = f(core.clone()).await;
                core.report(result);
            });
        }
    }
}

impl Drop for EcoCore {
    fn drop(&mut self) {
        self.shutdown();
        // Рантайм гасим с таймаутом: заблокированная задача не должна
        // подвесить поток сервиса.
        if let Some(rt) = self.rt.take() {
            rt.shutdown_timeout(std::time::Duration::from_secs(1));
        }
    }
}

#[cfg(target_os = "android")]
fn init_android_logger() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("eco-core"),
        );
    });
}
