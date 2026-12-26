// Copyright (c) 2026 the Sarita project authors
import { describe, expect, it } from 'vitest';
import { parseJson } from '../json/value';
import {
  classExpression,
  joined,
  pickedCondition,
  plainNumber,
  quoted,
  regexLiteral,
  searchExpression,
  withCondition,
} from './expr';

describe('the expression builder', () => {
  it('leaves an empty search out', () => {
    expect(searchExpression('', false)).toBeNull();
    expect(searchExpression('', true)).toBeNull();
  });

  it('quotes plain text with its quotes and backslashes escaped', () => {
    expect(searchExpression('Line A', false)).toBe('text contains "Line A"');
    expect(searchExpression('say "hi"', false)).toBe('text contains "say \\"hi\\""');
    expect(searchExpression('C:\\dir', false)).toBe('text contains "C:\\\\dir"');
    expect(searchExpression('a/b', false)).toBe('text contains "a/b"');
    expect(quoted('tab\tnew\nline\u0001')).toBe('"tab\\tnew\\nline\\u0001"');
  });

  it('writes a regular expression as a literal with its slashes escaped once', () => {
    expect(searchExpression('^PING$', true)).toBe('text =~ /^PING$/');
    expect(regexLiteral('/task/\\d+')).toBe('/\\/task\\/\\d+/');
    // An escaped slash stays one escape; an escaped backslash before a slash keeps both.
    expect(regexLiteral('a\\/b')).toBe('/a\\/b/');
    expect(regexLiteral('a\\\\/b')).toBe('/a\\\\\\/b/');
    expect(regexLiteral('"q"')).toBe('/"q"/');
    expect(regexLiteral('')).toBe('//');
  });

  it('restricts classes only when some are off', () => {
    expect(classExpression([])).toBeNull();
    expect(classExpression(['internal'])).toBe('class in (messages, faults, lifecycle, rules, checks, actions)');
    expect(classExpression(['messages', 'faults', 'lifecycle', 'rules', 'checks', 'actions'])).toBe(
      'class in (internal)',
    );
  });

  it('joins the given parts, in parentheses when there are several', () => {
    expect(joined([null, '', undefined], 'and')).toBe('');
    expect(joined(['a = 1', null], 'or')).toBe('a = 1');
    expect(joined(['a = 1 or b = 2', ' c = 3 '], 'and')).toBe('(a = 1 or b = 2) and (c = 3)');
  });
});

describe('a picked value as a condition', () => {
  const of = (path: (string | number)[], value: unknown, heldIn: number | null = null): unknown => {
    const built = pickedCondition({ path, value, heldIn });
    return 'condition' in built ? built.condition : built;
  };

  // serve/tests/frame.rs checks the same expressions against the runner's own parser and evaluation.
  it('writes paths with bare, quoted and indexed segments', () => {
    expect(of(['state'], 'ready')).toBe('payload.state = "ready"');
    expect(of(['items', 0, 'id'], 7)).toBe('payload.items[0].id = 7');
    expect(of(['odd key', 'and'], true)).toBe('payload["odd key"].and = true');
    expect(of(['a.b', 'x"y\\z'], null)).toBe('payload["a.b"]["x\\"y\\\\z"] = null');
    expect(of(['', '*'], false)).toBe('payload[""]["*"] = false');
    expect(of([2, 'été'], 1)).toBe('payload[2]["été"] = 1');
    expect(of(['3'], 1)).toBe('payload.3 = 1');
  });

  it('quotes strings and leaves the other scalars bare', () => {
    expect(of(['a'], '5')).toBe('payload.a = "5"');
    expect(of(['a'], '')).toBe('payload.a = ""');
    expect(of(['a'], 'say "hi"\\\n')).toBe('payload.a = "say \\"hi\\"\\\\\\n"');
    expect(of(['a'], -1.5)).toBe('payload.a = -1.5');
    expect(of(['a'], parseJson('12345678901234567890'))).toBe('payload.a = 12345678901234567890');
    expect(of(['a'], { b: 1 })).toBe('payload.a exists');
    expect(of(['a'], [])).toBe('payload.a exists');
  });

  it('writes exponents out, as the filter language has none', () => {
    expect(plainNumber('1e3')).toBe('1000');
    expect(plainNumber('-1.25E+1')).toBe('-12.5');
    expect(plainNumber('1.5e-3')).toBe('0.0015');
    expect(plainNumber('12.5e1')).toBe('125');
    expect(plainNumber('0e5')).toBe('0');
    expect(plainNumber('1.50')).toBe('1.50');
    expect(plainNumber('1e999')).toBeNull();
    expect(of(['a'], 1e21)).toBe('payload.a = 1000000000000000000000');
  });

  it('says why a value cannot be filtered on', () => {
    expect(of([], { a: 1 })).toEqual({ reason: 'Pick a value inside the body.' });
    expect(of(['text', 'a'], 1, 1)).toEqual({ reason: 'A filter cannot look inside JSON held in a string.' });
    expect(of(['a'], 'x'.repeat(5000))).toEqual({ reason: 'The value is too long for a filter.' });
  });

  it('joins with and, in parentheses only when an outer or needs them', () => {
    expect(withCondition('  ', 'n = 1')).toBe('n = 1');
    expect(withCondition('class = faults', 'n = 1')).toBe('class = faults and n = 1');
    expect(withCondition('n = 2 OR n = 3', 'n = 1')).toBe('(n = 2 OR n = 3) and n = 1');
    expect(withCondition('(n = 2 or n = 3)', 'n = 1')).toBe('(n = 2 or n = 3) and n = 1');
    expect(withCondition('(n = 2) or (n = 3)', 'n = 1')).toBe('((n = 2) or (n = 3)) and n = 1');
    expect(withCondition('text contains "a or \\" or b"', 'n = 1')).toBe('text contains "a or \\" or b" and n = 1');
    expect(withCondition('text =~ /a or \\/ (or/i', 'n = 1')).toBe('text =~ /a or \\/ (or/i and n = 1');
    expect(withCondition('payload.or = order', 'n = 1')).toBe('payload.or = order and n = 1');
  });
});
