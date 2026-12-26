// Copyright (c) 2026 the Sarita project authors
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { Fetch } from '../../lib/api';
import Trace from '../../pages/Trace.svelte';

const WHOLE = JSON.stringify({ item: 'Line', filler: 'y'.repeat(50), last: 'end' });
const frame = (n: number, payload: string, more: object = {}): object => ({
  ...{ id: `id-${n}`, sequenceID: n, n, sourceNode: 'Device1', eventType: 'STATUS', class: 'messages', payload },
  ...{ timestamp: { microseconds: n * 1000 }, ...more },
});
const DELIVERY = {
  bytes: { hex: '3107', length: 5000 },
  from: 'Device1',
  notes: [{ bit: 0, byte: 0, field: '_', text: 'a spare is not zero: 3' }, { text: '4 more' }],
  origin: { address: '127.0.0.1', connection: 2, port: 50123, transport: 'tcp' },
  payload: { x: 7 },
  type: 'M',
};
const FRAMES = [
  frame(1, '{"state":"ready","items":[{"id":7}],"odd key":"a \\"b\\"","held":"{\\"x\\":1}"}'),
  frame(2, WHOLE.slice(0, 20), { truncated: true, payloadSize: WHOLE.length }),
  frame(3, 'plain text'),
  frame(4, '{"encoding":"base64","data":"AEFC/w=="}'),
  frame(5, JSON.stringify(DELIVERY), { eventType: 'DELIVERED' }),
];

let instance: ReturnType<typeof mount> | null = null;
let target: HTMLElement;
let asked: URL[] = [];

const answer = (body: unknown): Response =>
  new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } });
const runner: Fetch = async (input) => {
  const url = new URL(input, 'http://127.0.0.1:7600');
  asked.push(url);
  if (url.pathname === '/api/v1/files') return answer({ dir: '', truncated: false, entries: [] });
  if (url.pathname === '/api/v1/filter') return answer({ normalized: '', ast: {} });
  if (url.pathname === '/api/v1/frame') return answer({ path: 't.jsonl', frame: frame(2, WHOLE) });
  return answer({ path: 't.jsonl', total: 5, matched: 5, offset: 0, classCounts: {}, frames: FRAMES });
};

async function settle(): Promise<void> {
  for (let i = 0; i < 12; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    flushSync();
  }
}

async function show(n: number, filter = ''): Promise<void> {
  history.replaceState(null, '', `/trace?${new URLSearchParams({ path: 't.jsonl', frame: String(n), filter })}`);
  target = document.createElement('div');
  document.body.appendChild(target);
  instance = mount(Trace, { target, props: { fetchFn: runner, debounceMs: 0 } });
  await settle();
}

const dock = (): HTMLElement => target.querySelector('.dock') as HTMLElement;
const rows = (): HTMLElement[] => [...dock().querySelectorAll<HTMLElement>('[role="treeitem"]')];
const rowOf = (name: string): HTMLElement => {
  const found = rows().find((r) => r.querySelector('.name')?.textContent === name);
  if (!found) throw new Error(`no row ${name}`);
  return found;
};
const button = (text: string): HTMLButtonElement => {
  const found = [...dock().querySelectorAll('button')].find((b) => (b.ariaLabel ?? b.textContent ?? '').trim() === text);
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
const filterText = (): string => (target.querySelector('#trace-filter-text') as HTMLInputElement).value;
const press = (element: EventTarget, key: string): void => {
  element.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
};
async function click(element: HTMLElement): Promise<void> {
  element.click();
  await settle();
}

describe('the frame detail dock', () => {
  beforeEach(() => {
    localStorage.clear();
    asked = [];
  });
  afterEach(() => {
    if (instance) unmount(instance);
    instance = null;
    document.body.innerHTML = '';
  });

  it('names the frame in its header and shows the body as a tree', async () => {
    await show(1);
    const summary = dock().querySelector('.summary')?.textContent;
    for (const part of ['#1 STATUS', 'Device1', '0.001000 s', 'messages', ' B']) expect(summary).toContain(part);
    expect(rowOf('items').getAttribute('aria-expanded')).toBe('true');
    expect(rowOf('state').querySelector('.value')?.textContent).toBe('"ready"');
  });

  it('adds a picked value to the typed filter and applies it', async () => {
    await show(1, 'n = 1 or n = 2');
    await click(rowOf('odd key'));
    await click(button('Filter on this'));
    const first = '(n = 1 or n = 2) and payload["odd key"] = "a \\"b\\""';
    expect(filterText()).toBe(first);
    expect(asked.filter((u) => u.pathname === '/api/v1/trace').pop()?.searchParams.get('highlight')).toBe(first);
    // The tree stays as it was while the table loads again, so another condition can follow.
    await click(rowOf('state'));
    await click(button('Filter on this'));
    expect(filterText()).toBe(`${first} and payload.state = "ready"`);
  });

  it('parses JSON held in a string, whose values cannot be filtered on', async () => {
    await show(1);
    await click(rowOf('held').querySelector('.parse') as HTMLElement);
    await click(rowOf('x'));
    expect(dock().querySelector('.path')?.textContent).toBe('held.x');
    expect(button('Filter on this').disabled).toBe(true);
    await click(rowOf('held').querySelector('.parse') as HTMLElement);
    expect(rows().some((r) => r.textContent?.includes('x:'))).toBe(false);
  });

  it('finds, steps and picks with the keyboard', async () => {
    await show(1);
    const find = dock().querySelector('.find') as HTMLInputElement;
    find.value = 'd';
    find.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
    // state "ready", items[0].id (its branch was closed), "odd key", held.
    expect(dock().querySelector('.found')?.textContent?.trim()).toBe('1 of 4');
    await click(button('Next match'));
    expect(dock().querySelector('.found')?.textContent?.trim()).toBe('2 of 4');
    const tree = dock().querySelector('[role="tree"]') as HTMLElement;
    const active = (): string | null | undefined =>
      document.getElementById(tree.getAttribute('aria-activedescendant') ?? '')?.querySelector('.name')?.textContent;
    expect(active()).toBe('id');
    press(tree, 'Enter');
    await settle();
    expect(dock().querySelector('.path')?.textContent).toBe('items[0].id');
    press(tree, 'ArrowLeft');
    await settle();
    expect(active()).toBe('0');
    press(tree, 'ArrowLeft');
    await settle();
    expect(rowOf('0').getAttribute('aria-expanded')).toBe('false');
    press(tree, 'ArrowRight');
    await settle();
    expect(rowOf('0').getAttribute('aria-expanded')).toBe('true');
  });

  it('fills the window and comes back with Escape or Restore, keeping the focus on the button', async () => {
    await show(1);
    await click(button('Maximise'));
    expect(dock().classList.contains('maximised')).toBe(true);
    expect(dock().getAttribute('role')).toBe('dialog');
    press(document.activeElement as Element, 'Escape');
    await settle();
    expect(dock().classList.contains('maximised')).toBe(false);
    expect(document.activeElement).toBe(button('Maximise'));
    await click(button('Maximise'));
    await click(button('Restore'));
    expect(dock().classList.contains('maximised')).toBe(false);
  });

  it('changes its height with the keyboard and remembers it', async () => {
    await show(1);
    const edge = (): HTMLElement => dock().querySelector('[role="separator"]') as HTMLElement;
    const before = Number(edge().getAttribute('aria-valuenow'));
    press(edge(), 'ArrowUp');
    await settle();
    expect(edge().getAttribute('aria-valuenow')).toBe(String(before + 24));
    if (instance) unmount(instance);
    document.body.innerHTML = '';
    await show(1);
    expect(edge().getAttribute('aria-valuenow')).toBe(String(before + 24));
  });

  it('loads a large body whole on request', async () => {
    await show(2);
    expect(dock().querySelector('.notice')?.textContent).toContain(`Showing the first 20 B of ${WHOLE.length} B`);
    expect(rows().length).toBe(0);
    await click(button('Load all'));
    const call = asked.find((u) => u.pathname === '/api/v1/frame');
    expect(call?.searchParams.get('path')).toBe('t.jsonl');
    expect(call?.searchParams.get('n')).toBe('2');
    expect(rowOf('last').querySelector('.value')?.textContent).toBe('"end"');
    expect(dock().querySelector('.notice')).toBeNull();
  });

  it('shows text that is not JSON as it is, and binary bodies as bytes', async () => {
    await show(3);
    expect(dock().querySelector('pre.text')?.textContent).toBe('plain text');
    expect(dock().textContent).toContain('Not JSON: 10 B');
    await click(target.querySelector('tr[data-n="4"]') as HTMLElement);
    expect(dock().textContent).toContain('Binary, 4 B');
    expect(dock().querySelector('.hex')?.textContent).toContain('00 41 42 ff');
  });

  it('shows the bytes of a described message, where it came from and its notes, and copies the hex', async () => {
    const written: string[] = [];
    const clipboard = { writeText: async (text: string) => void written.push(text) };
    Object.defineProperty(navigator, 'clipboard', { value: clipboard, configurable: true });
    await show(5);
    expect(dock().querySelector('.origin')?.textContent).toBe('Origin: tcp 127.0.0.1:50123, connection 2');
    expect(dock().querySelector('.notes summary')?.textContent).toBe('Notes: 5');
    expect(dock().querySelector('.notes li')?.textContent).toBe('_ (byte 0, bit 0): a spare is not zero: 3');
    expect((dock().querySelector('.bytes') as HTMLDetailsElement).open).toBe(true);
    expect(dock().querySelector('.length')?.textContent).toBe('5000 bytes, showing the first 2 of 5000 bytes');
    expect(dock().querySelector('.dump')?.textContent).toMatch(/^00000000 {2}31 07 +1\.$/);
    await click(button('Copy hex'));
    expect(written).toEqual(['3107']);
    expect(dock().querySelector('.bytes [role="status"]')?.textContent).toBe('Hex copied');
    Reflect.deleteProperty(navigator, 'clipboard');
    // A frame without them has none of the three.
    await click(target.querySelector('tr[data-n="1"]') as HTMLElement);
    for (const part of ['.origin', '.notes', '.bytes']) expect(dock().querySelector(part)).toBeNull();
  });
});
