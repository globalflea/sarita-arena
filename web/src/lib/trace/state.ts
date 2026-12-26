// Copyright (c) 2026 the Sarita project authors
//
// The trace screen's state in the page address (`/trace?path=…&filter=…&mode=hide&search=…&regex=1&off=…&frame=7`),
// so a reload or a shared link reopens the same view. Absent parameters take their defaults; `off` absent means the
// default (tool-internal frames hidden), `off=` (empty) means every class is on.

import { CLASSES } from './expr';

/** How the typed filter is used: mark the frames it matches, or hide the others. */
export type FilterMode = 'highlight' | 'hide';

/** What the trace screen shows. */
export interface TraceState {
  /** The trace file, relative to the served root ('' for none). */
  path: string;
  /** The typed filter expression. */
  filter: string;
  mode: FilterMode;
  /** The search box's text. */
  search: string;
  /** Whether the search box holds a regular expression. */
  regex: boolean;
  /** The classes switched off, in display order. */
  off: string[];
  /** The selected frame's number, or null. */
  frame: number | null;
}

/** The classes switched off when the address does not say. */
export const DEFAULT_OFF: readonly string[] = ['internal'];

/** The state of a fresh screen. */
export function defaultState(): TraceState {
  return { path: '', filter: '', mode: 'highlight', search: '', regex: false, off: [...DEFAULT_OFF], frame: null };
}

/** The state in a query string (`?…`, with or without the `?`). Unknown values fall back to the defaults. */
export function fromQuery(query: string): TraceState {
  const params = new URLSearchParams(query);
  const state = defaultState();
  state.path = params.get('path') ?? '';
  state.filter = params.get('filter') ?? '';
  state.mode = params.get('mode') === 'hide' ? 'hide' : 'highlight';
  state.search = params.get('search') ?? '';
  state.regex = params.get('regex') === '1';
  const off = params.get('off');
  if (off !== null) {
    const named = off.split(',').filter((c) => c !== '');
    state.off = CLASSES.filter((c) => named.includes(c));
  }
  const frame = Number(params.get('frame'));
  state.frame = params.has('frame') && Number.isSafeInteger(frame) && frame >= 0 ? frame : null;
  return state;
}

/** The state as a query string (with `?`, or '' when everything is the default), parameters in a fixed order. */
export function toQuery(state: TraceState): string {
  const params = new URLSearchParams();
  if (state.path) params.set('path', state.path);
  if (state.filter) params.set('filter', state.filter);
  if (state.mode === 'hide') params.set('mode', 'hide');
  if (state.search) params.set('search', state.search);
  if (state.regex) params.set('regex', '1');
  const off = CLASSES.filter((c) => state.off.includes(c));
  if (off.join(',') !== DEFAULT_OFF.join(',')) params.set('off', off.join(','));
  if (state.frame !== null) params.set('frame', String(state.frame));
  const text = params.toString();
  return text ? `?${text}` : '';
}
