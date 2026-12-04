//! Локализация строк, которые формирует бэкенд: меню трея, системные
//! уведомления, сообщения, лента буфера, ошибки команд, заголовки диалогов.
//! Строки интерфейса окна — в `src/i18n.ts`; язык у них общий (из снапшота).
//!
//! Каждое сообщение — вариант `Msg`, а `match` в `text()` обязан покрыть оба
//! языка: забыть перевод не даст компилятор.

use eco_sync::{ContentSummary, SkipReason};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Ru,
}

impl Lang {
    /// `auto` (и всё неизвестное) — по языку системы: русская локаль → ru, иначе en.
    pub fn resolve(setting: &str) -> Lang {
        match setting {
            "en" => Lang::En,
            "ru" => Lang::Ru,
            _ => match sys_locale::get_locale() {
                Some(l) if l.to_ascii_lowercase().starts_with("ru") => Lang::Ru,
                _ => Lang::En,
            },
        }
    }
}

pub enum Msg<'a> {
    TrayOpen,
    TrayClipboard,
    TrayDownloads,
    TrayQuit,
    PairingTitle,
    PairingBody { name: &'a str, code: &'a str },
    OfferTitle,
    OfferBody { name: &'a str, files: usize },
    ReceivedTitle,
    ReceivedBody { peer: &'a str, files: usize },
    Connected,
    ConnectFailed(&'a str),
    SentTo { summary: &'a str, peers: usize },
    PairedByTokenTitle,
    PairedByTokenBody { name: &'a str },
    ShortcutsPeer,
    ShortcutsRejected { ip: String },
    Skip(&'a SkipReason),
    ErrNotVisible,
    ErrBadAddress(&'a str),
    ErrNoAddresses,
    ErrFilesOnly,
    ErrOfferGone,
    ErrTransferNotFound,
    ErrBadName,
    ErrNotReceived,
    ErrClipboardUnavailable,
    DialogSendFiles,
    DialogDownloadDir,
}

impl Msg<'_> {
    pub fn text(&self, lang: Lang) -> String {
        use Lang::{En, Ru};
        match (self, lang) {
            (Msg::TrayOpen, En) => "Open Ecosystem".into(),
            (Msg::TrayOpen, Ru) => "Открыть Ecosystem".into(),
            (Msg::TrayClipboard, En) => "Clipboard sync".into(),
            (Msg::TrayClipboard, Ru) => "Синхронизация буфера".into(),
            (Msg::TrayDownloads, En) => "Downloads folder".into(),
            (Msg::TrayDownloads, Ru) => "Папка загрузок".into(),
            (Msg::TrayQuit, En) => "Quit".into(),
            (Msg::TrayQuit, Ru) => "Выход".into(),

            (Msg::PairingTitle, En) => "Pairing request".into(),
            (Msg::PairingTitle, Ru) => "Запрос на спаривание".into(),
            (Msg::PairingBody { name, code }, En) => format!("{name} — code {code}"),
            (Msg::PairingBody { name, code }, Ru) => format!("{name} — код {code}"),
            (Msg::OfferTitle, En) => "Incoming files".into(),
            (Msg::OfferTitle, Ru) => "Входящие файлы".into(),
            (Msg::OfferBody { name, files }, En) => format!("{name} wants to send {}", files_en(*files)),
            (Msg::OfferBody { name, files }, Ru) => format!("{name} отправляет {}", files_ru(*files)),
            (Msg::ReceivedTitle, En) => "Files received".into(),
            (Msg::ReceivedTitle, Ru) => "Файлы получены".into(),
            (Msg::ReceivedBody { peer, files }, En) => format!("{} from {peer}", files_en(*files)),
            (Msg::ReceivedBody { peer, files }, Ru) => format!("{} от {peer}", files_ru(*files)),

            (Msg::Connected, En) => "Device connected".into(),
            (Msg::Connected, Ru) => "Устройство подключено".into(),
            (Msg::ConnectFailed(e), En) => format!("Could not connect: {e}"),
            (Msg::ConnectFailed(e), Ru) => format!("Не удалось подключиться: {e}"),

            (Msg::SentTo { summary, peers }, En) => {
                format!("{summary} → {peers} {}", if *peers == 1 { "device" } else { "devices" })
            }
            (Msg::SentTo { summary, peers }, Ru) => format!("{summary} → {peers} устр."),
            (Msg::PairedByTokenTitle, En) => "Device paired".into(),
            (Msg::PairedByTokenTitle, Ru) => "Устройство спарено".into(),
            (Msg::PairedByTokenBody { name }, En) => format!("{name} scanned the QR code"),
            (Msg::PairedByTokenBody { name }, Ru) => format!("{name} подключился по QR-коду"),
            (Msg::ShortcutsPeer, En) => "iPhone (Shortcuts)".into(),
            (Msg::ShortcutsPeer, Ru) => "iPhone (Команды)".into(),
            (Msg::ShortcutsRejected { ip }, En) => format!("iOS Shortcuts: rejected a request with an invalid token from {ip}"),
            (Msg::ShortcutsRejected { ip }, Ru) => format!("Команды iOS: отклонён запрос с неверным токеном от {ip}"),

            (Msg::Skip(reason), lang) => skip_reason(reason, lang),

            (Msg::ErrNotVisible, En) => "The device is no longer visible on the network".into(),
            (Msg::ErrNotVisible, Ru) => "Устройство больше не видно в сети".into(),
            (Msg::ErrBadAddress(a), En) => format!("“{a}” is not an address like 192.168.1.10:47001"),
            (Msg::ErrBadAddress(a), Ru) => format!("«{a}» — не адрес вида 192.168.1.10:47001"),
            (Msg::ErrNoAddresses, En) => "no addresses".into(),
            (Msg::ErrNoAddresses, Ru) => "нет адресов".into(),
            (Msg::ErrFilesOnly, En) => "Only files can be sent (folders are not supported yet)".into(),
            (Msg::ErrFilesOnly, Ru) => "Можно отправлять только файлы (папки пока не поддерживаются)".into(),
            (Msg::ErrOfferGone, En) => "The offer is no longer valid".into(),
            (Msg::ErrOfferGone, Ru) => "Предложение уже неактуально".into(),
            (Msg::ErrTransferNotFound, En) => "Transfer not found".into(),
            (Msg::ErrTransferNotFound, Ru) => "Передача не найдена".into(),
            (Msg::ErrBadName, En) => "The name must be 1 to 63 characters long".into(),
            (Msg::ErrBadName, Ru) => "Имя должно быть от 1 до 63 символов".into(),
            (Msg::ErrNotReceived, En) => "This file is not among the received ones".into(),
            (Msg::ErrNotReceived, Ru) => "Файл не найден среди полученных".into(),
            (Msg::ErrClipboardUnavailable, En) => "system clipboard is unavailable".into(),
            (Msg::ErrClipboardUnavailable, Ru) => "системный буфер недоступен".into(),

            (Msg::DialogSendFiles, En) => "Send files".into(),
            (Msg::DialogSendFiles, Ru) => "Отправить файлы".into(),
            (Msg::DialogDownloadDir, En) => "Folder for incoming files".into(),
            (Msg::DialogDownloadDir, Ru) => "Папка для входящих файлов".into(),
        }
    }
}

fn files_en(n: usize) -> String {
    format!("{n} {}", if n == 1 { "file" } else { "files" })
}

fn files_ru(n: usize) -> String {
    let (m10, m100) = (n % 10, n % 100);
    let word = if m10 == 1 && m100 != 11 {
        "файл"
    } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
        "файла"
    } else {
        "файлов"
    };
    format!("{n} {word}")
}

fn skip_reason(reason: &SkipReason, lang: Lang) -> String {
    match (reason, lang) {
        (SkipReason::PeerLimit { bytes }, Lang::En) => {
            format!("{} KB exceeds the device limit — sent text only", bytes / 1024)
        }
        (SkipReason::PeerLimit { bytes }, Lang::Ru) => {
            format!("{} КБ больше лимита устройства — отправлен только текст", bytes / 1024)
        }
        (SkipReason::TransferFailed(e), Lang::En) => format!("Clipboard transfer failed: {e}"),
        (SkipReason::TransferFailed(e), Lang::Ru) => format!("Не удалось передать содержимое буфера: {e}"),
        (SkipReason::HashMismatch, Lang::En) => "Clipboard content was damaged in transit".into(),
        (SkipReason::HashMismatch, Lang::Ru) => "Содержимое буфера повредилось при передаче".into(),
        (SkipReason::WriteFailed(e), Lang::En) => format!("Could not write the clipboard: {e}"),
        (SkipReason::WriteFailed(e), Lang::Ru) => format!("Не удалось записать буфер: {e}"),
        (SkipReason::MultipleTransfers, Lang::En) => "Unsupported clipboard update (several transfers)".into(),
        (SkipReason::MultipleTransfers, Lang::Ru) => "Неподдерживаемое обновление буфера (несколько передач)".into(),
    }
}

/// «Текст «…»», «Картинка 420×420 (689 КБ)» — для ленты буфера.
pub fn summary(s: &ContentSummary, lang: Lang) -> String {
    let mut parts = Vec::new();
    if let Some((w, h, bytes)) = s.image {
        parts.push(match lang {
            Lang::En => format!("Image {w}×{h} ({} KB)", bytes / 1024),
            Lang::Ru => format!("Картинка {w}×{h} ({} КБ)", bytes / 1024),
        });
    }
    if let Some(text) = &s.text_preview {
        let ellipsis = if s.text_truncated { "…" } else { "" };
        let text = text.replace('\n', " ");
        parts.push(match lang {
            Lang::En => format!("Text “{text}{ellipsis}”"),
            Lang::Ru => format!("Текст «{text}{ellipsis}»"),
        });
    }
    if parts.is_empty() {
        return match lang {
            Lang::En => "Empty".into(),
            Lang::Ru => "Пусто".into(),
        };
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_forms() {
        assert_eq!(files_ru(1), "1 файл");
        assert_eq!(files_ru(3), "3 файла");
        assert_eq!(files_ru(11), "11 файлов");
        assert_eq!(files_ru(22), "22 файла");
        assert_eq!(files_en(1), "1 file");
        assert_eq!(files_en(2), "2 files");
    }

    #[test]
    fn summaries() {
        let s = ContentSummary { text_preview: Some("hi\nthere".into()), text_truncated: true, image: None, html: false };
        assert_eq!(summary(&s, Lang::Ru), "Текст «hi there…»");
        assert_eq!(summary(&s, Lang::En), "Text “hi there…”");
    }
}
