// Copyright (c) 2026 the Sarita project authors
//
// Bytes for display: a hex dump, 16 to a row (offset in hex, two groups of eight, printable ASCII), and hex text read
// as bytes.

const ROW = 16;

function group(row: number[]): string {
  return row.map((byte) => byte.toString(16).padStart(2, '0')).join(' ');
}

/** The first `limit` bytes as rows; a short last row is filled up, so that its ASCII stands below that of the others. */
export function hexRows(bytes: Uint8Array, limit = bytes.length): string[] {
  const rows: string[] = [];
  const end = Math.min(bytes.length, limit);
  for (let at = 0; at < end; at += ROW) {
    const row = [...bytes.subarray(at, Math.min(at + ROW, end))];
    const hex = `${group(row.slice(0, 8)).padEnd(23)}  ${group(row.slice(8)).padEnd(23)}`;
    const ascii = row.map((b) => (b >= 0x20 && b < 0x7f ? String.fromCharCode(b) : '.')).join('');
    rows.push(`${at.toString(16).padStart(8, '0')}  ${hex}  ${ascii}`);
  }
  return rows;
}

/** The first `limit` bytes as text, a line for each row. */
export function hexDump(bytes: Uint8Array, limit?: number): string {
  return hexRows(bytes, limit).join('\n');
}

/** The bytes that hex text (two digits each, nothing between) stands for, or null when it is no such text. */
export function hexBytes(text: string): Uint8Array | null {
  if (!/^(?:[0-9a-f]{2})*$/i.test(text)) return null;
  return Uint8Array.from({ length: text.length / 2 }, (_, i) => parseInt(text.slice(2 * i, 2 * i + 2), 16));
}

/** The line above a dump of `shown` bytes of a message of `length`: how many there are, and whether some are left out. */
export function lengthNote(shown: number, length: number): string {
  const all = `${length} ${length === 1 ? 'byte' : 'bytes'}`;
  return shown < length ? `${all}, showing the first ${shown} of ${all}` : all;
}
