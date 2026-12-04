use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_millis(200);

/// Ограничивает частоту событий прогресса (UI не нужно 1000 событий в секунду).
#[derive(Default)]
pub(crate) struct Throttle {
    last: Option<Instant>,
}

impl Throttle {
    /// `true`, если пора отправить событие. `force` — финальное значение.
    pub fn ready(&mut self, force: bool) -> bool {
        let now = Instant::now();
        if force || self.last.map_or(true, |t| now.duration_since(t) >= INTERVAL) {
            self.last = Some(now);
            true
        } else {
            false
        }
    }
}
