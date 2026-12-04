# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

Ecosystem — clipboard and file sync across Linux/Windows/macOS/Android/iOS over the LAN
(Universal Clipboard / AirDrop alternative). Two workspaces in one repo: pnpm (JS) and
Cargo (Rust). `apps/desktop` belongs to both — `apps/desktop/src-tauri` is a Cargo member,
so `target/` and `Cargo.lock` at the repo root are shared.

## Commands

```bash
pnpm install                                    # all JS deps (nodeLinker: hoisted)

pnpm --filter @ecosystem/desktop tauri dev      # desktop app (Rust core + UI, hot reload)
pnpm --filter @ecosystem/desktop dev            # UI only in a browser; src/mock.ts stands in
                                                #   for Rust (?mock=pairing|offer|empty)
pnpm --filter @ecosystem/mobile start           # Expo Go on a phone (add -- --tunnel if needed)

pnpm test                                       # vitest in every TS package (via turbo)
pnpm typecheck
pnpm --filter @ecosystem/protocol test          # one package
pnpm --filter @ecosystem/protocol exec vitest run src/conformance.test.ts -t 'pairing codes'

cargo test --workspace                          # Rust unit + integration tests
cargo test -p eco-net --test node               # one test target
cargo test -p eco-clipboard -- --ignored --test-threads=1   # real system clipboard;
                                                #   needs a GUI session and OVERWRITES your clipboard
cargo check -p eco-mobile --target aarch64-linux-android     # Android core (no NDK needed: check does not link)
cargo run -p eco-sync --bin eco-node -- --name "Workstation"  # headless daemon, see README
```

There is no linter: `turbo run lint` is a no-op (no package defines a `lint` script).
`cargo check --workspace --all-targets` (`pnpm rust:check`) is the fast Rust gate.

`packages/client/test/interop.test.ts` spawns the real `eco-node` binary and fails with
"build it first" unless you run `cargo build --release -p eco-sync` beforehand — so a bare
`pnpm test` fails on a clean checkout until that binary exists.

`ECO_DEV_AUTO_ACCEPT=1` (debug builds only) auto-accepts pairing and incoming files, which
makes desktop ⇄ `eco-node` end-to-end runs scriptable.

## Architecture

### The protocol is implemented three times, kept in sync by fixtures

`docs/protocol.md` is the spec (why); `packages/protocol/src/messages.ts` is the source of
truth for message shape. There is **no codegen**:

* `packages/protocol` — TypeScript types, codec, hashing, binary frames, `eco://pair` links.
* `crates/eco-protocol` — hand-written serde mirror of the same.
* `packages/client` — full TS protocol client (Noise, sessions, transfers) for the phone,
  because Expo Go cannot load native code; crypto is `@noble/*`.

Compatibility is enforced by shared fixtures in `fixtures/protocol/*.json`, read by both
`crates/eco-protocol/tests/conformance.rs` and `packages/protocol/src/conformance.test.ts`:
every valid message must decode and re-encode losslessly, every invalid one must be rejected
with the same error code in both languages. **Touching a message type means editing the TS
types, the Rust structs, the fixtures and `docs/protocol.md` together.** Wire-breaking changes
require bumping `PROTOCOL_VERSION` in `packages/protocol/src/constants.ts` (and its Rust
counterpart); adding fields/MIME types is backwards compatible (unknown fields are ignored,
unknown `type` → non-fatal `ERROR unsupported_type`).

`packages/client/test/interop.test.ts` is the byte-level cross-check: the TS client pairs with
a real `eco-node` process and moves clipboard content and files both ways.

### Transport stack (see docs/protocol.md §1)

mDNS `_ecosystem._tcp` → WebSocket `ws://<ip>:<port>/eco/v1` (binary only) →
`Noise_XX_25519_AESGCM_SHA256` → logical frames (`0x00` JSON message, `0x01` binary FILE_CHUNK),
fragmented to fit 64 KiB Noise messages. Noise instead of TLS because LAN devices have no CA
certs and React Native's `WebSocket` cannot pin a custom trust store. Trust = peer's static
public key in the local trust store; first contact requires a 6-digit SAS code confirmed on
**both** devices (no TOFU) — unless the initiator presents the one-time token from the peer's
QR code (`eco://pair?...&t=`), which authenticates it the other way round and pairs silently.

### Rust crates (crates/, layered bottom-up)

| crate | role |
|---|---|
| `eco-protocol` | types, validation, `contentHash`, binary frames, pairing code |
| `eco-clipboard` | watch/write the system clipboard (arboard); platform quirks documented in its `lib.rs` |
| `eco-net` | mDNS discovery, WebSocket + Noise, pairing, sessions, trust store |
| `eco-transfer` | FILE_TRANSFER: offers, chunking, credit-based flow control, resume, in-memory receive |
| `eco-sync` | clipboard ⇄ network glue + the `eco-node` headless binary + the iOS Shortcuts HTTP server |
| `eco-mobile` | facade over the above for the Android foreground service: `EcoCore` actions + a JSON state snapshot |

The crates deliberately live outside `src-tauri` so they are testable without Tauri and reusable
by the headless daemon — and, since `eco-mobile`, by Android too.

**Cargo features carve out the desktop-only parts** so the core cross-compiles for Android, where
`arboard` does not build and the clipboard lives in Kotlin:

* `eco-clipboard/system` (default) — the arboard-backed watcher. Without it the crate is just the
  platform-independent half: `ClipboardContent`, PNG parsing, `contentHash`, and the
  `ClipboardSink` write trait.
* `eco-sync/system-clipboard` and `eco-sync/shortcuts` (both default) — the system watcher and the
  iOS Shortcuts HTTP server (`axum`/`image`). `ClipboardSync::start` keeps its desktop signature;
  `start_with` takes any `ClipboardSink`.

`cargo check -p eco-mobile --target aarch64-linux-android` does not link, so it verifies the whole
Android graph with no Android SDK or NDK installed. `crates/eco-mobile/tests/pairing.rs` runs an
`EcoCore` against a real `eco_net::Node` in one process — the only fast feedback loop for the
mobile core, since an APK cannot be built or run on a dev machine without the Android toolchain.

### Desktop (apps/desktop)

Rust is the single source of truth. The UI holds no state: it gets a full snapshot at startup
(`get_snapshot`) and after every change (event `eco://state`), and acts via `invoke`. So the
window can be closed and reopened at any time while the tray keeps syncing.
`src-tauri/src/dto.rs` ↔ `src/api.ts` must be edited as a pair. One event loop in
`src-tauri/src/core.rs` drives node → transfers → clipboard → UI.

File/folder pickers and "show in folder" run in Rust, never through the WebView, which is why
the WebView capabilities (`capabilities/default.json`) stay minimal.

### Mobile (apps/mobile)

Expo SDK 57 / React Native, all networking in `packages/client`. `src/platform.ts` supplies the
`EcoClient` adapters (AsyncStorage + `expo-secure-store` keychain, streaming
`expo-file-system` FileHandle I/O, WebSocket); `src/polyfills.ts` provides
`crypto.getRandomValues` for `@noble`. Expo Go limits shape the feature set (no mDNS, phone is
always the initiator, manual clipboard send) — see `apps/mobile/README.md`. Screens live in
`src/screens/`, **not** Expo Router (`apps/mobile/AGENTS.md` describes Expo Router generically;
this app does not use it).

## Conventions

* Comments, rustdoc and docs are written in Russian, and they explain *why*, not *what*. Match
  that when editing.
* User-facing strings are localized en/ru through `packages/i18n` (plus `src-tauri/src/i18n.rs`
  for tray/notifications) — no `Intl.PluralRules`, Hermes support is incomplete.
* `@ecosystem/*` packages have no build step: `exports` points straight at `src/index.ts`, and
  Vite/Metro compile the TS. Never add a `dist/`.
* pnpm uses `nodeLinker: hoisted` and pins one React version (`overrides`) because React Native
  autolinking breaks on symlinks and duplicate React gives "Invalid hook call".
