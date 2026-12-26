// Copyright (c) 2026 the Sarita project authors
//
// The collapsed state of panels, remembered per panel id in the browser's localStorage. Storage may be missing or
// refuse (private windows, quotas): then panels simply start expanded and nothing is remembered.

const PREFIX = 'sarita-arena.panel.';

function storage(): Storage | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

/** Whether the panel `id` was left collapsed. */
export function readCollapsed(id: string): boolean {
  try {
    return storage()?.getItem(PREFIX + id) === 'collapsed';
  } catch {
    return false;
  }
}

/** Remembers whether the panel `id` is collapsed. */
export function writeCollapsed(id: string, collapsed: boolean): void {
  try {
    const store = storage();
    if (collapsed) store?.setItem(PREFIX + id, 'collapsed');
    else store?.removeItem(PREFIX + id);
  } catch {
    // Not remembered; the panel still works.
  }
}

/** A number remembered under `name`, or null. */
export function readNumber(name: string): number | null {
  try {
    const text = storage()?.getItem(PREFIX + name);
    const value = Number(text);
    return text && Number.isFinite(value) ? value : null;
  } catch {
    return null;
  }
}

/** Remembers a number under `name`. */
export function writeNumber(name: string, value: number): void {
  try {
    storage()?.setItem(PREFIX + name, String(value));
  } catch {
    // Not remembered.
  }
}
