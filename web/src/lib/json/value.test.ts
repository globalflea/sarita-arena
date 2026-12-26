// Copyright (c) 2026 the Sarita project authors
import { describe, expect, it } from 'vitest';
import { binaryBytes, copyText, kindOf, parseHeld, parseJson, prettyText, sizeText } from './value';

describe('JSON values for display', () => {
  it('keeps numbers as they were written', () => {
    const value = parseJson('{"big":12345678901234567890,"one":1.0,"n":5}');
    expect(prettyText(value)).toBe('{\n  "big": 12345678901234567890,\n  "one": 1.0,\n  "n": 5\n}');
    expect(kindOf((value as { big: unknown }).big)).toBe('number');
  });

  it('refuses what is not JSON or nested too deep, without failing', () => {
    expect(parseJson('{oops')).toBeUndefined();
    expect(parseJson('['.repeat(100000) + ']'.repeat(100000))).toBeUndefined();
    expect(parseJson('null')).toBeNull();
    expect(parseHeld(' [1] ')).toEqual([1]);
    expect(parseHeld('42')).toBeUndefined();
  });

  it('indents and copies', () => {
    expect(prettyText({ a: [], b: {}, c: [1, 'x"'] })).toBe('{\n  "a": [],\n  "b": {},\n  "c": [\n    1,\n    "x\\""\n  ]\n}');
    expect(copyText('plain "text"')).toBe('plain "text"');
    expect(copyText(null)).toBe('null');
  });

  it('reads binary bodies', () => {
    const bytes = binaryBytes({ encoding: 'base64', data: 'AEFC/w==' });
    expect([...(bytes ?? [])]).toEqual([0, 65, 66, 255]);
    for (const other of [{ encoding: 'base64', data: '!' }, { encoding: 'base64', data: 'AA==', x: 1 }, 'AA==', null]) {
      expect(binaryBytes(other)).toBeNull();
    }
    expect([sizeText(12), sizeText(16384), sizeText(2.5 * 1024 * 1024)]).toEqual(['12 B', '16.0 KiB', '2.5 MiB']);
  });
});
