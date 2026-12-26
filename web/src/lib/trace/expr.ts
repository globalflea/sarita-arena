// Copyright (c) 2026 the Sarita project authors
//
// Building filter expressions (the language of the User Guide, chapter 17.9) from the trace screen's controls: the
// search box, the class chips, and the parts combined into `where=` and `highlight=`.

import { type Path, pathText } from '../json/tree';
import { kindOf, scalarText } from '../json/value';

/** The frame classes, in display order (as the runner's `FrameClass::ALL`). */
export const CLASSES = ['messages', 'faults', 'lifecycle', 'rules', 'checks', 'actions', 'internal'] as const;

/** One frame class. */
export type FrameClassName = (typeof CLASSES)[number];

/** `text` as a quoted string of the filter language: `"` and `\` escaped, control characters as escapes. */
export function quoted(text: string): string {
  let out = '"';
  for (const c of text) {
    const code = c.codePointAt(0) ?? 0;
    if (c === '"') out += '\\"';
    else if (c === '\\') out += '\\\\';
    else if (c === '\n') out += '\\n';
    else if (c === '\r') out += '\\r';
    else if (c === '\t') out += '\\t';
    else if (code < 0x20 || code === 0x7f) out += `\\u${code.toString(16).padStart(4, '0')}`;
    else out += c;
  }
  return `${out}"`;
}

/**
 * `pattern` (a regular expression as the user typed it) as a literal `/…/`. Inside a literal `\/` stands for a
 * slash and every other `\x` is kept as it is, so a bare `/` becomes `\/`, an escaped `\/` stays `\/` (the same
 * pattern), and every other escape is kept.
 */
export function regexLiteral(pattern: string): string {
  let out = '/';
  const chars = [...pattern];
  for (let i = 0; i < chars.length; i += 1) {
    const c = chars[i];
    if (c === '\\' && i + 1 < chars.length) {
      out += `\\${chars[i + 1]}`;
      i += 1;
    } else if (c === '/') {
      out += '\\/';
    } else {
      out += c;
    }
  }
  return `${out}/`;
}

/** The search box as a condition: `text contains "…"` or `text =~ /…/`; null when the box is empty. */
export function searchExpression(text: string, regex: boolean): string | null {
  if (text === '') return null;
  return regex ? `text =~ ${regexLiteral(text)}` : `text contains ${quoted(text)}`;
}

/** The class chips as a condition: null when every class is on, `class in (…)` otherwise. */
export function classExpression(off: readonly string[]): string | null {
  const on = CLASSES.filter((c) => !off.includes(c));
  if (on.length === CLASSES.length) return null;
  return `class in (${on.join(', ')})`;
}

/** The parts that are given, joined by `op`, each in parentheses when there are several. */
export function joined(parts: readonly (string | null | undefined)[], op: 'and' | 'or'): string {
  const given = parts.map((p) => (p ?? '').trim()).filter((p) => p !== '');
  if (given.length <= 1) return given[0] ?? '';
  return given.map((p) => `(${p})`).join(` ${op} `);
}

/** A value picked in a frame's payload. */
export interface PickedValue {
  path: Path;
  value: unknown;
  /** The length of the path to the string whose JSON text holds the value, or null. */
  heldIn: number | null;
}

/** A condition, or why there is none. */
export type Built = { condition: string } | { reason: string };

/** The longest condition built from a picked value (the runner takes expressions of up to 8192 bytes). */
export const MAX_CONDITION = 4096;

/**
 * A JSON number as the filter language writes one (`-?digits(.digits)?`): an exponent is written out, digit for
 * digit. Null when that would take more than 400 digits.
 */
export function plainNumber(source: string): string | null {
  const parts = /^(-?)(\d+)(?:\.(\d+))?(?:[eE]([+-]?\d+))?$/.exec(source);
  if (!parts) return null;
  const [, sign, whole, fraction = '', exponent] = parts;
  if (exponent === undefined) return source;
  const shift = Number(exponent);
  if (Math.abs(shift) > 400) return null;
  const digits = '0'.repeat(Math.max(0, -shift)) + whole + fraction.padEnd(Math.max(0, shift), '0');
  const point = Math.max(0, -shift) + whole.length + shift;
  const integer = digits.slice(0, point).replace(/^0+(?=\d)/, '');
  const rest = digits.slice(point).replace(/0+$/, '');
  return `${sign}${integer}${rest ? `.${rest}` : ''}`;
}

/**
 * The condition that holds for frames with the picked value at the picked place: `payload.<path> = <value>`; for an
 * object or array, `payload.<path> exists`.
 */
export function pickedCondition({ path, value, heldIn }: PickedValue): Built {
  if (path.length === 0) return { reason: 'Pick a value inside the body.' };
  if (heldIn !== null) return { reason: 'A filter cannot look inside JSON held in a string.' };
  const text = pathText(path);
  const field = `payload${text.startsWith('[') ? '' : '.'}${text}`;
  const kind = kindOf(value);
  let condition: string;
  if (kind === 'object' || kind === 'array') condition = `${field} exists`;
  else {
    const literal =
      typeof value === 'string' ? quoted(value) : kind === 'number' ? plainNumber(scalarText(value)) : scalarText(value);
    if (literal === null) return { reason: 'The number is too large or too small for a filter.' };
    condition = `${field} = ${literal}`;
  }
  if (new TextEncoder().encode(condition).length > MAX_CONDITION) return { reason: 'The value is too long for a filter.' };
  return { condition };
}

/** Whether `expression` has an `or` outside parentheses, strings and regular expressions. */
function hasOuterOr(expression: string): boolean {
  const token = /"(?:\\.|[^"\\])*"?|[=!]~\s*\/(?:\\.|[^/\\])*\/?|[()]|[\p{L}\p{N}_.*?-]+/gsu;
  let depth = 0;
  for (const [text] of expression.matchAll(token)) {
    if (text === '(') depth += 1;
    else if (text === ')') depth -= 1;
    else if (depth <= 0 && text.toLowerCase() === 'or') return true;
  }
  return false;
}

/** `expression and condition`; the expression in parentheses when its own `or` would bind looser. */
export function withCondition(expression: string, condition: string): string {
  const existing = expression.trim();
  if (existing === '') return condition;
  return `${hasOuterOr(existing) ? `(${existing})` : existing} and ${condition}`;
}
