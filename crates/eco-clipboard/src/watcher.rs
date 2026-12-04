//! Фоновый поток, который владеет системным буфером обмена.
//!
//! # Почему отдельный поток-актор
//!
//! * `arboard::Clipboard` не рассчитан на конкурентный доступ из нескольких
//!   потоков (на Windows это даёт `ClipboardOccupied`).
//! * На **X11** содержимое буфера живёт в процессе-владельце: пока объект
//!   `Clipboard` жив, arboard отвечает на `SelectionRequest` других приложений.
//!   Долгоживущий поток гарантирует, что записанное нами не «исчезнет».
//! * На **Wayland** (data-control) arboard/wl-clipboard-rs держит источник
//!   данных в фоне — принцип тот же.
//!
//! Поэтому ровно один поток создаёт `Clipboard`, опрашивает его по таймеру и
//! обрабатывает команды (`Write` / `Read`) из канала. Внешний код общается с
//! ним через [`ClipboardWatcher`] (дешёвый `Send + Sync` хэндл).
//!
//! # Подавление эха
//!
//! Когда мы пишем в буфер данные, пришедшие с другого устройства, следующий
//! опрос увидит «изменение» и отправит его обратно в сеть → бесконечный цикл.
//! Решение: сразу после записи перечитываем буфер и принимаем прочитанное как
//! новую базовую точку (`last_fp`). Сравниваем именно *прочитанное*, а не
//! записанное: ОС может нормализовать данные (переводы строк на Windows,
//! премультиплицированная альфа в картинках и т.п.).

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use arboard::Clipboard;
use log::{debug, info, warn};

use crate::change;
use crate::content::{fingerprint_image, fingerprint_text, ClipboardContent, Fingerprint, PngImage};
use crate::error::ClipboardError;
use crate::image::{decode_png, encode_png};
use crate::sink::WriteOptions;

#[cfg(all(unix, not(any(target_os = "macos", target_os = "android", target_os = "emscripten"))))]
use arboard::SetExtLinux as _;
#[cfg(target_os = "macos")]
use arboard::SetExtApple as _;
#[cfg(windows)]
use arboard::SetExtWindows as _;

/// Настройки watcher'а.
#[derive(Debug, Clone)]
pub struct WatcherConfig {
    /// Период опроса. 250 мс — незаметно для человека и дёшево по CPU:
    /// на Windows/macOS тик — это один системный вызов.
    pub poll_interval: Duration,
    /// Как часто перепроверять *изображение*, когда ОС не даёт счётчика
    /// изменений (Linux). Чтение картинки там означает передачу PNG через
    /// X11/Wayland и его декодирование, поэтому делаем это реже, чем текст.
    pub image_probe_interval: Duration,
    /// Максимальный размер изображения (сырой RGBA). Больше — не
    /// синхронизируем (такие данные должны идти через FILE_TRANSFER).
    pub max_image_bytes: usize,
    /// Читать ли `text/html` (браузеры, офисные пакеты).
    pub read_html: bool,
}

impl Default for WatcherConfig {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_millis(250),
            image_probe_interval: Duration::from_secs(1),
            max_image_bytes: 64 * 1024 * 1024,
            read_html: true,
        }
    }
}

/// Событие «буфер обмена изменился локально» (пользователь что-то скопировал).
/// Собственные записи через [`ClipboardWatcher::write`] событий не порождают.
#[derive(Debug, Clone)]
pub struct ClipboardChange {
    pub content: ClipboardContent,
    /// `contentHash` для сетевого протокола.
    pub content_hash: String,
    pub captured_at: SystemTime,
}

impl ClipboardChange {
    /// Unix-время в миллисекундах — формат поля `timestamp` в протоколе.
    pub fn captured_at_ms(&self) -> u64 {
        self.captured_at.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
    }
}

enum Command {
    Write {
        content: ClipboardContent,
        options: WriteOptions,
        reply: SyncSender<Result<(), ClipboardError>>,
    },
    Read {
        reply: SyncSender<Result<ClipboardContent, ClipboardError>>,
    },
    Shutdown,
}

/// Хэндл фонового watcher'а. `Send + Sync`, поэтому его можно положить
/// в `tauri::State` и вызывать из команд.
pub struct ClipboardWatcher {
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl ClipboardWatcher {
    /// Запускает фоновый поток. Возвращает хэндл и канал событий об изменениях.
    ///
    /// Ошибка возвращается синхронно, если системный буфер недоступен
    /// (например, нет `DISPLAY`/`WAYLAND_DISPLAY` на Linux).
    pub fn spawn(
        config: WatcherConfig,
    ) -> Result<(Self, Receiver<ClipboardChange>), ClipboardError> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let (init_tx, init_rx) = mpsc::sync_channel(1);

        let thread = thread::Builder::new()
            .name("eco-clipboard".into())
            .spawn(move || {
                // Clipboard создаётся внутри потока и никогда его не покидает.
                let clipboard = match Clipboard::new() {
                    Ok(cb) => {
                        let _ = init_tx.send(Ok(()));
                        cb
                    }
                    Err(e) => {
                        let _ = init_tx.send(Err(ClipboardError::from(e)));
                        return;
                    }
                };
                Worker::new(clipboard, config, event_tx).run(cmd_rx);
            })
            .expect("failed to spawn clipboard thread");

        init_rx.recv().map_err(|_| ClipboardError::WorkerGone)??;
        log_platform_notes();

        Ok((Self { commands: cmd_tx, thread: Some(thread) }, event_rx))
    }

    /// Записывает контент в системный буфер. Блокирует до завершения записи.
    ///
    /// Если присутствует несколько представлений, выбирается самое богатое,
    /// которое arboard умеет записать атомарно: `image` > `html`(+`text` как
    /// alt) > `text`. (arboard не умеет положить картинку и текст одновременно.)
    pub fn write(
        &self,
        content: ClipboardContent,
        options: WriteOptions,
    ) -> Result<(), ClipboardError> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.commands
            .send(Command::Write { content, options, reply })
            .map_err(|_| ClipboardError::WorkerGone)?;
        rx.recv().map_err(|_| ClipboardError::WorkerGone)?
    }

    /// Читает текущее содержимое буфера по запросу (например, при старте UI).
    pub fn read(&self) -> Result<ClipboardContent, ClipboardError> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.commands.send(Command::Read { reply }).map_err(|_| ClipboardError::WorkerGone)?;
        rx.recv().map_err(|_| ClipboardError::WorkerGone)?
    }

    /// Останавливает поток и дожидается его завершения.
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for ClipboardWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Результат одного чтения буфера: сырые данные + их отпечаток.
struct RawRead {
    text: Option<String>,
    html: Option<String>,
    /// `None` и если картинки нет, и если её не перечитывали на этом тике
    /// (тогда `fp.image` унаследован от предыдущего состояния).
    image: Option<arboard::ImageData<'static>>,
    fp: Fingerprint,
    seq: Option<u64>,
}

struct Worker {
    clipboard: Clipboard,
    config: WatcherConfig,
    events: Sender<ClipboardChange>,
    /// Последнее значение счётчика ОС (Windows/macOS).
    last_seq: Option<u64>,
    /// Отпечаток последнего известного состояния буфера.
    last_fp: Option<Fingerprint>,
    last_image_probe: Instant,
}

impl Worker {
    fn new(clipboard: Clipboard, config: WatcherConfig, events: Sender<ClipboardChange>) -> Self {
        Self {
            clipboard,
            config,
            events,
            last_seq: None,
            last_fp: None,
            last_image_probe: Instant::now(),
        }
    }

    fn run(mut self, commands: Receiver<Command>) {
        // Базовая точка: то, что лежало в буфере до старта, не рассылаем.
        self.poll(false);

        loop {
            // recv_timeout одновременно служит таймером опроса и очередью команд.
            match commands.recv_timeout(self.config.poll_interval) {
                Ok(Command::Write { content, options, reply }) => {
                    let _ = reply.send(self.write(&content, options));
                }
                Ok(Command::Read { reply }) => {
                    let result = self
                        .read_raw(true)
                        .map_err(ClipboardError::from)
                        .and_then(|raw| self.to_content(raw));
                    let _ = reply.send(result);
                }
                Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => self.poll(true),
            }
        }
        debug!("clipboard worker stopped");
    }

    /// Один тик опроса.
    fn poll(&mut self, emit: bool) {
        let seq = change::sequence_number();
        // Быстрый путь (Windows/macOS): счётчик не изменился — буфер тот же.
        if seq.is_some() && seq == self.last_seq {
            return;
        }

        // Картинку читаем, если: есть счётчик ОС (значит, изменение точно было),
        // поменялся текст, или подошёл интервал перепроверки (Linux).
        let probe_image = seq.is_some()
            || self.last_fp.is_none()
            || self.last_image_probe.elapsed() >= self.config.image_probe_interval;

        let raw = match self.read_raw(probe_image) {
            Ok(raw) => raw,
            Err(arboard::Error::ClipboardOccupied) => return, // повторим на следующем тике
            Err(e) => {
                debug!("clipboard read failed: {e}");
                return;
            }
        };

        // Linux: текст изменился, а картинку на этом тике не читали —
        // дочитываем, чтобы событие содержало полное состояние.
        let raw = match (&self.last_fp, probe_image) {
            (Some(prev), false) if prev.text != raw.fp.text => match self.read_raw(true) {
                Ok(raw) => raw,
                Err(_) => return,
            },
            _ => raw,
        };

        self.last_seq = raw.seq;
        if Some(raw.fp) == self.last_fp {
            return;
        }
        self.last_fp = Some(raw.fp);

        if !emit {
            return;
        }
        match self.to_content(raw) {
            Ok(content) if !content.is_empty() => {
                let change = ClipboardChange {
                    content_hash: content.content_hash(),
                    content,
                    captured_at: SystemTime::now(),
                };
                debug!("clipboard changed: {}", change.content_hash);
                // Получатель мог уйти — это не повод останавливать watcher
                // (запись по-прежнему нужна).
                let _ = self.events.send(change);
            }
            Ok(_) => debug!("clipboard is empty or holds an unsupported format"),
            Err(e) => warn!("failed to convert clipboard content: {e}"),
        }
    }

    /// Читает буфер. `probe_image = false` пропускает дорогое чтение картинки
    /// и переносит её отпечаток из предыдущего состояния.
    fn read_raw(&mut self, probe_image: bool) -> Result<RawRead, arboard::Error> {
        // Считываем счётчик ДО данных: если буфер поменяется во время чтения,
        // следующий тик увидит новый счётчик и перечитает.
        let seq = change::sequence_number();

        let text = optional(self.clipboard.get_text())?;
        let html =
            if self.config.read_html { optional(self.clipboard.get().html())? } else { None };
        let text_fp = fingerprint_text(text.as_deref(), html.as_deref());

        let (image, image_fp) = match (probe_image, self.last_fp) {
            (false, Some(prev)) => (None, prev.image),
            _ => {
                self.last_image_probe = Instant::now();
                let image = optional(self.clipboard.get_image())?;
                let fp = fingerprint_image(image.as_ref());
                (image, fp)
            }
        };

        Ok(RawRead { text, html, image, fp: Fingerprint { text: text_fp, image: image_fp }, seq })
    }

    /// Сырые данные → формат передачи (RGBA кодируется в PNG только здесь,
    /// то есть только когда изменение действительно произошло).
    fn to_content(&self, raw: RawRead) -> Result<ClipboardContent, ClipboardError> {
        let image = match raw.image {
            Some(img) if img.bytes.len() > self.config.max_image_bytes => {
                warn!(
                    "skipping clipboard image {}x{}: {} bytes exceeds limit {}",
                    img.width,
                    img.height,
                    img.bytes.len(),
                    self.config.max_image_bytes
                );
                None
            }
            Some(img) => Some(PngImage {
                png: encode_png(&img)?,
                width: img.width as u32,
                height: img.height as u32,
            }),
            None => None,
        };
        Ok(ClipboardContent { text: raw.text, html: raw.html, image })
    }

    fn write(
        &mut self,
        content: &ClipboardContent,
        options: WriteOptions,
    ) -> Result<(), ClipboardError> {
        if content.is_empty() {
            return Err(ClipboardError::Empty);
        }

        // Декодируем PNG один раз, до ретраев.
        let decoded = match &content.image {
            Some(img) => {
                let raw = decode_png(&img.png, self.config.max_image_bytes)?;
                if raw.bytes.len() > self.config.max_image_bytes {
                    return Err(ClipboardError::TooLarge {
                        size: raw.bytes.len(),
                        limit: self.config.max_image_bytes,
                    });
                }
                Some(raw)
            }
            None => None,
        };

        retry_occupied(|| {
            let mut set = self.clipboard.set();
            if options.sensitive {
                set = set.exclude_from_history();
            }
            if let Some(raw) = &decoded {
                set.image(raw.clone())
            } else if let Some(html) = &content.html {
                set.html(html.as_str(), content.text.as_deref())
            } else if let Some(text) = &content.text {
                set.text(text.as_str())
            } else {
                unreachable!("checked by is_empty()")
            }
        })?;

        self.adopt_written_state(content, decoded.as_ref());
        Ok(())
    }

    /// Подавление эха: перечитываем буфер и делаем прочитанное базовой точкой.
    ///
    /// На Wayland источник данных регистрируется у композитора асинхронно,
    /// поэтому немедленное чтение может вернуть *старое* содержимое. Ждём,
    /// пока прочитанное станет похоже на записанное (до ~200 мс).
    fn adopt_written_state(
        &mut self,
        written: &ClipboardContent,
        image: Option<&arboard::ImageData<'_>>,
    ) {
        const ATTEMPTS: u32 = 20;
        let mut last = None;

        for _ in 0..ATTEMPTS {
            if let Ok(raw) = self.read_raw(true) {
                let matches = match image {
                    // Пиксели могут измениться при конвертации — сверяем размеры.
                    Some(img) => raw
                        .image
                        .as_ref()
                        .is_some_and(|r| r.width == img.width && r.height == img.height),
                    None if written.html.is_some() => raw.html.is_some(),
                    // Windows может заменить \n на \r\n — сравниваем без \r.
                    None => raw.text.as_deref().map(strip_cr) == written.text.as_deref().map(strip_cr),
                };
                let fp_seq = (raw.fp, raw.seq);
                last = Some(fp_seq);
                if matches {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(10));
        }

        match last {
            Some((fp, seq)) => {
                self.last_fp = Some(fp);
                self.last_seq = seq;
            }
            None => warn!("could not read clipboard back after write; an echo event may follow"),
        }
    }
}

/// `ContentNotAvailable` / `ConversionFailure` — не ошибка, а «этого формата нет».
/// `ClipboardOccupied` пробрасываем, чтобы пропустить тик целиком.
fn optional<T>(result: Result<T, arboard::Error>) -> Result<Option<T>, arboard::Error> {
    match result {
        Ok(v) => Ok(Some(v)),
        Err(arboard::Error::ContentNotAvailable | arboard::Error::ConversionFailure) => Ok(None),
        Err(arboard::Error::ClipboardOccupied) => Err(arboard::Error::ClipboardOccupied),
        Err(e) => {
            debug!("clipboard format read error (treated as absent): {e}");
            Ok(None)
        }
    }
}

/// На Windows буфер может быть кратковременно открыт другим процессом.
fn retry_occupied<T>(
    mut f: impl FnMut() -> Result<T, arboard::Error>,
) -> Result<T, arboard::Error> {
    let mut attempt = 0;
    loop {
        match f() {
            Err(arboard::Error::ClipboardOccupied) if attempt < 5 => {
                attempt += 1;
                thread::sleep(Duration::from_millis(20 * attempt));
            }
            other => return other,
        }
    }
}

fn strip_cr(s: &str) -> String {
    s.replace('\r', "")
}

fn log_platform_notes() {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        match (std::env::var_os("WAYLAND_DISPLAY"), std::env::var_os("DISPLAY")) {
            (Some(_), _) => info!(
                "Wayland session: using the data-control protocol if the compositor supports it \
                 (wlroots-based, KDE, Hyprland); otherwise falling back to XWayland"
            ),
            (None, Some(_)) => info!("X11 session: using the CLIPBOARD selection via x11rb"),
            (None, None) => warn!("neither WAYLAND_DISPLAY nor DISPLAY is set"),
        }
    }
    #[cfg(windows)]
    info!("Windows: change detection via GetClipboardSequenceNumber");
    #[cfg(target_os = "macos")]
    info!("macOS: change detection via NSPasteboard.changeCount");
}
