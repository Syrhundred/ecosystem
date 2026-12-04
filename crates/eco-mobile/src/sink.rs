//! Единственный поток, который вызывает код приложения (на Android — Kotlin).
//!
//! # Почему именно один выделенный поток
//!
//! * **Корректность.** Рабочие потоки tokio и `spawn_blocking` создаются и
//!   умирают по мере надобности. Поток, который биндинги присоединили к JVM и
//!   который затем завершился, **обрушивает процесс** на ART. Поток с временем
//!   жизни ровно от `start` до `shutdown` снимает этот класс падений целиком.
//! * **Склейка снимков.** Ядро шлёт полный снимок после каждого события. На
//!   телефоне каждый снимок — это ещё и переход через FFI и `JSON.parse`,
//!   поэтому из пачки накопившихся снимков отдаём только последний.
//! * **Порядок.** Записи в буфер обмена и уведомления приходят в UI в том же
//!   порядке, в каком их породило ядро.

use std::sync::mpsc::{self, Sender, TryRecvError};
use std::thread::JoinHandle;

/// Разовое уведомление поверх снимка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// Короткое сообщение внизу экрана.
    Toast,
    /// То же, но об ошибке.
    Error,
    /// Требуется внимание пользователя (код спаривания, входящие файлы):
    /// приложение поднимает экран или показывает уведомление.
    Attention,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Toast => "toast",
            Self::Error => "error",
            Self::Attention => "attention",
        }
    }
}

/// Куда ядро отдаёт состояние. Реализует приложение.
pub trait EventSink: Send + Sync + 'static {
    /// Полный снимок состояния (JSON, см. [`crate::dto::Snapshot`]).
    fn on_state(&self, snapshot_json: String);
    /// Разовое уведомление; `payload_json` — объект с полем `message`.
    fn on_event(&self, kind: EventKind, payload_json: String);
}

enum Msg {
    State(String),
    Event(EventKind, String),
}

/// Хэндл потока-отправителя. `Drop` останавливает поток и дожидается его —
/// так гарантируется корректное отсоединение от JVM.
pub(crate) struct SinkThread {
    tx: Option<Sender<Msg>>,
    handle: Option<JoinHandle<()>>,
}

impl SinkThread {
    pub(crate) fn spawn(sink: Box<dyn EventSink>) -> Self {
        let (tx, rx) = mpsc::channel::<Msg>();
        let handle = std::thread::Builder::new()
            .name("eco-sink".into())
            .spawn(move || {
                // Блокируемся на первом сообщении, затем забираем всё, что
                // успело накопиться, и схлопываем снимки.
                while let Ok(first) = rx.recv() {
                    let mut batch = vec![first];
                    loop {
                        match rx.try_recv() {
                            Ok(msg) => batch.push(msg),
                            Err(TryRecvError::Empty) => break,
                            // Отправитель ушёл: доигрываем то, что забрали.
                            Err(TryRecvError::Disconnected) => break,
                        }
                    }

                    let mut last_state = None;
                    for msg in batch {
                        match msg {
                            Msg::State(json) => last_state = Some(json),
                            Msg::Event(kind, json) => sink.on_event(kind, json),
                        }
                    }
                    if let Some(json) = last_state {
                        sink.on_state(json);
                    }
                }
            })
            .expect("spawn sink thread");
        Self { tx: Some(tx), handle: Some(handle) }
    }

    pub(crate) fn state(&self, json: String) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::State(json));
        }
    }

    pub(crate) fn event(&self, kind: EventKind, json: String) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Event(kind, json));
        }
    }
}

impl Drop for SinkThread {
    fn drop(&mut self) {
        // Закрываем канал — поток выйдет из recv() и завершится сам.
        self.tx = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
