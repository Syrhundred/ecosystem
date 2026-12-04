//! Тесты против настоящего системного буфера обмена. Нужна графическая
//! сессия, и они перезаписывают ваш буфер — поэтому `#[ignore]`:
//!
//! ```bash
//! cargo test -p eco-clipboard -- --ignored --test-threads=1
//! ```

use std::time::Duration;

use eco_clipboard::{ClipboardContent, ClipboardWatcher, PngImage, WatcherConfig, WriteOptions};

fn fast_config() -> WatcherConfig {
    WatcherConfig {
        poll_interval: Duration::from_millis(50),
        image_probe_interval: Duration::from_millis(200),
        ..Default::default()
    }
}

#[test]
#[ignore = "touches the real system clipboard"]
fn own_writes_do_not_echo() {
    let (watcher, changes) = ClipboardWatcher::spawn(fast_config()).unwrap();

    let text = format!("eco-echo-test-{}", std::process::id());
    watcher.write(ClipboardContent::text(text.clone()), WriteOptions::default()).unwrap();

    // Несколько тиков опроса: собственная запись не должна породить событие.
    assert!(
        changes.recv_timeout(Duration::from_millis(600)).is_err(),
        "watcher echoed its own write"
    );
    assert_eq!(watcher.read().unwrap().text.as_deref(), Some(text.as_str()));
}

#[test]
#[ignore = "touches the real system clipboard"]
fn external_change_is_reported() {
    let (watcher, changes) = ClipboardWatcher::spawn(fast_config()).unwrap();

    // Второй экземпляр играет роль «другого приложения».
    let (other, _other_changes) = ClipboardWatcher::spawn(fast_config()).unwrap();
    let text = format!("eco-external-{}", std::process::id());
    other.write(ClipboardContent::text(text.clone()), WriteOptions::default()).unwrap();

    let change = changes.recv_timeout(Duration::from_secs(2)).expect("no change event");
    assert_eq!(change.content.text.as_deref(), Some(text.as_str()));
    assert_eq!(change.content_hash, change.content.content_hash());
    drop(watcher);
}

#[test]
#[ignore = "touches the real system clipboard"]
fn image_roundtrip_and_no_echo() {
    let (watcher, changes) = ClipboardWatcher::spawn(fast_config()).unwrap();

    // Фикстура: RGBA-градиент 64x32.
    let png = include_bytes!("fixtures/gradient.png").to_vec();
    watcher
        .write(ClipboardContent::image(PngImage { png, width: 64, height: 32 }), WriteOptions::default())
        .unwrap();

    assert!(
        changes.recv_timeout(Duration::from_millis(800)).is_err(),
        "watcher echoed its own image write"
    );
    let read = watcher.read().unwrap();
    let img = read.image.expect("image must be readable back");
    assert_eq!((img.width, img.height), (64, 32));
}
