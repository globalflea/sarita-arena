// Copyright (c) 2026 the Sarita project authors
//
// The model of the JSON tree: which branches are open, which strings are shown parsed, and the flat list of rows that
// follows from it. Pure functions; every change gives a new state. A node is known by its path (member names and
// array indexes); the members of JSON held in a string continue the string's own path.

import { type Kind, kindOf, parseHeld, scalarText } from './value';

export type Segment = string | number;
export type Path = readonly Segment[];

/** Children of one node shown at first, and added by each "show more". */
export const CHILD_CAP = 200;
/** The most matches a search lists. */
export const MAX_MATCHES = 10_000;

export interface TreeState {
  /** Nodes above this depth are open unless `toggled` says otherwise (the root has depth 0). */
  depth: number;
  toggled: ReadonlyMap<string, boolean>;
  /** Strings shown as the JSON they hold, by node. */
  parsed: ReadonlyMap<string, unknown>;
  /** Children shown of a node, when more than CHILD_CAP. */
  shown: ReadonlyMap<string, number>;
}

/** One visible row: a node, or `more` (the rest of its parent's children, not shown). */
export interface Row {
  key: string;
  /** The node's path; for `more`, its parent's. */
  path: Path;
  depth: number;
  /** Member name, array index, or null for the root. */
  name: Segment | null;
  kind: Kind | 'more';
  value: unknown;
  /** Children of an object or array; for `more`, how many are hidden. */
  count: number;
  open: boolean;
  /** A string shown as the JSON it holds. */
  parsed: boolean;
  /** The length of the path to the outermost string this node is held in, or null. */
  heldIn: number | null;
  position: number;
  siblings: number;
}

export interface Match {
  key: string;
  path: Path;
  inName: boolean;
  inValue: boolean;
}

export const keyOf = (path: Path): string => JSON.stringify(path);

/** A fresh tree: two levels open. */
export function newTree(): TreeState {
  return { depth: 2, toggled: new Map(), parsed: new Map(), shown: new Map() };
}

const having = <V>(map: ReadonlyMap<string, V>, key: string, value: V): ReadonlyMap<string, V> =>
  new Map(map).set(key, value);

export function setOpen(state: TreeState, key: string, open: boolean): TreeState {
  return { ...state, toggled: having(state.toggled, key, open) };
}

export function expandAll(state: TreeState): TreeState {
  return { ...state, depth: Infinity, toggled: new Map() };
}

/** Closes everything below the root, whose members stay listed. */
export function collapseAll(state: TreeState): TreeState {
  return { ...state, depth: 1, toggled: new Map() };
}

/** Shows CHILD_CAP more children of the node at `path`. */
export function showMore(state: TreeState, path: Path): TreeState {
  const key = keyOf(path);
  return { ...state, shown: having(state.shown, key, (state.shown.get(key) ?? CHILD_CAP) + CHILD_CAP) };
}

/** Shows the string at `path` as the JSON it holds, opened; the same state when it holds none. */
export function parseInPlace(state: TreeState, path: Path, text: string): TreeState {
  const held = parseHeld(text);
  if (held === undefined) return state;
  const key = keyOf(path);
  return { ...setOpen(state, key, true), parsed: having(state.parsed, key, held) };
}

/** Shows the string at `path` as a string again. */
export function showAsString(state: TreeState, path: Path): TreeState {
  const parsed = new Map(state.parsed);
  parsed.delete(keyOf(path));
  return { ...state, parsed };
}

/** The children's names, or null for a scalar. */
function namesOf(value: unknown): { count: number; at: (i: number) => Segment } | null {
  if (Array.isArray(value)) return { count: value.length, at: (i) => i };
  if (kindOf(value) !== 'object') return null;
  const names = Object.keys(value as object);
  return { count: names.length, at: (i) => names[i] };
}

const child = (value: unknown, name: Segment): unknown => (value as Record<Segment, unknown>)[name];

/** What a node shows: its value, or the JSON its string holds when that is asked for. */
function shownValue(parsed: ReadonlyMap<string, unknown>, key: string, value: unknown): unknown {
  return typeof value === 'string' && parsed.has(key) ? parsed.get(key) : value;
}

/** The rows of the open part of the tree, top to bottom. */
export function visibleRows(root: unknown, state: TreeState): Row[] {
  const rows: Row[] = [];
  const visit = (value: unknown, path: Path, heldIn: number | null, position: number, siblings: number): void => {
    const key = keyOf(path);
    const depth = path.length;
    const shown = shownValue(state.parsed, key, value);
    const parsed = typeof value === 'string' && state.parsed.has(key);
    const names = namesOf(shown);
    const count = names?.count ?? 0;
    const open = count > 0 && (state.toggled.get(key) ?? depth < state.depth);
    const name = depth === 0 ? null : path[depth - 1];
    rows.push({ key, path, depth, name, kind: kindOf(shown), value, count, open, parsed, heldIn, position, siblings });
    if (!names || !open) return;
    const limit = Math.min(count, state.shown.get(key) ?? CHILD_CAP);
    const within = heldIn ?? (parsed ? depth : null);
    const listed = limit < count ? limit + 1 : limit;
    for (let i = 0; i < limit; i += 1) {
      const next = names.at(i);
      visit(child(shown, next), [...path, next], within, i + 1, listed);
    }
    if (limit < count) {
      rows.push({
        key: `${key}+more`,
        path,
        depth: depth + 1,
        name: null,
        kind: 'more',
        value: undefined,
        count: count - limit,
        open: false,
        parsed: false,
        heldIn: within,
        position: listed,
        siblings: listed,
      });
    }
  };
  visit(root, [], null, 1, 1);
  return rows;
}

/** A test for the find box: plain text ignoring case, or a regular expression ignoring case. Null for no text. */
export function matcher(text: string, regex: boolean): { test: (s: string) => boolean } | { error: string } | null {
  if (text === '') return null;
  if (!regex) {
    const wanted = text.toLowerCase();
    return { test: (s) => s.toLowerCase().includes(wanted) };
  }
  try {
    const pattern = new RegExp(text, 'i');
    return { test: (s) => pattern.test(s) };
  } catch (cause) {
    return { error: cause instanceof Error ? cause.message : String(cause) };
  }
}

/** Every node whose member name or scalar value matches, in the tree's order, closed branches included. */
export function findMatches(
  root: unknown,
  parsed: ReadonlyMap<string, unknown>,
  test: (text: string) => boolean,
): Match[] {
  const found: Match[] = [];
  const visit = (value: unknown, path: Path): void => {
    if (found.length >= MAX_MATCHES) return;
    const key = keyOf(path);
    const shown = shownValue(parsed, key, value);
    const names = namesOf(shown);
    const name = path[path.length - 1];
    const inName = typeof name === 'string' && test(name);
    const inValue = !names && test(typeof shown === 'string' ? shown : scalarText(shown));
    if (inName || inValue) found.push({ key, path, inName, inValue });
    for (let i = 0; names && i < names.count; i += 1) {
      const next = names.at(i);
      visit(child(shown, next), [...path, next]);
    }
  };
  visit(root, []);
  return found;
}

/** Opens every branch that holds one of `matches`. */
export function openMatches(state: TreeState, matches: readonly Match[]): TreeState {
  const toggled = new Map(state.toggled);
  for (const { path } of matches) {
    for (let i = 0; i < path.length; i += 1) toggled.set(keyOf(path.slice(0, i)), true);
  }
  return { ...state, toggled };
}

/** Makes the node of `match` visible: its branches open, and enough children shown to include it. */
export function reveal(root: unknown, state: TreeState, match: Match): TreeState {
  const opened = openMatches(state, [match]);
  const shown = new Map(state.shown);
  let value = root;
  match.path.forEach((name, i) => {
    const key = keyOf(match.path.slice(0, i));
    value = shownValue(state.parsed, key, value);
    const at = typeof name === 'number' ? name : Object.keys(value as object).indexOf(name);
    if (at >= (shown.get(key) ?? CHILD_CAP)) shown.set(key, (Math.floor(at / CHILD_CAP) + 1) * CHILD_CAP);
    value = child(value, name);
  });
  return { ...opened, shown };
}

/** A path as text: `items[3].id`, `["odd name"].x`; empty for the root. */
export function pathText(path: Path): string {
  return path
    .map((s) => (typeof s === 'number' ? `[${s}]` : /^[A-Za-z0-9_-]+$/.test(s) ? `.${s}` : `[${JSON.stringify(s)}]`))
    .join('')
    .replace(/^\./, '');
}
