//! Команды, вызываемые из UI (`invoke`). Ошибки возвращаются строкой —
//! UI показывает их как есть, поэтому они на русском.

use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::core::Core;
use crate::dto::Snapshot;

type Result<T = ()> = std::result::Result<T, String>;

#[tauri::command]
pub fn get_snapshot(core: State<'_, Arc<Core>>) -> Snapshot {
    core.snapshot()
}

#[tauri::command]
pub fn respond_pairing(core: State<'_, Arc<Core>>, id: u64, accept: bool) -> bool {
    core.respond_pairing(id, accept)
}

#[tauri::command]
pub fn pair_device(core: State<'_, Arc<Core>>, device_id: String) -> Result {
    core.pair_device(&device_id)
}

#[tauri::command]
pub fn connect_address(core: State<'_, Arc<Core>>, address: String) -> Result {
    core.connect_address(&address)
}

/// Одноразовый токен для QR-кода. Пока он жив, телефон, отсканировавший код,
/// спаривается без подтверждения, поэтому выпускается он на время показа кода.
#[tauri::command]
pub fn issue_pairing_token(core: State<'_, Arc<Core>>) -> String {
    core.node.issue_pairing_token()
}

/// Окно с QR-кодом закрыли — токен больше не нужен.
#[tauri::command]
pub fn clear_pairing_token(core: State<'_, Arc<Core>>) {
    core.node.clear_pairing_token();
}

#[tauri::command]
pub async fn unpair_device(core: State<'_, Arc<Core>>, device_id: String) -> Result {
    core.unpair(&device_id).await
}

/// Пути приходят из drag & drop WebView.
#[tauri::command]
pub async fn send_files(core: State<'_, Arc<Core>>, device_id: String, paths: Vec<String>) -> Result {
    core.send_files(&device_id, paths.into_iter().map(PathBuf::from).collect()).await
}

/// Системный диалог выбора файлов открывается на стороне Rust: выбранные пути
/// не проходят через WebView.
#[tauri::command]
pub fn pick_and_send(app: AppHandle, core: State<'_, Arc<Core>>, device_id: String) {
    let core = core.inner().clone();
    let title = crate::i18n::Msg::DialogSendFiles.text(core.lang());
    app.dialog().file().set_title(title).pick_files(move |files| {
        let Some(files) = files else { return };
        let paths: Vec<PathBuf> = files.into_iter().filter_map(|f| f.into_path().ok()).collect();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = core.send_files(&device_id, paths).await {
                log::warn!("send failed: {e}");
            }
        });
    });
}

#[tauri::command]
pub async fn accept_offer(core: State<'_, Arc<Core>>, transfer_id: String) -> Result {
    core.accept_offer(&transfer_id).await
}

#[tauri::command]
pub async fn reject_offer(core: State<'_, Arc<Core>>, transfer_id: String) -> Result {
    core.reject_offer(&transfer_id).await
}

#[tauri::command]
pub async fn cancel_transfer(core: State<'_, Arc<Core>>, transfer_id: String) -> Result {
    core.cancel_transfer(&transfer_id).await
}

#[tauri::command]
pub fn clear_finished(core: State<'_, Arc<Core>>) {
    core.clear_finished();
}

#[tauri::command]
pub fn set_clipboard_enabled(core: State<'_, Arc<Core>>, enabled: bool) {
    core.set_clipboard_enabled(enabled);
}

#[tauri::command]
pub fn set_device_name(core: State<'_, Arc<Core>>, name: String) -> Result {
    core.set_device_name(&name)
}

#[tauri::command]
pub fn choose_download_dir(app: AppHandle, core: State<'_, Arc<Core>>) {
    let core = core.inner().clone();
    app.dialog()
        .file()
        .set_title(crate::i18n::Msg::DialogDownloadDir.text(core.lang()))
        .set_directory(core.download_dir())
        .pick_folder(move |dir| {
            if let Some(dir) = dir.and_then(|d| d.into_path().ok()) {
                core.set_download_dir(dir);
            }
        });
}

#[tauri::command]
pub fn open_download_dir(app: AppHandle, core: State<'_, Arc<Core>>) -> Result {
    let dir = core.download_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener().open_path(dir.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

/// Показывает файл в файловом менеджере — только если его сохранили мы.
#[tauri::command]
pub fn reveal_file(app: AppHandle, core: State<'_, Arc<Core>>, path: String) -> Result {
    let path = PathBuf::from(path);
    if !core.is_saved_file(&path) {
        return Err(crate::i18n::Msg::ErrNotReceived.text(core.lang()));
    }
    app.opener().reveal_item_in_dir(&path).map_err(|e| e.to_string())
}

/// Ошибки JavaScript из WebView — в лог (терминал `tauri dev`).
#[tauri::command]
pub fn log_frontend_error(location: String, message: String) {
    log::error!("frontend [{location}]: {message}");
}

#[tauri::command]
pub async fn set_shortcuts_enabled(core: State<'_, Arc<Core>>, enabled: bool) -> Result {
    core.set_shortcuts_enabled(enabled).await;
    Ok(())
}

#[tauri::command]
pub async fn regenerate_shortcuts_token(core: State<'_, Arc<Core>>) -> Result {
    core.regenerate_shortcuts_token().await;
    Ok(())
}

/// `auto`, `en` или `ru`.
#[tauri::command]
pub fn set_language(core: State<'_, Arc<Core>>, language: String) -> Result {
    core.set_language(&language)
}
