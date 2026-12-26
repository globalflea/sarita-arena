// Copyright (c) 2026 the Sarita project authors
import { describe, expect, it } from 'vitest';
import { bytesOf, notesOf, originText } from './evidence';

const tcp = { address: '127.0.0.1', port: 50123, transport: 'tcp', connection: 2 };

describe('what a frame says beside its message', () => {
  it('finds the bytes of a delivery and of MALFORMED, each in its own shape', () => {
    const found = bytesOf('DELIVERED', { bytes: { hex: '0aff', length: 5000 } });
    expect([...(found?.shown ?? [])]).toEqual([10, 255]);
    expect(found?.length).toBe(5000);
    expect(bytesOf('MALFORMED', { bytes: 'dead', length: 2 })?.hex).toBe('dead');
  });

  it('takes no member of a body for them', () => {
    const body = { bytes: { hex: '00', length: 1 }, origin: tcp, notes: [{ text: 'x' }] };
    expect([bytesOf('STATUS', body), originText('STATUS', body), notesOf('STATUS', body)]).toEqual([null, '', null]);
    for (const payload of [undefined, null, 'text', [], {}, { bytes: { hex: 'xy', length: 1 } }, { bytes: { hex: '00' } }]) {
      expect(bytesOf('DELIVERED', payload)).toBeNull();
    }
  });

  it('says where a message came from', () => {
    expect(originText('DELIVERED', { origin: tcp })).toBe('tcp 127.0.0.1:50123, connection 2');
    expect(originText('MALFORMED', { origin: { address: '::1', port: 9, transport: 'udp' } })).toBe('udp [::1]:9');
    expect(originText('DELIVERED', { origin: { address: '::1' } })).toBe('');
  });

  it('lists the notes and counts those that were left out', () => {
    const note = { field: '_', byte: 0, bit: 4, text: 'a spare is not zero: 3' };
    expect(notesOf('DELIVERED', { notes: [note] })).toEqual({ count: 1, lines: ['_ (byte 0, bit 4): a spare is not zero: 3'] });
    expect(notesOf('DELIVERED', { notes: [note, note, { text: '5 more' }] })?.count).toBe(7);
    expect(notesOf('DELIVERED', { notes: [] })).toBeNull();
  });
});
