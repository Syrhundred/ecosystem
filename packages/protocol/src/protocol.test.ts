import { describe, expect, it } from 'vitest';

import {
  base64ToBytes,
  buildClipboardUpdate,
  bytesToBase64,
  computeContentHash,
  createMessage,
  decodeFrame,
  decodeMessage,
  encodeFileChunk,
  encodeJsonFrame,
  encodeMessage,
  newDeviceId,
  newTransferId,
  resolveClipboardUpdate,
  utf8Encode,
  type Capabilities,
  type DeviceInfo,
} from './index';

const utf8 = utf8Encode;

describe('contentHash', () => {
  it('does not depend on input order', () => {
    const a = { mime: 'text/plain', bytes: utf8('a') } as const;
    const b = { mime: 'text/html', bytes: utf8('<i>a</i>') } as const;
    expect(computeContentHash([a, b])).toBe(computeContentHash([b, a]));
  });
});

describe('base64', () => {
  it('round-trips and matches built-in btoa', () => {
    for (let len = 0; len < 40; len++) {
      const bytes = Uint8Array.from({ length: len }, (_, i) => (i * 37 + len) & 0xff);
      const b64 = bytesToBase64(bytes);
      expect(b64).toBe(btoa(String.fromCharCode(...bytes)));
      expect(base64ToBytes(b64)).toEqual(bytes);
    }
  });

  it('rejects garbage', () => {
    expect(() => base64ToBytes('ab$d')).toThrow();
  });
});

const me = newDeviceId();
const device: DeviceInfo = { id: me, name: 'Test Desktop', platform: 'linux', appVersion: '0.1.0' };
const caps: Capabilities = {
  clipboard: { mimeTypes: ['text/plain', 'text/html', 'image/png'], maxBytes: 32 << 20 },
  files: { enabled: true, maxChunkBytes: 64 << 10, maxTransferBytes: 0 },
};

describe('codec', () => {
  it('round-trips every message type', () => {
    const ping = createMessage('PING', { seq: 1 }, { from: me });
    const messages = [
      createMessage('HANDSHAKE', { device, protocol: { min: 1, max: 1 }, capabilities: caps }, { from: me }),
      createMessage(
        'HANDSHAKE_ACK',
        { accepted: true, device, protocol: 1, capabilities: caps },
        { from: me },
      ),
      createMessage('HANDSHAKE_ACK', { accepted: false, reason: 'unpaired' }, { from: me }),
      createMessage(
        'CLIPBOARD_UPDATE',
        buildClipboardUpdate([{ mime: 'text/plain', bytes: utf8('hi') }], { origin: me, capturedAt: 1 })
          .payload,
        { from: me },
      ),
      createMessage(
        'FILE_TRANSFER',
        {
          action: 'offer',
          transferId: newTransferId(),
          purpose: 'file',
          files: [{ index: 0, name: 'a.txt', size: 3, mime: 'text/plain', sha256: 'a'.repeat(64) as never }],
          totalSize: 3,
          chunkSize: 1024,
        },
        { from: me },
      ),
      ping,
      createMessage('PONG', { seq: 1 }, { from: me, replyTo: ping.id }),
      createMessage('ERROR', { code: 'internal', message: 'boom', fatal: false }, { from: me }),
    ];

    for (const msg of messages) {
      const res = decodeMessage(encodeMessage(msg));
      expect(res).toEqual({ ok: true, message: msg });
    }
  });

  it('reports unknown types as non-fatal unsupported_type', () => {
    const msg = { ...createMessage('PING', { seq: 1 }, { from: me }), type: 'TELEPORT' };
    const res = decodeMessage(JSON.stringify(msg));
    expect(res).toMatchObject({ ok: false, code: 'unsupported_type', id: msg.id });
  });

  it.each([
    ['invalid JSON', '{'],
    ['missing payload', JSON.stringify({ ...createMessage('PING', { seq: 1 }, { from: me }), payload: null })],
    ['bad device id', JSON.stringify({ ...createMessage('PING', { seq: 1 }, { from: me }), from: 'nope' })],
    [
      'binary item with utf8 encoding',
      JSON.stringify(
        createMessage(
          'CLIPBOARD_UPDATE',
          {
            contentHash: 'a'.repeat(64) as never,
            origin: me,
            capturedAt: 1,
            items: [{ delivery: 'inline', mime: 'image/png', encoding: 'utf8', data: 'x', size: 1 }],
          },
          { from: me },
        ),
      ),
    ],
  ])('rejects %s', (_, json) => {
    expect(decodeMessage(json)).toMatchObject({ ok: false, code: 'bad_message' });
  });
});

describe('binary frames', () => {
  it('round-trips FILE_CHUNK', () => {
    const chunk = {
      transferId: newTransferId(),
      fileIndex: 7,
      offset: 2 ** 40 + 5, // > 4 GiB: проверяем u64
      data: new Uint8Array([1, 2, 3, 4]),
    };
    const frame = encodeFileChunk(chunk);
    expect(frame.length).toBe(29 + 4);
    expect(decodeFrame(frame)).toEqual({ kind: 'chunk', chunk });
  });

  it('round-trips JSON frames', () => {
    const msg = createMessage('PING', { seq: 42 }, { from: me });
    const frame = decodeFrame(encodeJsonFrame(msg));
    expect(frame.kind).toBe('json');
    expect(frame.kind === 'json' && decodeMessage(frame.json)).toEqual({ ok: true, message: msg });
  });
});

describe('clipboard draft', () => {
  it('inlines small content and verifies the hash', () => {
    const reps = [
      { mime: 'text/plain', bytes: utf8('bold') },
      { mime: 'text/html', bytes: utf8('<b>bold</b>') },
    ] as const;
    const { payload, deferred } = buildClipboardUpdate(reps, { origin: me, capturedAt: 1 });
    expect(deferred).toBeNull();
    expect(payload.items.map((i) => i.mime)).toEqual(['text/html', 'text/plain']);
    expect(resolveClipboardUpdate(payload)).not.toBeNull();
  });

  it('defers large binary content to a transfer', () => {
    const png = new Uint8Array(300 * 1024).fill(7);
    const reps = [
      { mime: 'image/png', bytes: png },
      { mime: 'text/plain', bytes: utf8('caption') },
    ] as const;
    const { payload, deferred } = buildClipboardUpdate(reps, { origin: me, capturedAt: 1 });

    expect(deferred?.files).toHaveLength(1);
    expect(payload.items.find((i) => i.mime === 'image/png')?.delivery).toBe('transfer');
    expect(payload.items.find((i) => i.mime === 'text/plain')?.delivery).toBe('inline');

    // Без докачанной части собрать нельзя, с ней — хеш сходится.
    expect(resolveClipboardUpdate(payload)).toBeNull();
    expect(resolveClipboardUpdate(payload, new Map([[0, png]]))).toHaveLength(2);
    // Подменённые байты не проходят проверку.
    expect(resolveClipboardUpdate(payload, new Map([[0, png.slice().fill(8)]]))).toBeNull();
  });
});

describe('utf8 fallback decoder', () => {
  it('matches TextDecoder on valid input and rejects invalid', async () => {
    const { decodeUtf8Fallback } = await import('./encoding');
    for (const s of ['', 'hello', 'Привет, мир', 'emoji 😀🚀', 'ࠀ￿']) {
      expect(decodeUtf8Fallback(utf8(s))).toBe(s);
    }
    for (const bad of [[0xc0, 0x80], [0xe0, 0x80], [0xed, 0xa0, 0x80], [0xf8], [0xe2, 0x82]]) {
      expect(() => decodeUtf8Fallback(new Uint8Array(bad))).toThrow();
    }
  });
});

describe('pairing link', () => {
  it('round-trips and rejects garbage', async () => {
    const { buildPairingLink, parsePairingLink } = await import('./pairing-link');
    const link = {
      deviceId: newDeviceId(),
      fingerprint: 'bab3723024f766cc5709439d8e2c12e4',
      name: 'Рабочий ПК & co',
      addresses: ['192.168.1.15:40353', '[fe80::1]:40353'],
    };
    expect(parsePairingLink(buildPairingLink(link))).toEqual(link);
    expect(parsePairingLink('https://example.com')).toBeNull();
    expect(parsePairingLink(buildPairingLink({ ...link, fingerprint: 'zz' }))).toBeNull();
    expect(parsePairingLink(buildPairingLink({ ...link, addresses: ['evil host:1'] }))).toBeNull();
  });

  it('переносит одноразовый токен', async () => {
    const { buildPairingLink, parsePairingLink } = await import('./pairing-link');
    const link = {
      deviceId: newDeviceId(),
      fingerprint: 'bab3723024f766cc5709439d8e2c12e4',
      name: 'Рабочий ПК',
      addresses: ['192.168.1.15:47001'],
      token: 'DCAOYQWObf0bCa2kNXn39Z',
    };
    expect(parsePairingLink(buildPairingLink(link))).toEqual(link);
  });

  // Токен необязателен, и битый не должен ронять всю ссылку: спаривание
  // просто вернётся к сверке кода на обоих экранах.
  it('игнорирует битый токен, но принимает ссылку', async () => {
    const { buildPairingLink, parsePairingLink } = await import('./pairing-link');
    const link = {
      deviceId: newDeviceId(),
      fingerprint: 'bab3723024f766cc5709439d8e2c12e4',
      name: 'Рабочий ПК',
      addresses: ['192.168.1.15:47001'],
    };
    expect(parsePairingLink(buildPairingLink({ ...link, token: 'short' }))).toEqual(link);
    expect(parsePairingLink(buildPairingLink(link))).toEqual(link);
  });
});

describe('u64 without BigInt', () => {
  it('matches DataView.setBigUint64 at the edges of the safe range', async () => {
    const { readU64BE, writeU64BE } = await import('./encoding');
    for (const v of [0, 1, 0xffff_ffff, 2 ** 32, 2 ** 40 + 5, Number.MAX_SAFE_INTEGER]) {
      const a = new DataView(new ArrayBuffer(8));
      const b = new DataView(new ArrayBuffer(8));
      writeU64BE(a, 0, v);
      b.setBigUint64(0, BigInt(v), false);
      expect(new Uint8Array(a.buffer)).toEqual(new Uint8Array(b.buffer));
      expect(readU64BE(a, 0)).toBe(v);
    }
    expect(() => writeU64BE(new DataView(new ArrayBuffer(8)), 0, -1)).toThrow();
    const big = new DataView(new ArrayBuffer(8));
    big.setBigUint64(0, 2n ** 60n, false);
    expect(() => readU64BE(big, 0)).toThrow();
  });
});
