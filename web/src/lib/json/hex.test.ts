// Copyright (c) 2026 the Sarita project authors
import { describe, expect, it } from 'vitest';
import { hexBytes, hexDump, hexRows, lengthNote } from './hex';

const text = (value: string): Uint8Array => new TextEncoder().encode(value);

describe('a hex dump', () => {
  it('has 16 bytes in a row, in two groups of eight, between the offset and the ASCII', () => {
    expect(hexRows(text('0123456789abcdefXYZ'))).toEqual([
      '00000000  30 31 32 33 34 35 36 37  38 39 61 62 63 64 65 66  0123456789abcdef',
      '00000010  58 59 5a                                          XYZ',
    ]);
  });

  it('shows a dot for what is not printable ASCII', () => {
    const [row] = hexRows(Uint8Array.from([0x00, 0x1f, 0x20, 0x7e, 0x7f, 0x80, 0xff]));
    expect(row.slice(10, 30)).toBe('00 1f 20 7e 7f 80 ff');
    expect(row.slice(60)).toBe('.. ~...');
  });

  it('is empty without bytes, and stops at the limit', () => {
    expect(hexRows(new Uint8Array())).toEqual([]);
    expect(hexDump(new Uint8Array())).toBe('');
    expect(hexRows(new Uint8Array(300), 256).length).toBe(16);
    expect(hexRows(new Uint8Array(300), 17)[1].trim()).toBe('00000010  00                                                .');
    expect(hexRows(new Uint8Array(4096)).at(-1)?.slice(0, 8)).toBe('00000ff0');
  });

  it('says how many bytes there are, and when it shows only the first', () => {
    expect([lengthNote(0, 0), lengthNote(1, 1), lengthNote(4096, 4096)]).toEqual(['0 bytes', '1 byte', '4096 bytes']);
    expect(lengthNote(4096, 5002)).toBe('5002 bytes, showing the first 4096 of 5002 bytes');
  });

  it('reads hex text as bytes', () => {
    expect([...(hexBytes('00fFa1') ?? [])]).toEqual([0, 255, 161]);
    expect(hexBytes('')?.length).toBe(0);
    for (const other of ['0', '0g', '00 ff', '0x00']) expect(hexBytes(other)).toBeNull();
  });
});
