// Copyright (c) 2026 the Sarita project authors
//
// What a frame's payload says beside the message itself, for units with a described
// protocol: its bytes, where it came from, the decoder's notes. A body of
// the scenario may have members of the same names, so only the frames that the runner writes are looked at.

import { hexBytes } from '../json/hex';

type Members = Record<string, unknown>;

/** The bytes shown of a message, and how many it had. */
export interface FrameBytes {
  hex: string;
  shown: Uint8Array;
  length: number;
}

/** The notes as lines of text, and how many there were (a trace keeps the first 32). */
export interface FrameNotes {
  count: number;
  lines: string[];
}

const WITH_ORIGIN = ['DELIVERED', 'MALFORMED', 'UUT_CONNECTED', 'UUT_DISCONNECTED'];

function members(value: unknown): Members | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Members) : null;
}

/** The bytes of a delivered message (`bytes: { hex, length }`) or of `MALFORMED` (`bytes` and `length`), or null. */
export function bytesOf(eventType: string, payload: unknown): FrameBytes | null {
  const body = members(payload);
  const from =
    eventType === 'DELIVERED' ? members(body?.bytes) : eventType === 'MALFORMED' ? { hex: body?.bytes, length: body?.length } : null;
  if (typeof from?.hex !== 'string' || typeof from.length !== 'number') return null;
  const shown = hexBytes(from.hex);
  return shown && { hex: from.hex, shown, length: from.length };
}

/** Where a message came from, `tcp 127.0.0.1:50123, connection 2`; '' when the frame does not say. */
export function originText(eventType: string, payload: unknown): string {
  const origin = WITH_ORIGIN.includes(eventType) ? members(members(payload)?.origin) : null;
  if (!origin) return '';
  const { address, port, transport, connection } = origin;
  if (typeof address !== 'string' || typeof port !== 'number' || typeof transport !== 'string') return '';
  const host = address.includes(':') ? `[${address}]` : address;
  const number = typeof connection === 'number' ? `, connection ${connection}` : '';
  return `${transport} ${host}:${port}${number}`;
}

/** The decoder's notes on a delivered message, or null without any. */
export function notesOf(eventType: string, payload: unknown): FrameNotes | null {
  const notes = eventType === 'DELIVERED' ? members(payload)?.notes : null;
  if (!Array.isArray(notes) || notes.length === 0) return null;
  const lines = notes.map((note) => {
    const { field, byte, bit, text } = members(note) ?? {};
    return field === undefined ? String(text) : `${field || 'the message'} (byte ${byte}, bit ${bit}): ${text}`;
  });
  // The last entry may say how many more there were: `{ text: "5 more" }`.
  const last = members(notes.at(-1));
  const more = last && last.field === undefined ? /^(\d+) more$/.exec(String(last.text)) : null;
  return { count: more ? notes.length - 1 + Number(more[1]) : notes.length, lines };
}
