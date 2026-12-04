# Ecosystem

Сквозная синхронизация буфера обмена и файлов между Linux, Windows, macOS,
Android и iOS по локальной сети (аналог Universal Clipboard / AirDrop).

## Структура монорепо

```
ecosystem/
├── apps/
│   ├── desktop/                  # ✅ Tauri v2: React/TS UI + Rust backend (трей, drag & drop)
│   │   ├── src/                  #   UI (Vite + React), заглушка для вёрстки в браузере
│   │   └── src-tauri/            #   Rust: ядро приложения, команды, трей
│   └── mobile/                   # ✅ Expo (React Native): iPhone через Expo Go, затем Android
│       ├── App.tsx               #   корень: провайдер клиента + главный экран
│       └── src/                  #   экран, модальные окна, адаптеры expo-* для клиента
│
├── crates/                       # Rust-ядро (Cargo workspace)
│   ├── eco-protocol/             # ✅ serde-зеркало packages/protocol (типы, валидация, хеш, SAS)
│   ├── eco-clipboard/            # ✅ отслеживание/запись буфера (arboard)
│   ├── eco-net/                  # ✅ mDNS + WebSocket + Noise XX, спаривание, сессии
│   ├── eco-transfer/             # ✅ FILE_TRANSFER: offer/accept, чанки, flow control, докачка
│   └── eco-sync/                 # ✅ буфер ⇄ сеть (вкл. крупные картинки); бинарник eco-node
│
├── packages/                     # Общий TypeScript (pnpm workspaces)
│   ├── protocol/                 # ✅ @ecosystem/protocol: типы, кодек, хеши, бинарные фреймы, QR-ссылка
│   ├── client/                   # ✅ @ecosystem/client: Noise XX, сессии, буфер, файлы на TS (для телефона)
│   └── ui-kit/                   # ⏭ общие React-компоненты/хуки (если понадобятся)
│
├── fixtures/protocol/            # ✅ общие фикстуры: их читают тесты и Rust, и TS
│   ├── valid-messages.json       #    должны декодироваться и сериализоваться без потерь
│   ├── invalid-messages.json     #    должны отвергаться с указанным кодом
│   ├── hash-vectors.json         #    contentHash
│   ├── filename-vectors.json     #    санитизация имён файлов
│   └── pairing-vectors.json      #    6-значный код спаривания
│
├── docs/
│   └── protocol.md               # ✅ спецификация протокола с примерами JSON
│
├── Cargo.toml                    # Cargo workspace (crates/* + apps/desktop/src-tauri)
├── package.json                  # корневые скрипты (turbo)
├── pnpm-workspace.yaml           # apps/*, packages/*; nodeLinker: hoisted (для RN)
├── turbo.json                    # граф задач build/test/typecheck
└── tsconfig.base.json            # общий strict-конфиг TS
```

✅ — реализовано на этом шаге, ⏭ — следующие шаги.

### Почему так

* **Два workspace в одном репо.** pnpm управляет JS-пакетами, Cargo — Rust-крейтами.
  Tauri-приложение входит в оба: `apps/desktop` — pnpm-пакет,
  `apps/desktop/src-tauri` — член Cargo workspace (общие `target/` и `Cargo.lock`).
* **`@ecosystem/protocol` — пакет без сборки (just-in-time).** `exports` указывает
  прямо на `src/index.ts`; Vite (Tauri) и Metro (RN) компилируют TypeScript сами.
  Никаких `dist/`, watch-процессов и рассинхронизации.
* **Rust-ядро в `crates/`, а не внутри `src-tauri`.** Крейты тестируются без Tauri
  и потом переиспользуются (например, в CLI/headless-демоне для серверов без GUI).
* **`nodeLinker: hoisted`.** Автолинковка React Native, Gradle и CocoaPods ищут
  пакеты в плоском `node_modules`; симлинки pnpm ломают их регулярно.
* **Протокол описан в TS, реализован дважды — без кодогенерации.** Rust-типы
  (`eco-protocol`) написаны вручную на serde; совместимость гарантируют общие
  фикстуры в `fixtures/protocol/`: каждое валидное сообщение обязано
  декодироваться и сериализоваться обратно без потерь, каждое невалидное —
  отвергаться с тем же кодом ошибки в обеих реализациях.
* **Два клиента протокола: Rust (десктоп) и TypeScript (телефон).** В Expo Go
  нельзя подключить нативный код, поэтому на телефоне протокол реализован на
  TS (`packages/client`, криптография — аудированные @noble). Байтовую
  совместимость проверяет `packages/client/test/interop.test.ts`: TS-клиент
  спаривается с настоящим `eco-node` и гоняет буфер и файлы в обе стороны.
* **Сеть на десктопе — только в Rust.** `eco-net` работает в фоне (трей), даже
  когда WebView закрыт; UI получает события через Tauri.

## Зависимости

### Общие

| Инструмент | Версия   | Установка                                             |
|------------|----------|-------------------------------------------------------|
| Node.js    | ≥ 20     | `nvm install 24`                                      |
| pnpm       | 11.x     | `corepack enable` (версия берётся из `packageManager`) |
| Rust       | ≥ 1.80   | `rustup` (stable)                                     |

### Linux (desktop)

`eco-clipboard` сам по себе системных библиотек не требует: `arboard` говорит
с X11 через `x11rb` и с Wayland через `wl-clipboard-rs` на чистом Rust.
Утилиты `xclip` / `wl-clipboard` **не нужны** — используются те же протоколы
напрямую, без запуска внешних процессов.

Для Tauri (Debian/Ubuntu):

```bash
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

**Wayland:** фоновое чтение буфера требует от композитора протокола
`ext-data-control` / `wlr-data-control` (Sway, Hyprland, KDE Plasma). В
GNOME 46 (проверено на Ubuntu 24.04) его нет, и arboard автоматически
переключается на XWayland. Текст, HTML и изображения там работают, это
проверено интеграционными тестами крейта.

### Windows

Visual Studio Build Tools (MSVC + Windows SDK) и WebView2 (в Windows 11 уже есть).

### macOS

Xcode Command Line Tools: `xcode-select --install`.

### Mobile

Android Studio (SDK 35, NDK), JDK 17; Xcode 16 + CocoaPods для iOS.
Подробности в [`apps/mobile/README.md`](apps/mobile/README.md).

## Команды

```bash
pnpm install                 # JS-зависимости всего монорепо
pnpm --filter @ecosystem/desktop tauri dev     # десктоп-приложение (подробнее: apps/desktop/README.md)
pnpm --filter @ecosystem/mobile start          # мобильное приложение в Expo Go (подробнее: apps/mobile/README.md)
pnpm test                    # тесты всех TS-пакетов (turbo)
pnpm typecheck

cargo test --workspace       # Rust unit-тесты
# интеграционные тесты с реальным буфером (перезапишут ваш буфер!):
cargo test -p eco-clipboard -- --ignored --test-threads=1

# ручная проверка watcher'а
RUST_LOG=eco_clipboard=debug cargo run -p eco-clipboard --example clip -- watch
cargo run -p eco-clipboard --example clip -- set-text "Привет"
```

### eco-node — синхронизация буфера без GUI

```bash
cargo run -p eco-sync --bin eco-node -- --name "Workstation"
```

Запустите на двух машинах в одной сети. Они найдут друг друга через mDNS
(`◎ found …`). Первое подключение — вручную, со спариванием:

```bash
cargo run -p eco-sync --bin eco-node -- --name "Laptop" --connect 192.168.1.15:47001
```

Обе стороны покажут одинаковый код `🔐 Code: 308 750`, подтвердите `y` на обеих.
Дальше устройства соединяются автоматически при появлении в сети, а
скопированный текст и картинки появляются на другой машине.

Команды в stdin:

| команда | действие |
|---|---|
| `sendfile <устройство\|*> <путь>...` | отправить файлы (устройство — префикс id или имя) |
| `y` / `n` | ответ на текущий вопрос (спаривание, входящие файлы) |
| `cancel <id>` | отменить передачу (префикс id) |
| `send <текст>`, `sendimage <file.png>` | поделиться содержимым буфера вручную |
| `peers`, `found`, `paired`, `unpair <id>`, `quit` | служебное |

Ключи и список спаренных устройств лежат в `~/.local/share/ecosystem/`
(`--data-dir`), входящие файлы — в `~/Downloads/Ecosystem` (`--download-dir`).
Флаги: `--port`, `--no-discovery`, `--no-clipboard` (только сеть; удобно для
двух узлов на одной машине), `--accept-files` (принимать файлы без вопроса),
`--accept-all` (спаривание без вопроса — только для отладки!).

Файрвол должен пропускать входящий TCP на порт узла и UDP 5353 (mDNS).

## Документация

* [Спецификация протокола](docs/protocol.md)
* [`eco-clipboard`](crates/eco-clipboard/src/lib.rs): особенности платформ (rustdoc)
