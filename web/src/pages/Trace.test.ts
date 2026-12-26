// Copyright (c) 2026 the Sarita project authors
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { Fetch } from '../lib/api';
import Trace from './Trace.svelte';

const FRAMES = [
  ['Device1', 'PING', 'messages', '{"seq":1}'],
  ['ServiceA', 'DELIVERED', 'messages', '{"type":"PING"}'],
  ['ServiceA', 'PONG', 'messages', '{"seq":1}'],
  ['Device1', 'FAULT_APPLIED', 'faults', '{"kind":"drop"}'],
  ['Device1', 'PONG', 'messages', '{"seq":2}'],
  ['Device1', 'BARRIER_ARRIVAL', 'internal', '{}'],
].map(([sourceNode, eventType, cls, payload], i) => ({
  id: `id-${i + 1}`,
  sequenceID: i + 1,
  n: i + 1,
  sourceNode,
  eventType,
  class: cls,
  payload,
  timestamp: { microseconds: (i + 1) * 100000 },
}));

/** A runner answering /files, /filter and /trace from FRAMES; every asked URL is kept. */
function runner(): { fetch: Fetch; asked: URL[] } {
  const asked: URL[] = [];
  const json = (status: number, body: unknown): Response =>
    new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
  const fetch: Fetch = async (input) => {
    const url = new URL(input, 'http://127.0.0.1:7600');
    asked.push(url);
    const q = url.searchParams;
    if (url.pathname === '/api/v1/files') {
      return json(200, {
        dir: '',
        truncated: false,
        entries: [
          { name: 'runs', path: 'runs', kind: 'folder', size: null, modified: 0 },
          { name: 't.jsonl', path: 't.jsonl', kind: 'trace', size: 10, modified: 0 },
          { name: 'notes.txt', path: 'notes.txt', kind: 'other', size: 3, modified: 0 },
        ],
      });
    }
    if (url.pathname === '/api/v1/filter') {
      const where = q.get('where') ?? '';
      const at = where.indexOf('typo');
      if (at >= 0) {
        const position = { parameter: 'where', offset: at, line: 1, column: at + 1, expected: 'a field' };
        return json(400, {
          error: { kind: 'bad_request', message: `unknown field 'typo'`, location: `where:1:${at + 1}`, position },
        });
      }
      return json(200, { normalized: where, ast: {} });
    }
    if (q.get('path') === 'bad.jsonl') {
      return json(422, { error: { kind: 'invalid', message: "'bad.jsonl': line 2: not a frame", location: 'bad.jsonl:2:1' } });
    }
    const classes = /class in \(([^)]*)\)/.exec(q.get('where') ?? '')?.[1].split(', ');
    const kept = FRAMES.filter((f) => !classes || classes.includes(f.class));
    const highlight = q.get('highlight');
    const isHit = (f: (typeof FRAMES)[number]): boolean => !!highlight && highlight.includes(`"${f.eventType}"`);
    const offset = Number(q.get('offset'));
    const limit = Number(q.get('limit'));
    const counts: Record<string, number> = {};
    for (const f of FRAMES) counts[f.class] = (counts[f.class] ?? 0) + 1;
    const page = kept.slice(offset, offset + limit).map((f) => (highlight ? { ...f, hit: isHit(f) } : f));
    const answer: Record<string, unknown> = {
      path: q.get('path'),
      total: FRAMES.length,
      matched: kept.length,
      offset,
      classCounts: counts,
      frames: page,
    };
    if (highlight) {
      const hits = kept.filter(isHit).map((f) => f.n);
      Object.assign(answer, { hits: hits.length, hitNumbers: hits, hitNumbersTruncated: false });
    }
    return json(200, answer);
  };
  return { fetch, asked };
}

async function settle(): Promise<void> {
  for (let i = 0; i < 12; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    flushSync();
  }
}

let instance: ReturnType<typeof mount> | null = null;

async function show(query = '?path=t.jsonl', pageSize = 200): Promise<{ target: HTMLElement; asked: URL[] }> {
  history.replaceState(null, '', `/trace${query}`);
  const target = document.createElement('div');
  document.body.appendChild(target);
  const { fetch, asked } = runner();
  instance = mount(Trace, { target, props: { fetchFn: fetch, debounceMs: 0, pageSize } });
  await settle();
  return { target, asked };
}

const traces = (asked: URL[]): URL[] => asked.filter((u) => u.pathname === '/api/v1/trace');
const last = (asked: URL[]): URLSearchParams => traces(asked)[traces(asked).length - 1].searchParams;
const rows = (target: HTMLElement): HTMLTableRowElement[] => [...target.querySelectorAll<HTMLTableRowElement>('tbody tr')];
const button = (target: HTMLElement, text: string): HTMLButtonElement => {
  const found = [...target.querySelectorAll('button')].find((b) => b.textContent?.trim().startsWith(text));
  if (!found) throw new Error(`no button ${text}`);
  return found;
};
function type(target: HTMLElement, id: string, value: string): void {
  const input = target.querySelector<HTMLInputElement>(`#${id}`);
  if (!input) throw new Error(`no input ${id}`);
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
}

describe('the trace screen', () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => {
    if (instance) unmount(instance);
    instance = null;
    document.body.innerHTML = '';
  });

  it('lists the folder and renders the open trace without tool-internal frames', async () => {
    const { target, asked } = await show();
    expect(target.querySelector('.path')?.textContent).toBe('t.jsonl');
    expect(target.querySelector('.counts')?.textContent).toContain('6 frames in the trace');
    expect(rows(target).map((r) => r.cells[3].textContent)).toEqual(['PING', 'DELIVERED', 'PONG', 'FAULT_APPLIED', 'PONG']);
    expect(rows(target)[0].cells[1].textContent).toBe('0.100000');
    expect(last(asked).get('where')).toBe('class in (messages, faults, lifecycle, rules, checks, actions)');
    expect(button(target, 'messages').textContent).toContain('4');
    expect(button(target, 'internal').getAttribute('aria-pressed')).toBe('false');
    // Folders and traces are buttons; other files are inert.
    expect(button(target, 'runs/')).toBeTruthy();
    expect([...target.querySelectorAll('button')].some((b) => b.textContent?.includes('notes.txt'))).toBe(false);
  });

  it('asks for other classes when a chip is toggled and keeps it in the address', async () => {
    const { target, asked } = await show();
    button(target, 'faults').click();
    await settle();
    expect(last(asked).get('where')).toBe('class in (messages, lifecycle, rules, checks, actions)');
    expect(rows(target).map((r) => r.cells[4].textContent)).not.toContain('faults');
    expect(new URLSearchParams(location.search).get('off')).toBe('faults,internal');
  });

  it('shows a filter mistake with its position and does not apply it', async () => {
    const { target, asked } = await show();
    const before = traces(asked).length;
    type(target, 'trace-filter-text', 'n = 1 and typo = 2');
    await settle();
    const alert = target.querySelector('#trace-filter-error');
    expect(alert?.textContent).toContain("unknown field 'typo'");
    expect(alert?.querySelector('mark')?.textContent).toBe('t');
    expect(alert?.textContent).toContain('line 1, column 11');
    expect(traces(asked).length).toBe(before);
    type(target, 'trace-filter-text', 'type = PONG');
    await settle();
    expect(target.querySelector('#trace-filter-error')).toBeNull();
    expect(last(asked).get('highlight')).toBe('type = PONG');
  });

  it('hides the rest when asked, through where', async () => {
    const { target, asked } = await show('?path=t.jsonl&filter=type+%3D+PONG&mode=hide');
    expect(last(asked).get('where')).toBe(
      '(class in (messages, faults, lifecycle, rules, checks, actions)) and (type = PONG)',
    );
    expect(last(asked).get('highlight')).toBeNull();
    expect((target.querySelector('#trace-filter-text') as HTMLInputElement).value).toBe('type = PONG');
  });

  it('tints the search hits and steps through them with previous and next', async () => {
    const { target, asked } = await show();
    type(target, 'trace-search-text', 'PONG');
    await settle();
    expect(last(asked).get('highlight')).toBe('text contains "PONG"');
    expect(rows(target).filter((r) => r.classList.contains('hit')).map((r) => r.cells[0].textContent)).toEqual(['3', '5']);
    expect(target.querySelector('.hits')?.textContent).toBe('– of 2');
    const selected = (): string | undefined =>
      rows(target).find((r) => r.getAttribute('aria-selected') === 'true')?.cells[0].textContent ?? undefined;
    button(target, 'Next').click();
    await settle();
    expect(selected()).toBe('3');
    expect(target.querySelector('.hits')?.textContent).toBe('1 of 2');
    button(target, 'Next').click();
    await settle();
    expect(selected()).toBe('5');
    button(target, 'Next').click();
    await settle();
    expect(selected()).toBe('3');
    button(target, 'Previous').click();
    await settle();
    expect(selected()).toBe('5');
    expect(new URLSearchParams(location.search).get('frame')).toBe('5');
    button(target, 'Raw').click();
    await settle();
    expect(target.querySelector('pre.raw')?.textContent).toBe('{\n  "seq": 2\n}');
  });

  it('moves the selection with the arrow keys and loads more pages on request', async () => {
    const { target } = await show('?path=t.jsonl&frame=1', 2);
    expect(rows(target).length).toBe(2);
    expect(target.querySelector('.more')?.textContent).toContain('2 of 5 frames loaded');
    const grid = target.querySelector('table') as HTMLTableElement;
    grid.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    await settle();
    expect(grid.getAttribute('aria-activedescendant')).toBe('trace-frame-2');
    button(target, 'Load more').click();
    await settle();
    expect(rows(target).length).toBe(4);
  });

  it('shows a server error with its kind, and says when every class is off', async () => {
    const { target } = await show('?path=bad.jsonl');
    const alert = target.querySelector('.error[role="alert"]');
    expect(alert?.textContent).toContain('invalid');
    expect(alert?.textContent).toContain('line 2: not a frame');
    expect(alert?.textContent).toContain('bad.jsonl:2:1');
    if (instance) unmount(instance);
    instance = null;
    document.body.innerHTML = '';
    const off = await show('?path=t.jsonl&off=messages,faults,lifecycle,rules,checks,actions,internal');
    expect(off.target.textContent).toContain('Every class is switched off.');
  });
});
