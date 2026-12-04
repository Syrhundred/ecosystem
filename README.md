# Ecosystem

**English** · [Русский](README.ru.md)

Clipboard and file sync between Linux, Windows, macOS, Android and iOS over the
local network — an open alternative to Universal Clipboard and AirDrop. No cloud,
no account: devices find each other with mDNS, pair once with a 6-digit code, and
talk over an end-to-end encrypted channel (Noise XX).

![Ecosystem desktop app](docs/images/desktop.png)

> The screenshot shows the desktop UI running in the browser on mock data.

## What it does

- **Shared clipboard.** Copy text or an image on one device, paste it on another;
  large images travel as separate binary frames.
- **File transfer.** Drag & drop files onto a device; offer/accept, chunking,
  flow control and resume after a dropped connection.
- **Pairing without a server.** Both sides show the same short code (SAS) — confirm
  it on each and the devices trust each other from then on, reconnecting
  automatically when they meet on the network.
- **Runs in the background.** On desktop the network stack lives in Rust behind
  the tray icon and keeps working when the window is closed.

## Monorepo layout

```
ecosystem/
├── apps/
│   ├── desktop/            # Tauri v2: React/TS UI + Rust backend (tray, drag & drop)
│   └── mobile/             # Expo (React Native): iPhone via Expo Go, then Android
├── crates/                 # Rust core (Cargo workspace)
│   ├── eco-protocol/       # serde mirror of packages/protocol (types, validation, hashes, SAS)
│   ├── eco-clipboard/      # clipboard watching / writing (arboard)
│   ├── eco-net/            # mDNS + WebSocket + Noise XX, pairing, sessions
│   ├── eco-transfer/       # FILE_TRANSFER: offer/accept, chunks, flow control, resume
│   ├── eco-sync/           # clipboard ⇄ network; the headless `eco-node` binary
│   └── eco-mobile/         # mobile facade over the core for the Android foreground service
├── packages/               # shared TypeScript (pnpm workspaces)
│   ├── protocol/           # @ecosystem/protocol: types, codec, hashes, binary frames, QR link
│   ├── client/             # @ecosystem/client: Noise XX, sessions, clipboard, files in TS (for phones)
│   └── i18n/               # shared localization (en/ru): plurals, byte/time formatting
├── fixtures/protocol/      # shared fixtures read by both the Rust and the TS test suites
└── docs/protocol.md        # protocol spec with JSON examples
```

## Design decisions

- **One protocol, two implementations, no codegen.** The protocol is described in
  TypeScript and hand-mirrored in Rust with serde. Compatibility is enforced by
  shared fixtures in `fixtures/protocol/`: every valid message must round-trip
  losslessly and every invalid one must be rejected with the same error code in
  both implementations.
- **Byte-level interop is tested, not assumed.** `packages/client/test/interop.test.ts`
  pairs the TypeScript client with a real `eco-node` and moves clipboard data and
  files in both directions. The TS client uses the audited `@noble` crypto libraries.
- **The Rust core lives in `crates/`, not inside `src-tauri`.** Crates are tested
  without Tauri and reused by the headless `eco-node` daemon.
- **Two workspaces in one repo.** pnpm manages JS packages, Cargo manages crates;
  `apps/desktop/src-tauri` is a member of the Cargo workspace, so `target/` and
  `Cargo.lock` are shared.
- **`@ecosystem/protocol` has no build step.** Its `exports` point at
  `src/index.ts`; Vite (desktop) and Metro (mobile) compile it themselves.
- **`nodeLinker: hoisted`.** React Native autolinking, Gradle and CocoaPods expect
  a flat `node_modules`.

## Requirements

| Tool    | Version | Install                                          |
|---------|---------|--------------------------------------------------|
| Node.js | ≥ 20    | `nvm install 24`                                 |
| pnpm    | 11.x    | `corepack enable` (version comes from `packageManager`) |
| Rust    | ≥ 1.80  | `rustup` (stable)                                |

**Linux.** `eco-clipboard` needs no system libraries — `arboard` speaks X11 via
`x11rb` and Wayland via `wl-clipboard-rs` in pure Rust, so `xclip` /
`wl-clipboard` are not required. For Tauri on Debian/Ubuntu:

```bash
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

On Wayland, background clipboard reading needs the `ext-data-control` /
`wlr-data-control` protocol (Sway, Hyprland, KDE Plasma). GNOME 46 lacks it;
arboard then falls back to XWayland, where text, HTML and images still work.

**Windows.** Visual Studio Build Tools (MSVC + Windows SDK) and WebView2.
**macOS.** `xcode-select --install`.
**Mobile.** Android Studio (SDK 35, NDK), JDK 17; Xcode 16 + CocoaPods for iOS —
see [`apps/mobile/README.md`](apps/mobile/README.md).

## Commands

```bash
pnpm install                                   # JS deps for the whole monorepo
pnpm --filter @ecosystem/desktop tauri dev     # desktop app (see apps/desktop/README.md)
pnpm --filter @ecosystem/mobile start          # mobile app in Expo Go (see apps/mobile/README.md)
pnpm test                                      # tests for all TS packages (turbo)
pnpm typecheck

cargo test --workspace                         # Rust unit tests
# integration tests against the real clipboard (they overwrite it!):
cargo test -p eco-clipboard -- --ignored --test-threads=1
```

### eco-node — clipboard sync without a GUI

```bash
cargo run -p eco-sync --bin eco-node -- --name "Workstation"
```

Run it on two machines on the same network; they discover each other over mDNS.
Pair the first time by connecting manually:

```bash
cargo run -p eco-sync --bin eco-node -- --name "Laptop" --connect 192.168.1.15:47001
```

Both sides print the same code (`🔐 Code: 308 750`); confirm with `y` on each.
From then on they reconnect automatically and copied text and images show up on
the other machine.

| stdin command | action |
|---|---|
| `sendfile <device\|*> <path>...` | send files (device = id prefix or name) |
| `y` / `n` | answer the current prompt (pairing, incoming files) |
| `cancel <id>` | cancel a transfer (id prefix) |
| `send <text>`, `sendimage <file.png>` | share clipboard content manually |
| `peers`, `found`, `paired`, `unpair <id>`, `quit` | housekeeping |

Keys and paired devices live in `~/.local/share/ecosystem/` (`--data-dir`),
incoming files go to `~/Downloads/Ecosystem` (`--download-dir`). Other flags:
`--port`, `--no-discovery`, `--no-clipboard` (network only — handy for two nodes
on one machine), `--accept-files`, `--accept-all` (pair without asking — debugging
only). The firewall must allow inbound TCP on the node's port and UDP 5353 (mDNS).

## Docs

- [Protocol specification](docs/protocol.md)
- [`eco-clipboard`](crates/eco-clipboard/src/lib.rs): platform notes (rustdoc)

## License

[MIT](LICENSE)
