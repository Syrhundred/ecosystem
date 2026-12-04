//! Файловые утилиты: хеширование, MIME по расширению, уникальные имена.

use std::io::Read;
use std::path::{Path, PathBuf};

use eco_protocol::{Sha256Hex, filename::sanitize_file_name};
use sha2::{Digest, Sha256};

/// SHA-256 файла потоково (в blocking-пуле: большие файлы читаются секундами).
pub(crate) async fn hash_file(path: PathBuf) -> std::io::Result<(Sha256Hex, u64)> {
    tokio::task::spawn_blocking(move || {
        let mut file = std::fs::File::open(&path)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut size = 0u64;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            size += n as u64;
        }
        Ok((Sha256Hex::from_digest(&hasher.finalize()), size))
    })
    .await
    .map_err(std::io::Error::other)?
}

/// Хеширует уже скачанный префикс `.part`-файла (для продолжения потоковой проверки).
pub(crate) async fn hash_prefix(path: PathBuf, len: u64) -> std::io::Result<Sha256> {
    tokio::task::spawn_blocking(move || {
        let mut file = std::fs::File::open(&path)?.take(len);
        let mut hasher = Sha256::new();
        std::io::copy(&mut file, &mut HashWriter(&mut hasher))?;
        Ok(hasher)
    })
    .await
    .map_err(std::io::Error::other)?
}

struct HashWriter<'a>(&'a mut Sha256);

impl std::io::Write for HashWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Резервирует свободное имя в `dir` («name.ext», «name (1).ext», …) и
/// возвращает путь. Пустой файл создаётся атомарно (`create_new`), поэтому
/// два параллельных приёма не получат одно и то же имя.
pub(crate) async fn reserve_unique_path(dir: &Path, untrusted_name: &str) -> std::io::Result<PathBuf> {
    let name = sanitize_file_name(untrusted_name);
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name.as_str(), ""),
    };
    for n in 0..10_000u32 {
        let candidate = if n == 0 { dir.join(&name) } else { dir.join(format!("{stem} ({n}){ext}")) };
        match tokio::fs::OpenOptions::new().write(true).create_new(true).open(&candidate).await {
            Ok(_) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("no free file name"))
}

/// MIME по расширению — для `FileMeta.mime` (информативно, получатель не доверяет).
pub(crate) fn guess_mime(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}
