//! Ecosystem Desktop — Tauri-оболочка над Rust-ядром (`crates/eco-*`).

mod commands;
mod core;
mod dto;
mod i18n;
mod settings;
mod tray;

use std::sync::Arc;

use tauri::{Manager, RunEvent, WindowEvent};

use crate::core::Core;

pub fn run() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,mdns_sd=warn")).init();

    let app = tauri::Builder::default()
        // Первым: второй экземпляр конфликтовал бы за порт, ключи и буфер —
        // вместо этого просто показываем окно уже запущенного.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| tray::show_main_window(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let core = tauri::async_runtime::block_on(Core::start(app.handle()))?;
            tray::create(app, &core)?;
            app.manage(core);
            Ok(())
        })
        // Закрытие окна прячет его в трей: синхронизация продолжает работать.
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::respond_pairing,
            commands::pair_device,
            commands::connect_address,
            commands::issue_pairing_token,
            commands::clear_pairing_token,
            commands::unpair_device,
            commands::send_files,
            commands::pick_and_send,
            commands::accept_offer,
            commands::reject_offer,
            commands::cancel_transfer,
            commands::clear_finished,
            commands::set_clipboard_enabled,
            commands::set_device_name,
            commands::choose_download_dir,
            commands::open_download_dir,
            commands::reveal_file,
            commands::log_frontend_error,
            commands::set_shortcuts_enabled,
            commands::regenerate_shortcuts_token,
            commands::set_language,
        ])
        .build(tauri::generate_context!())
        .expect("error while building the Tauri application");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // Корректно закрываем сессии и снимаем mDNS-анонс.
            if let Some(core) = app.try_state::<Arc<Core>>() {
                tauri::async_runtime::block_on(core.node.shutdown());
            }
        }
    });
}
