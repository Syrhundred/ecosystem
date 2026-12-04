//! HTTP-интерфейс для «Команд» iOS: настоящий HTTP поверх TCP, буфер — заглушка.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eco_clipboard::{ClipboardContent, PngImage};
use eco_sync::shortcuts::{generate_token, ClipboardAccess, ShortcutsEvent, ShortcutsServer, MAX_BODY_BYTES};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

#[derive(Default)]
struct FakeClipboard(Mutex<ClipboardContent>);

impl ClipboardAccess for FakeClipboard {
    fn read(&self) -> Result<ClipboardContent, String> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn write(&self, content: ClipboardContent) -> Result<(), String> {
        *self.0.lock().unwrap() = content;
        Ok(())
    }
}

struct Http {
    status: u16,
    content_type: String,
    body: Vec<u8>,
}

async fn request(addr: SocketAddr, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Http {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    // Сервер может ответить 413 до того, как мы допишем тело — это нормально.
    let _ = stream.write_all(body).await;
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw).await;

    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("no header end");
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    let content_type = head
        .lines()
        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-type:").map(|v| v.trim().to_owned()))
        .unwrap_or_default();
    Http { status, content_type, body: raw[split + 4..].to_vec() }
}

struct Fixture {
    server: ShortcutsServer,
    clipboard: Arc<FakeClipboard>,
    events: mpsc::UnboundedReceiver<ShortcutsEvent>,
    token: String,
}

async fn start() -> Fixture {
    let clipboard = Arc::new(FakeClipboard::default());
    let (tx, events) = mpsc::unbounded_channel();
    let token = generate_token();
    let server = ShortcutsServer::start(
        SocketAddr::from(([127, 0, 0, 1], 0)),
        token.clone(),
        "Test PC".into(),
        clipboard.clone(),
        tx,
    )
    .await
    .unwrap();
    Fixture { server, clipboard, events, token }
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 200, 30, 255]));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

#[tokio::test]
async fn rejects_missing_and_wrong_tokens_slowly() {
    let mut f = start().await;
    let addr = f.server.local_addr();

    let started = Instant::now();
    assert_eq!(request(addr, "GET", "/v1/clipboard", &[], b"").await.status, 401);
    assert!(started.elapsed() >= Duration::from_millis(600), "failed auth must be delayed");

    assert_eq!(request(addr, "GET", "/v1/clipboard?t=wrong", &[], b"").await.status, 401);
    assert_eq!(request(addr, "GET", "/v1/ping", &[("Authorization", "Bearer nope")], b"").await.status, 401);
    assert!(matches!(f.events.recv().await, Some(ShortcutsEvent::Rejected { .. })));
}

#[tokio::test]
async fn ping_accepts_header_or_query_token() {
    let f = start().await;
    let addr = f.server.local_addr();
    let bearer = format!("Bearer {}", f.token);
    let r = request(addr, "GET", "/v1/ping", &[("Authorization", &bearer)], b"").await;
    assert_eq!(r.status, 200);
    assert_eq!(String::from_utf8(r.body).unwrap(), "Ecosystem: Test PC");
    assert_eq!(request(addr, "GET", &format!("/v1/ping?t={}", f.token), &[], b"").await.status, 200);
}

#[tokio::test]
async fn pull_returns_text_image_or_nothing() {
    let mut f = start().await;
    let addr = f.server.local_addr();
    let path = format!("/v1/clipboard?t={}", f.token);

    assert_eq!(request(addr, "GET", &path, &[], b"").await.status, 204);

    *f.clipboard.0.lock().unwrap() = ClipboardContent::text("Привет с ПК");
    let r = request(addr, "GET", &path, &[], b"").await;
    assert_eq!(r.status, 200);
    assert!(r.content_type.starts_with("text/plain"));
    assert_eq!(String::from_utf8(r.body).unwrap(), "Привет с ПК");
    assert!(matches!(f.events.recv().await, Some(ShortcutsEvent::Pulled { .. })));

    let bytes = png(8, 4);
    *f.clipboard.0.lock().unwrap() = ClipboardContent::image(PngImage { png: bytes.clone(), width: 8, height: 4 });
    let r = request(addr, "GET", &path, &[], b"").await;
    assert_eq!((r.status, r.content_type.as_str()), (200, "image/png"));
    assert_eq!(r.body, bytes);
}

#[tokio::test]
async fn push_accepts_text_png_and_jpeg() {
    let mut f = start().await;
    let addr = f.server.local_addr();
    let path = format!("/v1/clipboard?t={}", f.token);

    // «Команды» присылают octet-stream — тип определяется по содержимому.
    let r = request(addr, "POST", &path, &[("Content-Type", "application/octet-stream")], "С айфона".as_bytes()).await;
    assert_eq!(r.status, 200);
    assert_eq!(f.clipboard.0.lock().unwrap().text.as_deref(), Some("С айфона"));
    assert!(matches!(f.events.recv().await, Some(ShortcutsEvent::Pushed { .. })));

    let bytes = png(5, 7);
    assert_eq!(request(addr, "POST", &path, &[], &bytes).await.status, 200);
    let img = f.clipboard.0.lock().unwrap().image.clone().unwrap();
    assert_eq!((img.width, img.height, img.png), (5, 7, bytes));

    let mut jpeg = Vec::new();
    image::RgbImage::from_pixel(16, 9, image::Rgb([200, 10, 10]))
        .write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
        .unwrap();
    assert_eq!(request(addr, "POST", &path, &[], &jpeg).await.status, 200);
    let img = f.clipboard.0.lock().unwrap().image.clone().unwrap();
    assert_eq!((img.width, img.height), (16, 9));
    assert!(img.png.starts_with(b"\x89PNG"), "JPEG must be converted to PNG for the desktop clipboard");
}

/// «Получить буфер обмена» на iPhone отдаёт форматированный текст как RTF:
/// в буфер компьютера должен попасть текст, а не разметка.
#[tokio::test]
async fn push_unwraps_rich_text_from_ios() {
    let f = start().await;
    let addr = f.server.local_addr();
    let path = format!("/v1/clipboard?t={}", f.token);

    let rtf = "{\\rtf1\\ansi\\ansicpg1252\\cocoartf2870\n\\cocoatextscaling1\\cocoaplatform1{\\fonttbl\\f0\\fnil\\fcharset0 .SFUI-Regular;}\n\\f0 \\cf0 LOREM IPSUM}";
    assert_eq!(request(addr, "POST", &path, &[], rtf.as_bytes()).await.status, 200);
    assert_eq!(f.clipboard.0.lock().unwrap().text.as_deref(), Some("LOREM IPSUM"));

    // Оформление без единого символа текста отдавать в буфер нечего.
    let empty = "{\\rtf1\\ansi{\\fonttbl\\f0\\fnil Helvetica;}}";
    assert_eq!(request(addr, "POST", &path, &[], empty.as_bytes()).await.status, 415);

    // Обычный текст, начинающийся с фигурной скобки, — не RTF и остаётся собой.
    let json = r#"{"a": 1}"#;
    assert_eq!(request(addr, "POST", &path, &[], json.as_bytes()).await.status, 200);
    assert_eq!(f.clipboard.0.lock().unwrap().text.as_deref(), Some(json));
}

#[tokio::test]
async fn push_rejects_unknown_binary_empty_and_oversized() {
    let f = start().await;
    let addr = f.server.local_addr();
    let path = format!("/v1/clipboard?t={}", f.token);

    assert_eq!(request(addr, "POST", &path, &[], &[0xff, 0xfe, 0x00, 0x81]).await.status, 415);
    assert_eq!(request(addr, "POST", &path, &[], b"").await.status, 415);
    assert_eq!(request(addr, "POST", &path, &[], &vec![b'a'; MAX_BODY_BYTES + 1]).await.status, 413);
    assert!(f.clipboard.0.lock().unwrap().is_empty(), "rejected requests must not touch the clipboard");
}

#[tokio::test]
async fn token_rotation_invalidates_old_links() {
    let f = start().await;
    let addr = f.server.local_addr();
    let new_token = generate_token();
    f.server.set_token(new_token.clone());
    assert_eq!(request(addr, "GET", &format!("/v1/ping?t={}", f.token), &[], b"").await.status, 401);
    assert_eq!(request(addr, "GET", &format!("/v1/ping?t={new_token}"), &[], b"").await.status, 200);
}

/// С настоящим системным буфером (перезапишет ваш буфер):
/// `cargo test -p eco-sync --test shortcuts -- --ignored`
#[tokio::test]
#[ignore = "touches the real system clipboard"]
async fn live_system_clipboard_round_trip() {
    use eco_clipboard::{ClipboardWatcher, WatcherConfig};

    let (watcher, _changes) = ClipboardWatcher::spawn(WatcherConfig::default()).unwrap();
    let watcher = Arc::new(watcher);
    let (tx, _events) = mpsc::unbounded_channel();
    let token = generate_token();
    let server = ShortcutsServer::start(SocketAddr::from(([127, 0, 0, 1], 0)), token.clone(), "Live".into(), watcher.clone(), tx)
        .await
        .unwrap();
    let path = format!("/v1/clipboard?t={token}");

    // Как команда «Отправить на ПК»: POST с содержимым буфера iPhone.
    let text = format!("из «Команд» {}", std::process::id());
    let r = request(server.local_addr(), "POST", &path, &[("Content-Type", "text/plain")], text.as_bytes()).await;
    assert_eq!(r.status, 200);
    let w = watcher.clone();
    let read = tokio::task::spawn_blocking(move || w.read().unwrap()).await.unwrap();
    assert_eq!(read.text.as_deref(), Some(text.as_str()));

    // Как команда «Вставить с ПК»: GET возвращает текущий буфер компьютера.
    let r = request(server.local_addr(), "GET", &path, &[], b"").await;
    assert_eq!((r.status, String::from_utf8(r.body).unwrap()), (200, text));
}

#[tokio::test]
async fn responses_follow_phone_language() {
    let f = start().await;
    let addr = f.server.local_addr();
    let ru = request(addr, "GET", "/v1/ping?t=bad", &[("Accept-Language", "ru-RU,ru;q=0.9")], b"").await;
    assert!(String::from_utf8(ru.body).unwrap().starts_with("Неверный токен"));
    let en = request(addr, "GET", "/v1/ping?t=bad", &[("Accept-Language", "en-US")], b"").await;
    assert!(String::from_utf8(en.body).unwrap().starts_with("Invalid token"));

    let path = format!("/v1/clipboard?t={}", f.token);
    let r = request(addr, "POST", &path, &[("Accept-Language", "en-GB")], "hi".as_bytes()).await;
    assert_eq!(String::from_utf8(r.body).unwrap(), "Copied to the computer");
}
