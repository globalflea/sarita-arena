<!-- Copyright (c) 2026 the Sarita project authors -->
<!--
  Any JSON value as a tree, with a raw view, find, "parse as JSON" for strings that hold JSON, and picking a value.
  The rows come from the model (tree.ts); only those in view are in the page, so large values stay fast (every row has
  the same height). One tab stop: arrow keys move, open and close, Enter picks. It knows nothing of traces: the parent
  hears of a pick through `onpick` and adds its own buttons with `actions`.
-->
<script lang="ts">
  import { type Snippet, tick, untrack } from 'svelte';
  import { copyToClipboard } from '../clipboard';
  import * as model from './tree';
  import FindBox from './FindBox.svelte';
  import JsonRow from './JsonRow.svelte';
  import { copyText, parseHeld, prettyText } from './value';

  interface Pick {
    path: model.Path;
    value: unknown;
    heldIn: number | null;
  }
  interface Props {
    value: unknown;
    /** What the tree shows, for screen readers. */
    label?: string;
    /** The picked value, or null when a new value is shown. */
    onpick?: (pick: Pick | null) => void;
    /** Buttons beside "Copy path" and "Copy value" while a value is picked. */
    actions?: Snippet;
  }

  let { value, label = 'JSON', onpick, actions }: Props = $props();

  const ROW = 28;
  const BEYOND = 10;
  const uid = $props.id();

  let tree = $state.raw(model.newTree());
  let cursor = $state('[]');
  let picked = $state.raw<model.Row | null>(null);
  let raw = $state(false);
  let wrap = $state(true);
  let note = $state('');
  let query = $state('');
  let regex = $state(false);
  let current = $state(0);
  let scroller = $state<HTMLElement | null>(null);
  let top = $state(0);
  let height = $state(0);

  const rows = $derived(model.visibleRows(value, tree));
  const cursorAt = $derived(Math.max(0, rows.findIndex((r) => r.key === cursor)));
  const first = $derived(Math.min(Math.max(0, Math.floor(top / ROW) - BEYOND), Math.max(0, rows.length - 1)));
  const windowed = $derived(rows.slice(first, first + Math.ceil((height || 600) / ROW) + 2 * BEYOND));
  const cursorShown = $derived(cursorAt >= first && cursorAt < first + windowed.length);

  const parsed = $derived(tree.parsed);
  const matcher = $derived(model.matcher(query, regex));
  const problem = $derived(matcher && 'error' in matcher ? matcher.error : '');
  const matches = $derived(matcher && 'test' in matcher ? model.findMatches(value, parsed, matcher.test) : []);
  const marks = $derived(new Map(matches.map((m) => [m.key, m])));
  const currentKey = $derived(matches[current]?.key);

  // Another value: a fresh tree, nothing picked, the same search.
  $effect.pre(() => {
    void value;
    untrack(() => {
      tree = model.newTree();
      cursor = '[]';
      picked = null;
      note = '';
      onpick?.(null);
      showMatches();
    });
  });

  $effect(() => {
    const element = scroller;
    if (!element) return;
    top = element.scrollTop;
    height = element.clientHeight;
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => (height = element.clientHeight));
    observer.observe(element);
    return () => observer.disconnect();
  });

  async function moveTo(key: string): Promise<void> {
    cursor = key;
    await tick();
    if (!scroller) return;
    const y = cursorAt * ROW;
    const visible = scroller.clientHeight;
    if (y < scroller.scrollTop) scroller.scrollTop = y;
    else if (y + ROW > scroller.scrollTop + visible) scroller.scrollTop = y + ROW - visible;
    top = scroller.scrollTop;
  }

  /** Opens the branches with matches and goes to the first. */
  function showMatches(): void {
    current = 0;
    if (matches.length === 0) return;
    tree = model.openMatches(tree, matches);
    goTo(0);
  }

  function goTo(index: number): void {
    if (matches.length === 0) return;
    current = (index + matches.length) % matches.length;
    tree = model.reveal(value, tree, matches[current]);
    void moveTo(matches[current].key);
  }

  function find(text: string, asRegex: boolean): void {
    query = text;
    regex = asRegex;
    showMatches();
  }

  function pick(row: model.Row): void {
    picked = row;
    note = '';
    onpick?.({ path: row.path, value: row.value, heldIn: row.heldIn });
  }

  function use(row: model.Row): void {
    if (row.kind === 'more') tree = model.showMore(tree, row.path);
    else pick(row);
  }

  const canParse = (row: model.Row): boolean =>
    row.kind === 'string' && typeof row.value === 'string' && parseHeld(row.value) !== undefined;

  function toggleParsed(row: model.Row): void {
    tree = row.parsed ? model.showAsString(tree, row.path) : model.parseInPlace(tree, row.path, String(row.value));
    // A value picked inside the string is no longer shown; and the string's row changed.
    const again = rows.find((r) => r.key === (picked?.key ?? ''));
    picked = again ?? null;
    if (!again) onpick?.(null);
    current = Math.min(current, Math.max(0, matches.length - 1));
    void moveTo(row.key);
  }

  function click(event: MouseEvent): void {
    const target = event.target instanceof Element ? event.target : null;
    const row = rows[Number(target?.closest('[data-row]')?.getAttribute('data-row') ?? NaN)];
    if (!row) return;
    cursor = row.key;
    if (target?.closest('.parse')) toggleParsed(row);
    else if (target?.closest('.chevron') && row.count > 0) tree = model.setOpen(tree, row.key, !row.open);
    else use(row);
  }

  function key(event: KeyboardEvent): void {
    const row = rows[cursorAt];
    const go = (index: number): void => void moveTo(rows[Math.min(rows.length - 1, Math.max(0, index))].key);
    const parent = (): void => {
      for (let i = cursorAt - 1; i >= 0; i -= 1) if (rows[i].depth < row.depth) return go(i);
    };
    const actionsByKey: Record<string, () => void> = {
      ArrowDown: () => go(cursorAt + 1),
      ArrowUp: () => go(cursorAt - 1),
      Home: () => go(0),
      End: () => go(rows.length - 1),
      ArrowRight: () => {
        if (row.open) go(cursorAt + 1);
        else if (row.count > 0 && row.kind !== 'more') tree = model.setOpen(tree, row.key, true);
      },
      ArrowLeft: () => (row.open ? (tree = model.setOpen(tree, row.key, false)) : parent()),
      Enter: () => use(row),
      ' ': () => use(row),
    };
    const action = actionsByKey[event.key];
    if (!action || event.altKey || event.ctrlKey || event.metaKey) return;
    event.preventDefault();
    action();
  }

  async function copy(text: string, what: string): Promise<void> {
    note = await copyToClipboard(text, what);
  }
</script>

<div class="json">
  <div class="bar">
    <button type="button" class="control" aria-pressed={raw} onclick={() => (raw = !raw)}>Raw</button>
    {#if raw}
      <label class="check"><input type="checkbox" bind:checked={wrap} /> Wrap lines</label>
    {:else}
      <button type="button" class="control" onclick={() => (tree = model.expandAll(tree))}>Expand all</button>
      <button type="button" class="control" onclick={() => (tree = model.collapseAll(tree))}>Collapse all</button>
      <FindBox {query} {regex} {problem} {current} count={matches.length} onfind={find} onstep={(by) => goTo(current + by)} />
    {/if}
  </div>

  {#if raw}
    <pre class="raw mono" class:wrap>{prettyText(value)}</pre>
  {:else}
    <div
      class="rows mono"
      role="tree"
      tabindex="0"
      aria-label={label}
      aria-activedescendant={cursorShown ? `${uid}-${cursorAt}` : undefined}
      bind:this={scroller}
      onscroll={(event) => (top = event.currentTarget.scrollTop)}
      onclick={click}
      onkeydown={key}
    >
      <div role="none" style:height="{first * ROW}px"></div>
      {#each windowed as row, i (row.key)}
        <JsonRow
          {row}
          id="{uid}-{first + i}"
          index={first + i}
          cursor={first + i === cursorAt}
          current={row.key === currentKey}
          picked={row.key === picked?.key}
          match={marks.get(row.key)}
          canParse={canParse(row)}
        />
      {/each}
      <div role="none" style:height="{Math.max(0, rows.length - first - windowed.length) * ROW}px"></div>
    </div>
    {#if picked}
      {@const row = picked}
      <div class="bar picked">
        <span class="path mono" title={model.pathText(row.path)}>{model.pathText(row.path) || '(the whole body)'}</span>
        <button type="button" class="control" onclick={() => copy(model.pathText(row.path), 'Path')}>Copy path</button>
        <button type="button" class="control" onclick={() => copy(copyText(row.value), 'Value')}>Copy value</button>
        {#if row.parsed || canParse(row)}
          <button type="button" class="control" onclick={() => toggleParsed(row)}>{row.parsed ? 'Show as string' : 'Parse as JSON'}</button>
        {/if}
        {@render actions?.()}
        <span class="note" role="status">{note}</span>
      </div>
    {/if}
  {/if}
</div>

<style>
  .json {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-2);
    min-height: 140px;
  }
  .bar {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
  }
  .check {
    display: inline-flex;
    gap: var(--space-1);
    align-items: center;
    min-height: var(--control-height);
  }
  .rows,
  .raw {
    flex: 1;
    min-height: 0;
    margin: 0;
    overflow: auto;
    overscroll-behavior: contain;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    font-size: var(--font-size-small);
  }
  .raw {
    padding: var(--space-2);
    white-space: pre;
  }
  .raw.wrap {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .rows:focus-visible {
    outline-offset: -2px;
  }
  .picked .path {
    max-width: 50%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    color: var(--muted);
  }
</style>
