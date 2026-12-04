//! Дешёвые счётчики изменений буфера обмена, предоставляемые ОС.
//!
//! `arboard` не умеет подписываться на события буфера, поэтому watcher
//! опрашивает его по таймеру. Чтобы не вычитывать содержимое (особенно
//! картинки) на каждом тике, сначала спрашиваем у ОС монотонный счётчик:
//!
//! | ОС      | API                                  | Стоимость           |
//! |---------|--------------------------------------|---------------------|
//! | Windows | `GetClipboardSequenceNumber()`       | один syscall        |
//! | macOS   | `NSPasteboard.generalPasteboard.changeCount` | один objc-вызов |
//! | Linux   | — (нет аналога ни в X11, ни в Wayland data-control без event loop) | — |
//!
//! На Linux возвращаем `None`, и watcher переходит на сравнение отпечатков
//! содержимого (текст — каждый тик, изображение — с отдельным интервалом).

/// Текущее значение счётчика изменений или `None`, если ОС его не даёт.
#[cfg(windows)]
pub(crate) fn sequence_number() -> Option<u64> {
    // SAFETY: функция без аргументов, не требует открытия буфера обмена.
    // 0 означает «нет доступа к window station» (например, служба без десктопа).
    let n = unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    (n != 0).then_some(n as u64)
}

#[cfg(target_os = "macos")]
pub(crate) fn sequence_number() -> Option<u64> {
    use objc2_app_kit::NSPasteboard;
    // changeCount увеличивается при каждом clearContents()/записи любым приложением.
    let count = NSPasteboard::generalPasteboard().changeCount();
    Some(count as u64)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn sequence_number() -> Option<u64> {
    None
}
