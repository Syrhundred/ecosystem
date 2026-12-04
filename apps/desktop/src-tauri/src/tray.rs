//! Иконка в трее: приложение живёт в фоне, окно — лишь панель управления.

use std::sync::Arc;

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager, Wry};

use crate::core::Core;
use crate::i18n::{Lang, Msg};

/// Пункты меню, которые меняются после создания: галочка и тексты.
pub struct TrayItems {
    pub show: MenuItem<Wry>,
    pub clipboard: CheckMenuItem<Wry>,
    pub downloads: MenuItem<Wry>,
    pub quit: MenuItem<Wry>,
}

impl TrayItems {
    /// Переводит меню на новый язык без пересоздания трея.
    pub fn retranslate(&self, lang: Lang) {
        let _ = self.show.set_text(Msg::TrayOpen.text(lang));
        let _ = self.clipboard.set_text(Msg::TrayClipboard.text(lang));
        let _ = self.downloads.set_text(Msg::TrayDownloads.text(lang));
        let _ = self.quit.set_text(Msg::TrayQuit.text(lang));
    }
}

pub fn create(app: &App, core: &Arc<Core>) -> tauri::Result<()> {
    let lang = core.lang();
    let items = TrayItems {
        show: MenuItem::with_id(app, "show", Msg::TrayOpen.text(lang), true, None::<&str>)?,
        clipboard: CheckMenuItem::with_id(
            app,
            "clipboard",
            Msg::TrayClipboard.text(lang),
            true,
            core.sync.is_enabled(),
            None::<&str>,
        )?,
        downloads: MenuItem::with_id(app, "downloads", Msg::TrayDownloads.text(lang), true, None::<&str>)?,
        quit: MenuItem::with_id(app, "quit", Msg::TrayQuit.text(lang), true, None::<&str>)?,
    };
    let menu = Menu::with_items(
        app,
        &[
            &items.show,
            &PredefinedMenuItem::separator(app)?,
            &items.clipboard,
            &items.downloads,
            &PredefinedMenuItem::separator(app)?,
            &items.quit,
        ],
    )?;
    *core.tray.lock().unwrap() = Some(items);

    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("Ecosystem")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "clipboard" => {
                let core = app.state::<Arc<Core>>();
                core.set_clipboard_enabled(!core.sync.is_enabled());
            }
            "downloads" => {
                let core = app.state::<Arc<Core>>();
                let _ = crate::commands::open_download_dir(app.clone(), core);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
