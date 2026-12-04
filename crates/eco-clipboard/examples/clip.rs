//! Демо-утилита для ручной проверки на каждой ОС.
//!
//! ```bash
//! RUST_LOG=eco_clipboard=debug cargo run -p eco-clipboard --example clip -- watch
//! cargo run -p eco-clipboard --example clip -- set-text "Привет из Rust"
//! cargo run -p eco-clipboard --example clip -- set-html "<b>bold</b>" "bold"
//! cargo run -p eco-clipboard --example clip -- set-image ./picture.png
//! cargo run -p eco-clipboard --example clip -- get
//! ```
//!
//! На X11 после `set-*` процесс держит буфер ещё 10 секунд — иначе данные
//! исчезнут вместе с процессом (особенность X11, см. документацию крейта).

use std::time::Duration;

use eco_clipboard::{ClipboardContent, ClipboardWatcher, PngImage, WatcherConfig, WriteOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let (watcher, changes) = ClipboardWatcher::spawn(WatcherConfig::default())?;

    match args.first().map(String::as_str) {
        Some("watch") | None => {
            println!("Watching clipboard, Ctrl+C to exit…");
            for change in changes {
                let c = &change.content;
                println!(
                    "[{}] hash={} bytes={} text={:?} html={} image={}",
                    change.captured_at_ms(),
                    &change.content_hash[..16],
                    c.byte_len(),
                    c.text.as_deref().map(|t| truncate(t, 60)),
                    c.html.as_ref().map_or("-".into(), |h| format!("{} chars", h.len())),
                    c.image.as_ref().map_or("-".into(), |i| format!(
                        "{}x{} ({} KiB png)",
                        i.width,
                        i.height,
                        i.png.len() / 1024
                    )),
                );
            }
        }
        Some("get") => println!("{:#?}", watcher.read()?),
        Some("set-text") => {
            let text = args.get(1).ok_or("usage: set-text <text>")?;
            watcher.write(ClipboardContent::text(text.as_str()), WriteOptions::default())?;
            hold();
        }
        Some("set-html") => {
            let html = args.get(1).ok_or("usage: set-html <html> [alt-text]")?;
            let alt = args.get(2).cloned();
            watcher.write(ClipboardContent::html(html.as_str(), alt), WriteOptions::default())?;
            hold();
        }
        Some("set-image") => {
            let path = args.get(1).ok_or("usage: set-image <file.png>")?;
            let png = std::fs::read(path)?;
            // Размеры для метаданных; watcher всё равно декодирует PNG сам.
            let (width, height) = png_size(&png).ok_or("not a PNG file")?;
            watcher.write(
                ClipboardContent::image(PngImage { png, width, height }),
                WriteOptions::default(),
            )?;
            hold();
        }
        Some(other) => return Err(format!("unknown command: {other}").into()),
    }
    Ok(())
}

fn hold() {
    println!("Written. Holding clipboard ownership for 10s (paste somewhere now)…");
    std::thread::sleep(Duration::from_secs(10));
}

fn truncate(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_owned(),
    }
}

/// Ширина/высота из IHDR-чанка (байты 16..24 PNG-файла).
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let w = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(png[20..24].try_into().ok()?);
    Some((w, h))
}
