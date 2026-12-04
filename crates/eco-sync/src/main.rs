//! `eco-node` — headless-узел Ecosystem: синхронизирует буфер обмена и
//! принимает/отправляет файлы в локальной сети. Полезен на машинах без
//! GUI-приложения и для отладки протокола.
//!
//! ```text
//! eco-node [--name NAME] [--data-dir DIR] [--download-dir DIR] [--port PORT]
//!          [--connect HOST:PORT]... [--no-discovery] [--no-clipboard]
//!          [--accept-all] [--accept-files] [--qr-token]
//! ```
//!
//! Команды в stdin: `peers`, `found`, `paired`, `send <текст>`,
//! `sendfile <устройство|*> <путь>...`, `sendimage <file.png>`, `cancel <id>`,
//! `unpair <id>`, `y`/`n` (ответ на текущий запрос), `quit`.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use eco_clipboard::{ClipboardContent, ClipboardWatcher, PngImage, WatcherConfig};
use eco_net::{default_device_name, Identity, Node, NodeConfig, NodeEvent, TrustStore};
use eco_protocol::{messages::now_ms, Body, DeviceId, FileRejectReason, TransferId};
use eco_sync::{ClipboardSync, SyncActivity};
use eco_transfer::{Destination, TransferConfig, TransferDirection, TransferEvent, TransferManager};
use tokio::io::{AsyncBufReadExt, BufReader};

struct Args {
    name: String,
    data_dir: PathBuf,
    download_dir: PathBuf,
    port: u16,
    connect: Vec<SocketAddr>,
    discovery: bool,
    clipboard: bool,
    accept_all: bool,
    accept_files: bool,
    qr_token: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        name: default_device_name(),
        data_dir: default_data_dir(),
        download_dir: default_download_dir(),
        port: 0,
        connect: Vec::new(),
        discovery: true,
        clipboard: true,
        accept_all: false,
        accept_files: false,
        qr_token: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |flag: &str| it.next().ok_or_else(|| format!("{flag} requires a value"));
        match arg.as_str() {
            "--name" => args.name = value("--name")?,
            "--data-dir" => args.data_dir = value("--data-dir")?.into(),
            "--download-dir" => args.download_dir = value("--download-dir")?.into(),
            "--port" => args.port = value("--port")?.parse().map_err(|e| format!("--port: {e}"))?,
            "--connect" => {
                args.connect.push(value("--connect")?.parse().map_err(|e| format!("--connect: {e}"))?)
            }
            "--no-discovery" => args.discovery = false,
            "--no-clipboard" => args.clipboard = false,
            "--accept-all" => args.accept_all = true,
            "--accept-files" => args.accept_files = true,
            "--qr-token" => args.qr_token = true,
            "-h" | "--help" => {
                println!("{}", include_str!("main.rs").lines().skip(5).take(4).collect::<Vec<_>>().join("\n"));
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(args)
}

/// Вопрос пользователю, на который отвечают `y`/`n`.
enum Prompt {
    Pairing(u64),
    Offer { from: DeviceId, transfer_id: TransferId },
}

/// Состояние консоли: очередь вопросов и активные передачи.
#[derive(Default)]
struct Console {
    prompts: VecDeque<Prompt>,
    /// transfer id → (пир, последний напечатанный процент).
    transfers: HashMap<TransferId, (DeviceId, u64)>,
    /// transfer id → (начало, байт к передаче) — для скорости.
    timing: HashMap<TransferId, (std::time::Instant, u64)>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,mdns_sd=warn")).init();
    let args = parse_args()?;

    let identity = Identity::load_or_create(&args.data_dir.join("identity.json"))?;
    let trust = Arc::new(TrustStore::open(args.data_dir.join("trusted-devices.json"))?);

    let mut config = NodeConfig::new(identity, args.name.clone());
    config.listen_addr = SocketAddr::from(([0, 0, 0, 0], args.port));
    config.trust = trust;
    config.discovery = args.discovery;
    config.auto_connect = args.discovery;
    let (node, mut node_events) = Node::start(config).await?;
    let (transfers, mut transfer_events) = TransferManager::new(node.clone(), TransferConfig::default());

    println!("━━ {} ({})", node.device().name, node.device().id);
    println!("   listening on {}, data in {}", node.local_addr(), args.data_dir.display());
    println!("   downloads go to {}", args.download_dir.display());

    // Токен и отпечаток — всё, что нужно, чтобы собрать eco://pair-ссылку для
    // телефона: у headless-узла экрана нет, поэтому он печатает их в консоль.
    if args.qr_token {
        println!("   fingerprint {}", node.fingerprint());
        println!("   pairing token {}", node.issue_pairing_token());
    }

    let clipboard = if args.clipboard {
        let (watcher, changes) = ClipboardWatcher::spawn(WatcherConfig::default())?;
        Some((Arc::new(watcher), changes))
    } else {
        println!("   clipboard disabled (--no-clipboard): received content is only printed");
        None
    };
    let (sync, mut activity) = ClipboardSync::start(node.clone(), transfers.clone(), clipboard);
    tokio::spawn(async move {
        while let Some(a) = activity.recv().await {
            match a {
                SyncActivity::Sent { peers, summary, .. } => println!("⇡ clipboard {summary} → {peers} device(s)"),
                SyncActivity::Applied { from, summary, .. } => println!("⇣ clipboard ← {}: {summary}", short(&from)),
                SyncActivity::Received { from, summary, .. } => println!("✉ clipboard from {}: {summary}", short(&from)),
                SyncActivity::Skipped { reason } => println!("⚠ {reason}"),
            }
        }
    });

    for addr in args.connect.clone() {
        let n = node.clone();
        tokio::spawn(async move {
            match n.connect(addr).await {
                Ok(p) => log::info!("connected to {} at {addr}", p.device.name),
                Err(e) => println!("✗ connect {addr}: {e}"),
            }
        });
    }

    let mut stdin = BufReader::new(tokio::io::stdin()).lines();
    let mut console = Console::default();
    let mut stdin_open = true;

    loop {
        tokio::select! {
            event = node_events.recv() => {
                let Some(event) = event else { break };
                let Some(event) = transfers.handle_event(event).await else { continue };
                if sync.handle_event(&event).await {
                    continue;
                }
                print_node_event(&node, &event, args.accept_all, &mut console);
            }
            Some(event) = transfer_events.recv() => {
                if sync.handle_transfer_event(&event).await {
                    continue;
                }
                on_transfer_event(&transfers, event, &args, &mut console).await;
            }
            // После EOF (запуск как сервис, stdin закрыт) ветка отключается.
            line = stdin.next_line(), if stdin_open => match line {
                Ok(Some(line)) => {
                    if !handle_command(&node, &transfers, &sync, &args, line.trim(), &mut console).await {
                        break;
                    }
                }
                _ => stdin_open = false,
            },
            _ = shutdown_signal() => break,
        }
    }

    println!("shutting down…");
    node.shutdown().await;
    // Даём сессиям отправить WebSocket Close.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    Ok(())
}

fn short(id: &DeviceId) -> &str {
    &id.as_str()[..8]
}

fn print_node_event(node: &Node, event: &NodeEvent, accept_all: bool, console: &mut Console) {
    match event {
        NodeEvent::PeerDiscovered(p) => println!(
            "◎ found {} ({:?}) {}{}",
            p.name,
            p.platform,
            p.addrs.first().map(|a| a.to_string()).unwrap_or_default(),
            if p.paired { " [paired]" } else { "" }
        ),
        NodeEvent::PeerLost { device_id } => println!("◌ lost {device_id}"),
        NodeEvent::PairingRequested(req) => {
            let who = req
                .device
                .as_ref()
                .map(|d| format!("{} ({:?})", d.name, d.platform))
                .or_else(|| req.name_hint.clone())
                .unwrap_or_else(|| req.addr.to_string());
            println!();
            println!("🔐 Pairing request from {who}");
            println!("   Code: {} {}", &req.code[..3], &req.code[3..]);
            if accept_all {
                println!("   auto-accepted (--accept-all)");
                node.respond_pairing(req.id, true);
            } else {
                println!("   Does the other device show the same code? [y/n]");
                console.prompts.push_back(Prompt::Pairing(req.id));
            }
        }
        NodeEvent::PairedByToken { device } => {
            println!("🔐 paired with {} ({:?}) by QR token", device.name, device.platform);
        }
        NodeEvent::PairingCancelled { id } => {
            console.prompts.retain(|p| !matches!(p, Prompt::Pairing(x) if x == id));
            println!("🔐 pairing request cancelled");
        }
        NodeEvent::PeerConnected(p) => {
            println!("● connected: {} ({:?}, {:?}) {}", p.device.name, p.device.platform, p.direction, p.addr)
        }
        NodeEvent::PeerDisconnected { device_id, reason } => println!("○ disconnected: {device_id} ({reason})"),
        NodeEvent::Message { from, message } => match &message.body {
            Body::Error(e) => println!("✗ error from {}: {:?} {}", short(from), e.code, e.message),
            _ => println!("✉ {} from {}", message.type_name(), short(from)),
        },
        NodeEvent::FileChunk { .. } => {}
    }
}

async fn on_transfer_event(transfers: &TransferManager, event: TransferEvent, args: &Args, console: &mut Console) {
    match event {
        TransferEvent::Offered(offer) => {
            let names: Vec<_> = offer.files.iter().map(|f| f.name.as_str()).collect();
            println!();
            println!(
                "📥 {} offers {} file(s), {}: {}",
                short(&offer.from),
                offer.files.len(),
                human(offer.total_size),
                names.join(", ")
            );
            if args.accept_files {
                println!("   auto-accepted (--accept-files)");
                let dest = Destination::Directory(args.download_dir.clone());
                if let Err(e) = transfers.accept(&offer.from, &offer.transfer_id, dest).await {
                    println!("✗ {e}");
                }
            } else {
                println!("   Accept into {}? [y/n]", args.download_dir.display());
                console.prompts.push_back(Prompt::Offer { from: offer.from, transfer_id: offer.transfer_id });
            }
        }
        TransferEvent::Started { transfer_id, peer, direction, total, resumed_bytes } => {
            let arrow = if direction == TransferDirection::Send { "⇡" } else { "⇣" };
            let resumed = if resumed_bytes > 0 { format!(", resuming from {}", human(resumed_bytes)) } else { String::new() };
            println!("{arrow} transfer {} started: {}{resumed}", &transfer_id.as_str()[..8], human(total));
            console.timing.insert(transfer_id.clone(), (std::time::Instant::now(), total - resumed_bytes));
            console.transfers.insert(transfer_id, (peer, 0));
        }
        TransferEvent::Progress { transfer_id, done, total, .. } => {
            let pct = if total == 0 { 100 } else { done * 100 / total };
            if let Some((_, last)) = console.transfers.get_mut(&transfer_id) {
                if pct / 10 > *last / 10 {
                    *last = pct;
                    println!("   {} {pct:>3}%  {}/{}", &transfer_id.as_str()[..8], human(done), human(total));
                }
            }
        }
        TransferEvent::FileSaved { path, .. } => println!("   ✓ saved {}", path.display()),
        TransferEvent::ReceivedInMemory { .. } => {}
        TransferEvent::Completed { transfer_id, .. } => {
            console.transfers.remove(&transfer_id);
            let speed = console.timing.remove(&transfer_id).map(|(start, bytes)| {
                let secs = start.elapsed().as_secs_f64().max(0.001);
                format!(" in {secs:.2}s ({}/s)", human((bytes as f64 / secs) as u64))
            });
            println!("✓ transfer {} completed{}", &transfer_id.as_str()[..8], speed.unwrap_or_default());
        }
        TransferEvent::Failed { transfer_id, reason, .. } => {
            console.transfers.remove(&transfer_id);
            console.timing.remove(&transfer_id);
            console.prompts.retain(|p| !matches!(p, Prompt::Offer { transfer_id: t, .. } if *t == transfer_id));
            println!("✗ transfer {} failed: {reason}", &transfer_id.as_str()[..8]);
        }
    }
}

/// `false` — выйти.
async fn handle_command(
    node: &Node,
    transfers: &TransferManager,
    sync: &ClipboardSync,
    args: &Args,
    line: &str,
    console: &mut Console,
) -> bool {
    let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    match cmd {
        "" => {}
        "y" | "yes" | "n" | "no" => {
            let accept = cmd.starts_with('y');
            match console.prompts.pop_front() {
                Some(Prompt::Pairing(id)) => {
                    if !node.respond_pairing(id, accept) {
                        println!("request expired");
                    }
                }
                Some(Prompt::Offer { from, transfer_id }) => {
                    let result = if accept {
                        transfers.accept(&from, &transfer_id, Destination::Directory(args.download_dir.clone())).await
                    } else {
                        transfers.reject(&from, &transfer_id, FileRejectReason::Declined).await
                    };
                    if let Err(e) = result {
                        println!("✗ {e}");
                    }
                }
                None => println!("nothing to answer"),
            }
        }
        "peers" => {
            for p in node.peers() {
                println!("  {} {} {:?} {} v{}", p.device.id, p.device.name, p.device.platform, p.addr, p.protocol);
            }
        }
        "found" => {
            for p in node.discovered() {
                println!("  {} {} {:?} paired={}", p.device_id, p.name, p.addrs, p.paired);
            }
        }
        "paired" => {
            for d in node.trust().list() {
                println!("  {} {} {:?} fp={}", d.device_id, d.name, d.platform, d.fingerprint());
            }
        }
        "send" => {
            let n = sync.share(ClipboardContent::text(rest), now_ms()).await;
            println!("sent to {n} device(s)");
        }
        "sendimage" => match std::fs::read(rest) {
            Ok(png) => match png_dimensions(&png) {
                Some((width, height)) => {
                    let n = sync.share(ClipboardContent::image(PngImage { png, width, height }), now_ms()).await;
                    println!("image shared with {n} device(s)");
                }
                None => println!("✗ not a PNG file"),
            },
            Err(e) => println!("✗ {rest}: {e}"),
        },
        "sendfile" => {
            let mut parts = rest.split_whitespace();
            let Some(target) = parts.next() else {
                println!("usage: sendfile <device-id-prefix|name|*> <path>...");
                return true;
            };
            let paths: Vec<PathBuf> = parts.map(PathBuf::from).collect();
            let targets: Vec<_> = node
                .peers()
                .into_iter()
                .filter(|p| {
                    target == "*"
                        || p.device.id.as_str().starts_with(target)
                        || p.device.name.eq_ignore_ascii_case(target)
                })
                .collect();
            if targets.is_empty() {
                println!("✗ no connected device matches {target:?}");
            }
            for peer in targets {
                match transfers.send_files(&peer.device.id, &paths).await {
                    Ok(id) => println!("⇡ offered {} file(s) to {} (transfer {})", paths.len(), peer.device.name, &id.as_str()[..8]),
                    Err(e) => println!("✗ {}: {e}", peer.device.name),
                }
            }
        }
        "cancel" => {
            let found = console.transfers.iter().find(|(id, _)| id.as_str().starts_with(rest));
            match found.map(|(id, (peer, _))| (id.clone(), peer.clone())) {
                Some((id, peer)) => {
                    if let Err(e) = transfers.cancel(&peer, &id).await {
                        println!("✗ {e}");
                    }
                }
                None => println!("✗ no active transfer {rest:?}"),
            }
        }
        "unpair" => match rest.parse::<DeviceId>() {
            Ok(id) => println!("removed: {:?}", node.unpair(&id).await),
            Err(e) => println!("✗ {e}"),
        },
        "quit" | "exit" => return false,
        other => println!(
            "unknown command {other:?}; try: peers, found, paired, send <text>, sendfile <dev> <path>, \
             sendimage <png>, cancel <id>, unpair <id>, quit"
        ),
    }
    // Подсказка про следующий вопрос в очереди.
    if matches!(cmd, "y" | "yes" | "n" | "no") && !console.prompts.is_empty() {
        println!("   ({} more question(s) waiting — answer y/n)", console.prompts.len());
    }
    true
}

fn png_dimensions(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    Some((u32::from_be_bytes(png[16..20].try_into().ok()?), u32::from_be_bytes(png[20..24].try_into().ok()?)))
}

fn human(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} B") } else { format!("{v:.1} {}", UNITS[unit]) }
}

/// Ctrl+C, а на Unix ещё и SIGTERM (systemd, `kill`, `timeout`).
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// XDG_DATA_HOME / %APPDATA% / ~/Library/Application Support.
fn default_data_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| home().map(|h| h.join(".local/share")))
    };
    base.unwrap_or_else(|| PathBuf::from(".")).join("ecosystem")
}

fn default_download_dir() -> PathBuf {
    home().unwrap_or_else(|| PathBuf::from(".")).join("Downloads").join("Ecosystem")
}
