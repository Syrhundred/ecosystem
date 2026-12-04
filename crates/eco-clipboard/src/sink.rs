//! Куда писать содержимое, пришедшее из сети.
//!
//! На десктопе приёмник — системный буфер ([`crate::ClipboardWatcher`]), на
//! Android его нет: arboard туда не собирается, а `ClipboardManager` живёт в
//! Kotlin. Поэтому `eco-sync` зависит не от watcher'а, а от трейта — тот же
//! приём, что и `ClipboardAccess` в `eco-sync::shortcuts`.

use crate::content::ClipboardContent;
use crate::error::ClipboardError;

/// Параметры записи.
#[derive(Debug, Clone, Copy, Default)]
pub struct WriteOptions {
    /// Пометить данные как секретные (пароль): менеджеры истории буфера их
    /// не сохранят. Windows: `ExcludeClipboardContentFromMonitorProcessing`,
    /// macOS: `org.nspasteboard.ConcealedType`, KDE: `x-kde-passwordManagerHint`.
    pub sensitive: bool,
}

/// Системный буфер обмена с точки зрения синхронизации: только запись.
///
/// Чтение асимметрично и потому в трейт не входит: на десктопе локальные
/// изменения приходят потоком от watcher'а, а на Android их вообще нет —
/// читать буфер в фоне там запрещено (Android 10+), и о копировании
/// сообщает UI, пока он на экране.
pub trait ClipboardSink: Send + Sync + 'static {
    /// Записывает содержимое в системный буфер.
    ///
    /// Реализация обязана подавить эхо: собственная запись не должна
    /// вернуться обратно как локальное изменение, иначе получится цикл.
    fn write(&self, content: ClipboardContent, options: WriteOptions)
        -> Result<(), ClipboardError>;
}

#[cfg(feature = "system")]
impl ClipboardSink for crate::watcher::ClipboardWatcher {
    fn write(
        &self,
        content: ClipboardContent,
        options: WriteOptions,
    ) -> Result<(), ClipboardError> {
        // Эхо подавляет сам watcher: после записи он перечитывает буфер
        // и принимает прочитанное за новую базовую точку.
        crate::watcher::ClipboardWatcher::write(self, content, options)
    }
}
