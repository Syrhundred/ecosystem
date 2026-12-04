/**
 * Кросс-языковая совместимость: те же фикстуры читает
 * `crates/eco-protocol/tests/conformance.rs`.
 */

import { describe, expect, it } from 'vitest';

import filenameVectors from '../../../fixtures/protocol/filename-vectors.json';
import hashVectors from '../../../fixtures/protocol/hash-vectors.json';
import invalidMessages from '../../../fixtures/protocol/invalid-messages.json';
import pairingVectors from '../../../fixtures/protocol/pairing-vectors.json';
import validMessages from '../../../fixtures/protocol/valid-messages.json';

import { computeContentHash, decodeMessage, encodeMessage, hexToBytes, pairingCode, sanitizeFileName, type ClipboardMimeType } from './index';

describe('conformance fixtures', () => {
  it.each(validMessages.map((m) => [m.type, m] as const))('accepts valid %s', (_, original) => {
    const res = decodeMessage(JSON.stringify(original));
    expect(res.ok).toBe(true);
    if (res.ok) expect(JSON.parse(encodeMessage(res.message))).toEqual(original);
  });

  it.each(invalidMessages.map((c) => [c.name, c] as const))('rejects %s', (_, c) => {
    expect(decodeMessage(c.raw)).toMatchObject({ ok: false, code: c.code });
  });

  it.each(hashVectors.map((v) => [v.name, v] as const))('contentHash: %s', (_, v) => {
    const reps = v.representations.map((r) => ({
      mime: r.mime as ClipboardMimeType,
      bytes: hexToBytes(r.hex),
    }));
    expect(computeContentHash(reps)).toBe(v.contentHash);
  });

  it('pairing codes', () => {
    for (const v of pairingVectors) {
      expect(pairingCode(hexToBytes(v.handshakeHash))).toBe(v.code);
    }
  });
});

describe('filename sanitization', () => {
  it.each(filenameVectors.map((v) => [v.input, v.output] as const))('%j → %j', (input, output) => {
    expect(sanitizeFileName(input)).toBe(output);
  });
});
