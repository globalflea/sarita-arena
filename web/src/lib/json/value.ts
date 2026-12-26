// Copyright (c) 2026 the Sarita project authors
//
// JSON values for display: parsing that keeps numbers as they were written, kinds, one-line and indented text, and
// binary bodies. Object members show in JavaScript's order: names that are whole numbers first, then as written.

/** A number JavaScript would write differently (`12345678901234567890`, `1.0`), kept as it was written. */
export class JsonNumber {
  constructor(readonly source: string) {}
}

export type Kind = 'object' | 'array' | 'string' | 'number' | 'boolean' | 'null';

/** Nesting deeper than this is not shown as a tree (the text is shown as it is). */
export const MAX_NESTING = 500;

function nestingWithin(text: string, limit: number): boolean {
  let depth = 0;
  let inString = false;
  for (let i = 0; i < text.length; i += 1) {
    const c = text[i];
    if (inString) {
      if (c === '\\') i += 1;
      else if (c === '"') inString = false;
    } else if (c === '"') inString = true;
    else if (c === '{' || c === '[') {
      depth += 1;
      if (depth > limit) return false;
    } else if (c === '}' || c === ']') depth -= 1;
  }
  return true;
}

function keepNumber(_key: string, value: unknown, context?: { source?: string }): unknown {
  const source = context?.source;
  return typeof value === 'number' && source !== undefined && String(value) !== source ? new JsonNumber(source) : value;
}

/** `text` as JSON, or undefined when it is not JSON (or nested deeper than MAX_NESTING). */
export function parseJson(text: string): unknown {
  try {
    return nestingWithin(text, MAX_NESTING) ? JSON.parse(text, keepNumber) : undefined;
  } catch {
    return undefined;
  }
}

/** The object or array held in the text of a string, or undefined. */
export function parseHeld(text: string): unknown {
  const trimmed = text.trim();
  const ends = trimmed.slice(0, 1) + trimmed.slice(-1);
  return ends === '{}' || ends === '[]' ? parseJson(trimmed) : undefined;
}

export function kindOf(value: unknown): Kind {
  if (value === null || value === undefined) return 'null';
  if (Array.isArray(value)) return 'array';
  if (value instanceof JsonNumber) return 'number';
  const type = typeof value;
  return type === 'string' || type === 'number' || type === 'boolean' ? type : 'object';
}

/** A scalar as JSON text. */
export function scalarText(value: unknown): string {
  if (value instanceof JsonNumber) return value.source;
  return JSON.stringify(value ?? null);
}

/** A value as JSON text indented by two spaces, numbers as they were written. */
export function prettyText(value: unknown, indent = ''): string {
  const kind = kindOf(value);
  const inner = `${indent}  `;
  if (kind === 'array') {
    const items = (value as unknown[]).map((item) => inner + prettyText(item, inner));
    return items.length ? `[\n${items.join(',\n')}\n${indent}]` : '[]';
  }
  if (kind === 'object') {
    const members = Object.entries(value as object).map(
      ([name, member]) => `${inner}${JSON.stringify(name)}: ${prettyText(member, inner)}`,
    );
    return members.length ? `{\n${members.join(',\n')}\n${indent}}` : '{}';
  }
  return scalarText(value);
}

/** A value as it is copied: a string's own text, anything else as JSON. */
export function copyText(value: unknown): string {
  return typeof value === 'string' ? value : prettyText(value);
}

/** The bytes of a binary body, which a trace holds as `{ "encoding": "base64", "data": "…" }`; else null. */
export function binaryBytes(value: unknown): Uint8Array | null {
  if (kindOf(value) !== 'object') return null;
  const { encoding, data, ...rest } = value as Record<string, unknown>;
  if (encoding !== 'base64' || typeof data !== 'string' || Object.keys(rest).length > 0) return null;
  try {
    return Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
  } catch {
    return null;
  }
}

/** A size for people: `512 B`, `16.0 KiB`, `2.3 MiB`. */
export function sizeText(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  return bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(1)} KiB` : `${(bytes / 1024 / 1024).toFixed(1)} MiB`;
}
