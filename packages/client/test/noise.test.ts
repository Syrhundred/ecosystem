import { describe, expect, it } from 'vitest';

import { generateKeyPair, XXHandshake } from '../src/noise';

const prologue = new TextEncoder().encode('test');

function handshake() {
  const is = generateKeyPair();
  const rs = generateKeyPair();
  const i = new XXHandshake(true, is, prologue);
  const r = new XXHandshake(false, rs, prologue);
  r.readMessage(i.writeMessage());
  i.readMessage(r.writeMessage());
  r.readMessage(i.writeMessage());
  return { i: i.finish(), r: r.finish(), is, rs };
}

describe('Noise XX', () => {
  it('both sides learn each other’s static key and agree on the handshake hash', () => {
    const { i, r, is, rs } = handshake();
    expect(i.remoteStatic).toEqual(rs.publicKey);
    expect(r.remoteStatic).toEqual(is.publicKey);
    expect(i.handshakeHash).toEqual(r.handshakeHash);
  });

  it('transport keys work in both directions and nonces advance', () => {
    const { i, r } = handshake();
    const ad = new Uint8Array(0);
    for (let n = 0; n < 3; n++) {
      const msg = new TextEncoder().encode(`hello ${n}`);
      expect(r.recv.decryptWithAd(ad, i.send.encryptWithAd(ad, msg))).toEqual(msg);
      expect(i.recv.decryptWithAd(ad, r.send.encryptWithAd(ad, msg))).toEqual(msg);
    }
  });

  it('rejects tampered ciphertext', () => {
    const { i, r } = handshake();
    const ct = i.send.encryptWithAd(new Uint8Array(0), new Uint8Array([1, 2, 3]));
    ct[0]! ^= 1;
    expect(() => r.recv.decryptWithAd(new Uint8Array(0), ct)).toThrow();
  });

  it('different prologues fail the handshake', () => {
    const i = new XXHandshake(true, generateKeyPair(), prologue);
    const r = new XXHandshake(false, generateKeyPair(), new TextEncoder().encode('other'));
    r.readMessage(i.writeMessage());
    expect(() => i.readMessage(r.writeMessage())).toThrow();
  });
});
