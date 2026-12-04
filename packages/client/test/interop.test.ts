/**
 * Совместимость TS-клиента с Rust-ядром: EcoClient (как на телефоне)
 * против настоящего `eco-node` (как на компьютере). Проверяются Noise,
 * спаривание, буфер обмена (inline и через FILE_TRANSFER) и файлы.
 *
 * Требует собранного `target/release/eco-node`:
 *   cargo build --release -p eco-sync
 */

import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { deflateSync } from 'node:zlib';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { buildPairingLink, parsePairingLink } from '@ecosystem/protocol';

import { EcoClient, type ClientPlatform, type OutgoingFile, type WebSocketLike } from '../src';

const ROOT = path.resolve(__dirname, '../../..');
const ECO_NODE = path.join(ROOT, 'target/release/eco-node');
const PORT = 47_300 + Math.floor(Math.random() * 500);
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'eco-interop-'));
const nodeDownloads = path.join(tmp, 'node-dl');
const phoneDownloads = path.join(tmp, 'phone-dl');

const sha = (b: Uint8Array) => createHash('sha256').update(b).digest('hex');

/** Настоящий PNG из случайных пикселей (не сжимается → крупный). */
function noisePng(w: number, h: number): Uint8Array {
  const chunk = (type: string, data: Buffer) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type), data]);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(td));
    return Buffer.concat([len, td, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr.set([8, 6, 0, 0, 0], 8);
  const raw = Buffer.concat(Array.from({ length: h }, () => Buffer.concat([Buffer.from([0]), randomBytes(w * 4)])));
  return new Uint8Array(
    Buffer.concat([
      Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
      chunk('IHDR', ihdr),
      chunk('IDAT', deflateSync(raw, { level: 1 })),
      chunk('IEND', Buffer.alloc(0)),
    ]),
  );
}

function crc32(buf: Buffer): number {
  let c = ~0;
  for (const b of buf) {
    c ^= b;
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return ~c >>> 0;
}

function fileSource(p: string): OutgoingFile {
  return {
    name: path.basename(p),
    size: fs.statSync(p).size,
    mime: 'application/octet-stream',
    async open(offset) {
      const fd = fs.openSync(p, 'r');
      let pos = offset;
      return {
        async read(length) {
          const buf = Buffer.alloc(length);
          const n = fs.readSync(fd, buf, 0, length, pos);
          pos += n;
          return new Uint8Array(buf.subarray(0, n));
        },
        async close() {
          fs.closeSync(fd);
        },
      };
    },
  };
}

// ── адаптеры «телефона» на Node ─────────────────────────────────────────────

const clipboardWrites: { text?: string; png?: Uint8Array }[] = [];
const memoryStore = () => {
  const m = new Map<string, string>();
  return { getItem: async (k: string) => m.get(k) ?? null, setItem: async (k: string, v: string) => void m.set(k, v) };
};
const platform: ClientPlatform = {
  storage: memoryStore(),
  secureStorage: memoryStore(),
  socket: (url) => new WebSocket(url) as unknown as WebSocketLike,
  clipboard: {
    writeText: async (text) => void clipboardWrites.push({ text }),
    writeImagePng: async (png) => void clipboardWrites.push({ png }),
  },
  files: {
    async createSink(name) {
      fs.mkdirSync(phoneDownloads, { recursive: true });
      const part = path.join(phoneDownloads, `${name}.part`);
      const fd = fs.openSync(part, 'w');
      return {
        async write(chunk) {
          fs.writeSync(fd, chunk);
        },
        async commit() {
          fs.closeSync(fd);
          const target = path.join(phoneDownloads, name);
          fs.renameSync(part, target);
          return target;
        },
        async abort() {
          fs.closeSync(fd);
          fs.rmSync(part, { force: true });
        },
      };
    },
  },
};

// ── Rust-узел ────────────────────────────────────────────────────────────────

let node: ChildProcessWithoutNullStreams;
let nodeOutput = '';
let client: EcoClient;

async function waitFor<T>(what: string, check: () => T | undefined | null | false, timeoutMs = 15_000): Promise<T> {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const v = check();
    if (v) return v;
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}\n--- eco-node output ---\n${nodeOutput}`);
    await new Promise((r) => setTimeout(r, 50));
  }
}

const nodeCommand = (line: string) => node.stdin.write(`${line}\n`);

beforeAll(async () => {
  if (!fs.existsSync(ECO_NODE)) throw new Error(`build it first: cargo build --release -p eco-sync (${ECO_NODE})`);
  node = spawn(ECO_NODE, [
    '--name', 'RustDesktop', '--port', String(PORT), '--data-dir', path.join(tmp, 'node'),
    '--download-dir', nodeDownloads, '--no-clipboard', '--no-discovery', '--accept-all', '--accept-files',
    '--qr-token',
  ], { env: { ...process.env, RUST_LOG: 'warn' } });
  node.stdout.on('data', (d) => (nodeOutput += d));
  node.stderr.on('data', (d) => (nodeOutput += d));
  await waitFor('eco-node to listen', () => nodeOutput.includes('listening on'));

  client = await EcoClient.create(platform, { deviceName: 'Test iPhone', platform: 'ios', appVersion: '0.1.0' });
});

afterAll(() => {
  node?.kill('SIGTERM');
  fs.rmSync(tmp, { recursive: true, force: true });
});

describe('TS client ⇄ Rust eco-node', () => {
  it('pairs with matching codes on both sides', async () => {
    const connected = client.connectAddress(`127.0.0.1:${PORT}`);
    const prompt = await waitFor('pairing prompt', () => client.getState().pairing);
    const rustCode = await waitFor('eco-node code', () => /Code: (\d{3}) (\d{3})/.exec(nodeOutput));
    expect(prompt.code).toBe(rustCode[1]! + rustCode[2]!);
    client.respondPairing(true);
    await connected;

    const peer = client.getState().peers[0]!;
    expect(peer).toMatchObject({ name: 'RustDesktop', status: 'connected' });
    await waitFor('node sees phone', () => nodeOutput.includes('connected: Test iPhone'));
  });

  /// Путь iPhone → десктоп целиком: QR-код несёт отпечаток и одноразовый
  /// токен, поэтому подтверждать спаривание не приходится нигде.
  it('pairs a second phone by QR link without asking anyone', async () => {
    const id = (await waitFor('node id', () => /━━ RustDesktop \(([0-9a-f-]{36})\)/.exec(nodeOutput)))[1]!;
    const fingerprint = (await waitFor('node fingerprint', () => /fingerprint ([0-9a-f]{32})/.exec(nodeOutput)))[1]!;
    const token = (await waitFor('node token', () => /pairing token ([0-9A-Za-z]{22})/.exec(nodeOutput)))[1]!;

    const link = parsePairingLink(
      buildPairingLink({ deviceId: id as never, fingerprint, name: 'RustDesktop', addresses: [`127.0.0.1:${PORT}`], token }),
    );
    expect(link?.token).toBe(token);

    // Отдельные хранилища — иначе второй «телефон» взял бы ключ первого.
    const second = await EcoClient.create(
      { ...platform, storage: memoryStore(), secureStorage: memoryStore() },
      { deviceName: 'Second iPhone', platform: 'ios', appVersion: '0.1.0' },
    );
    await second.connectLink(link!);

    expect(second.getState().pairing).toBeNull();
    expect(second.getState().peers[0]).toMatchObject({ name: 'RustDesktop', status: 'connected' });
    await waitFor('node pairs by token', () => nodeOutput.includes('paired with Second iPhone'));
    second.disconnect(second.getState().peers[0]!.id);
  });

  it('sends text from phone to desktop', async () => {
    expect(client.shareText('Привет с телефона')).toBe(1);
    await waitFor('node receives text', () => nodeOutput.includes('text "Привет с телефона"'));
  });

  it('receives text from desktop into the phone clipboard', async () => {
    nodeCommand('send Привет с компьютера');
    await waitFor('phone clipboard write', () => clipboardWrites.find((w) => w.text === 'Привет с компьютера'));
    expect(client.getState().clipboard[0]).toMatchObject({ direction: 'received', text: 'Привет с компьютера' });
  });

  it('sends a large image via deferred FILE_TRANSFER', async () => {
    const png = noisePng(420, 420); // ~700 КБ > inline-порога 256 КБ
    expect(png.length).toBeGreaterThan(256 * 1024);
    expect(client.shareImagePng(png)).toBe(1);
    await waitFor('node receives image', () => nodeOutput.includes('image 420x420'), 20_000);
  });

  it('receives a large image from desktop via in-memory transfer', async () => {
    const png = noisePng(400, 380);
    const file = path.join(tmp, 'desk.png');
    fs.writeFileSync(file, png);
    nodeCommand(`sendimage ${file}`);
    const write = await waitFor('phone clipboard image', () => clipboardWrites.find((w) => w.png), 20_000);
    expect(sha(write.png!)).toBe(sha(png));
  });

  it('sends a file from phone to desktop', async () => {
    const data = randomBytes(6 * 1024 * 1024 + 17);
    const file = path.join(tmp, 'from-phone.bin');
    fs.writeFileSync(file, data);
    const peerId = client.getState().peers[0]!.id;
    await client.sendFiles(peerId, [fileSource(file)]);
    await waitFor('transfer done', () => client.getState().transfers.find((t) => t.direction === 'send' && t.state === 'done'), 30_000);
    expect(sha(fs.readFileSync(path.join(nodeDownloads, 'from-phone.bin')))).toBe(sha(data));
  });

  it('receives a file from desktop', async () => {
    const data = randomBytes(3 * 1024 * 1024 + 5);
    const file = path.join(tmp, 'from-desktop.bin');
    fs.writeFileSync(file, data);
    nodeCommand(`sendfile * ${file}`);
    const offer = await waitFor('offer on phone', () => client.getState().offers[0]);
    expect(offer).toMatchObject({ fromName: 'RustDesktop', files: [{ name: 'from-desktop.bin', size: data.length }] });
    client.acceptOffer(offer.transferId);
    const t = await waitFor('receive done', () => client.getState().transfers.find((x) => x.direction === 'receive' && x.state === 'done'), 30_000);
    expect(t.saved[0]!.name).toBe('from-desktop.bin');
    expect(sha(fs.readFileSync(t.saved[0]!.uri))).toBe(sha(data));
  });

  it('reconnects without a pairing prompt after disconnect', async () => {
    const peerId = client.getState().peers[0]!.id;
    client.disconnect(peerId);
    await waitFor('offline', () => client.getState().peers[0]!.status === 'offline');
    client.reconnectAll();
    await waitFor('reconnected', () => client.getState().peers[0]!.status === 'connected');
    expect(client.getState().pairing).toBeNull();
  });
});
