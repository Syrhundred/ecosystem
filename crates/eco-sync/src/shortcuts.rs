//! HTTP-интерфейс для приложения «Команды» на iPhone.
//!
//! iOS не пускает сторонние приложения в фон, поэтому «почти бесшовный» буфер
//! делается жестом (двойное касание задней панели), который запускает
//! команду. Команда умеет только HTTP, поэтому здесь два запроса:
//!
//! ```text
//! GET  /v1/clipboard   → буфер компьютера (text/plain или image/png; 204 — пусто)
//! POST /v1/clipboard   ← буфер телефона (текст, PNG или JPEG — по сигнатуре байтов)
//! GET  /v1/ping        → имя компьютера (проверка настройки)
//! ```
//!
//! Тип тела определяется по сигнатуре байтов, а не по заголовку: «Команды»
//! часто шлют `application/octet-stream`. Форматированный буфер iPhone
//! приходит как RTF — из него достаётся текст (см. [`crate::rtf`]).
//!
//! Токен — в заголовке `Authorization: Bearer <токен>` или параметре `?t=`
//! (так в «Командах» достаточно вставить одну ссылку). Интерфейс выключен по
//! умолчанию: это обычный HTTP без Noise, и включать его стоит в доверенной
//! сети. Токен ~131 бит сравнивается за постоянное время, после неудачи —
//! пауза, чтобы перебор был бессмысленным даже теоретически.

use std::net::SocketAddr;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use eco_clipboard::{ClipboardContent, ClipboardWatcher, PngImage, WriteOptions};
use serde::Deserialize;
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

/// Потолок тела запроса (картинка с камеры iPhone в PNG бывает крупной).
pub const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const AUTH_FAILURE_DELAY: Duration = Duration::from_millis(700);
const BASE62: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// Доступ к системному буферу (абстракция — ради тестов без настоящего буфера).
pub trait ClipboardAccess: Send + Sync + 'static {
    fn read(&self) -> Result<ClipboardContent, String>;
    fn write(&self, content: ClipboardContent) -> Result<(), String>;
}

impl ClipboardAccess for ClipboardWatcher {
    fn read(&self) -> Result<ClipboardContent, String> {
        ClipboardWatcher::read(self).map_err(|e| e.to_string())
    }

    fn write(&self, content: ClipboardContent) -> Result<(), String> {
        // Через watcher: собственная запись не порождает «эха» в сеть.
        ClipboardWatcher::write(self, content, WriteOptions::default()).map_err(|e| e.to_string())
    }
}

/// Что сделала команда — для ленты активности.
#[derive(Debug, Clone)]
pub enum ShortcutsEvent {
    /// Телефон забрал буфер компьютера.
    Pulled { from: SocketAddr, summary: crate::ContentSummary },
    /// Телефон прислал свой буфер.
    Pushed { from: SocketAddr, summary: crate::ContentSummary },
    /// Запрос с неверным токеном.
    Rejected { from: SocketAddr },
}

/// Случайный токен: 22 символа base62 (~131 бит) из системного ГСЧ.
pub fn generate_token() -> String {
    let mut out = String::with_capacity(22);
    let mut buf = [0u8; 32];
    while out.len() < 22 {
        getrandom::fill(&mut buf).expect("system RNG unavailable");
        // 248 = 4·62: байты ≥ 248 отбрасываем, иначе первые символы алфавита
        // выпадали бы чаще остальных.
        for &b in buf.iter().filter(|&&b| b < 248) {
            if out.len() == 22 {
                break;
            }
            out.push(BASE62[(b % 62) as usize] as char);
        }
    }
    out
}

struct AppState {
    token: RwLock<String>,
    clipboard: Arc<dyn ClipboardAccess>,
    device_name: String,
    events: mpsc::UnboundedSender<ShortcutsEvent>,
}

/// Запущенный сервер. Останавливается при `stop()` или drop.
pub struct ShortcutsServer {
    local_addr: SocketAddr,
    state: Arc<AppState>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl ShortcutsServer {
    pub async fn start(
        addr: SocketAddr,
        token: String,
        device_name: String,
        clipboard: Arc<dyn ClipboardAccess>,
        events: mpsc::UnboundedSender<ShortcutsEvent>,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind(addr).await?;
        let local_addr = listener.local_addr()?;
        let state = Arc::new(AppState { token: RwLock::new(token), clipboard, device_name, events });

        let app = Router::new()
            .route("/v1/clipboard", get(pull).post(push))
            .route("/v1/ping", get(ping))
            .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
            .with_state(state.clone());

        let (tx, rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let service = app.into_make_service_with_connect_info::<SocketAddr>();
            if let Err(e) = axum::serve(listener, service).with_graceful_shutdown(async { rx.await.ok(); }).await {
                log::error!("shortcuts server failed: {e}");
            }
        });
        log::info!("iOS Shortcuts endpoint listening on {local_addr}");
        Ok(Self { local_addr, state, shutdown: Some(tx) })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Смена токена без перезапуска (старые команды перестанут работать).
    pub fn set_token(&self, token: String) {
        *self.state.token.write().unwrap() = token;
    }

    pub fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

impl Drop for ShortcutsServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

/// Язык ответов — по `Accept-Language` телефона (iOS отправляет язык системы).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    En,
    Ru,
}

fn lang_of(headers: &HeaderMap) -> Lang {
    let accept = headers.get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()).unwrap_or("");
    if accept.trim_start().to_ascii_lowercase().starts_with("ru") { Lang::Ru } else { Lang::En }
}

fn tr(lang: Lang, en: &str, ru: &str) -> String {
    (if lang == Lang::Ru { ru } else { en }).to_owned()
}

#[derive(Deserialize)]
struct TokenQuery {
    t: Option<String>,
}

/// Проверка токена (заголовок или `?t=`); при неудаче — пауза и 401.
async fn authorize(state: &AppState, headers: &HeaderMap, query: &TokenQuery, from: SocketAddr) -> Result<(), Response> {
    let presented = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .or(query.t.as_deref())
        .unwrap_or("");
    let ok = {
        let expected = state.token.read().unwrap();
        !expected.is_empty() && bool::from(presented.as_bytes().ct_eq(expected.as_bytes()))
    };
    if ok {
        return Ok(());
    }
    let _ = state.events.send(ShortcutsEvent::Rejected { from });
    tokio::time::sleep(AUTH_FAILURE_DELAY).await;
    let msg = tr(
        lang_of(headers),
        "Invalid token. Copy the link again from Ecosystem settings on the computer.",
        "Неверный токен. Скопируйте ссылку заново в настройках Ecosystem на компьютере.",
    );
    Err((StatusCode::UNAUTHORIZED, msg).into_response())
}

async fn ping(
    State(state): State<Arc<AppState>>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    Query(query): Query<TokenQuery>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = authorize(&state, &headers, &query, from).await {
        return r;
    }
    format!("Ecosystem: {}", state.device_name).into_response()
}

async fn pull(
    State(state): State<Arc<AppState>>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    Query(query): Query<TokenQuery>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = authorize(&state, &headers, &query, from).await {
        return r;
    }
    let clipboard = state.clipboard.clone();
    let content = match tokio::task::spawn_blocking(move || clipboard.read()).await {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => {
            let msg = tr(lang_of(&headers), "Clipboard unavailable", "Буфер недоступен");
            return (StatusCode::SERVICE_UNAVAILABLE, format!("{msg}: {e}")).into_response();
        }
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let summary = crate::ContentSummary::of(&content);
    let response = if let Some(img) = content.image {
        ([(header::CONTENT_TYPE, "image/png")], img.png).into_response()
    } else if let Some(text) = content.text {
        ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response()
    } else {
        return StatusCode::NO_CONTENT.into_response();
    };
    let _ = state.events.send(ShortcutsEvent::Pulled { from, summary });
    response
}

async fn push(
    State(state): State<Arc<AppState>>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    Query(query): Query<TokenQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(r) = authorize(&state, &headers, &query, from).await {
        return r;
    }
    let lang = lang_of(&headers);
    let content = match tokio::task::spawn_blocking(move || content_from_bytes(&body)).await {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => return (StatusCode::UNSUPPORTED_MEDIA_TYPE, e.message(lang == Lang::Ru)).into_response(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let summary = crate::ContentSummary::of(&content);
    let clipboard = state.clipboard.clone();
    match tokio::task::spawn_blocking(move || clipboard.write(content)).await {
        Ok(Ok(())) => {
            let _ = state.events.send(ShortcutsEvent::Pushed { from, summary });
            (StatusCode::OK, tr(lang, "Copied to the computer", "Скопировано на компьютер")).into_response()
        }
        Ok(Err(e)) => {
            let msg = tr(lang, "Could not write the clipboard", "Не удалось записать буфер");
            (StatusCode::SERVICE_UNAVAILABLE, format!("{msg}: {e}")).into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Почему тело запроса не принято.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyError {
    Empty,
    BadImage(String),
    Unsupported,
}

impl BodyError {
    pub fn message(&self, russian: bool) -> String {
        match (self, russian) {
            (BodyError::Empty, false) => "Empty request body: is the iPhone clipboard empty?".into(),
            (BodyError::Empty, true) => "Пустое тело запроса: в буфере iPhone ничего нет?".into(),
            (BodyError::BadImage(e), false) => format!("Damaged image: {e}"),
            (BodyError::BadImage(e), true) => format!("Повреждённая картинка: {e}"),
            (BodyError::Unsupported, false) => {
                "Unsupported format: expected text, RTF, PNG or JPEG (HEIC is not supported yet)".into()
            }
            (BodyError::Unsupported, true) => {
                "Неподдерживаемый формат: ожидается текст, RTF, PNG или JPEG (HEIC пока не поддерживается)".into()
            }
        }
    }
}

/// Тип содержимого — по сигнатуре байтов: «Команды» часто присылают
/// `application/octet-stream`, и заявленному типу доверять нельзя.
pub fn content_from_bytes(bytes: &[u8]) -> Result<ClipboardContent, BodyError> {
    if bytes.is_empty() {
        return Err(BodyError::Empty);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|e| BodyError::BadImage(e.to_string()))?;
        return Ok(ClipboardContent::image(PngImage { png: bytes.to_vec(), width: img.width(), height: img.height() }));
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
            .map_err(|e| BodyError::BadImage(e.to_string()))?;
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| BodyError::BadImage(e.to_string()))?;
        return Ok(ClipboardContent::image(PngImage { png, width: img.width(), height: img.height() }));
    }
    // RTF — валидный UTF-8, поэтому проверять его надо до текста: иначе
    // разметка форматированного буфера iPhone уедет в буфер компьютера как есть.
    if crate::rtf::looks_like_rtf(bytes) {
        let text = crate::rtf::to_plain_text(&String::from_utf8_lossy(bytes));
        // В RTF без единого символа текста (одна картинка или только
        // оформление) отдавать в буфер нечего.
        if text.trim().is_empty() {
            return Err(BodyError::Empty);
        }
        return Ok(ClipboardContent::text(text));
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(ClipboardContent::text(text)),
        Err(_) => Err(BodyError::Unsupported),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_base62_and_unique() {
        let a = generate_token();
        let b = generate_token();
        assert_eq!(a.len(), 22);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric()));
        assert_ne!(a, b);
    }
}
