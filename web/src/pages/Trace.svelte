<!-- Copyright (c) 2026 the Sarita project authors -->
<!--
  The trace screen, first version: choose a trace (Files), search and filter it, page through its frames and look at
  one. Its state lives in the page address (lib/trace/state.ts). Filters are checked by the runner (/api/v1/filter)
  before they are applied; the class chips and a hiding filter go into `where=`, a highlighting filter and the search
  into `highlight=`.
-->
<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import FilesPanel from '../components/trace/FilesPanel.svelte';
  import FilterPanel from '../components/trace/FilterPanel.svelte';
  import FrameDock from '../components/trace/FrameDock.svelte';
  import FramesTable from '../components/trace/FramesTable.svelte';
  import { type ApiError, type Fetch, asApiError } from '../lib/api';
  import Panel from '../lib/Panel.svelte';
  import { type TracePage, type TraceFrame, filterProblem, getTrace } from '../lib/trace/api';
  import { CLASSES, classExpression, joined, searchExpression, withCondition } from '../lib/trace/expr';
  import { type FilterMode, fromQuery, toQuery } from '../lib/trace/state';

  interface Props {
    fetchFn?: Fetch;
    /** Milliseconds between the last key and checking a filter or search. */
    debounceMs?: number;
    /** Frames per page. */
    pageSize?: number;
  }

  let { fetchFn = fetch, debounceMs = 300, pageSize = 200 }: Props = $props();

  const initial = fromQuery(typeof location === 'undefined' ? '' : location.search);
  // Applied state (what the table shows, and the page address).
  let path = $state(initial.path);
  let filter = $state('');
  let mode = $state<FilterMode>(initial.mode);
  let search = $state('');
  let regex = $state(initial.regex);
  let off = $state<string[]>(initial.off);
  let selected = $state<number | null>(initial.frame);
  // What is typed, and the runner's verdict on it.
  let filterDraft = $state(initial.filter);
  let filterError = $state<ApiError | null>(null);
  let searchDraft = $state(initial.search);
  let searchError = $state<ApiError | null>(null);
  let ready = $state(false);

  let page = $state<TracePage | null>(null);
  let frames = $state<TraceFrame[]>([]);
  let counts = $state<Record<string, number> | null>(null);
  let loading = $state(false);
  let error = $state<ApiError | null>(null);
  let asked = 0;

  const allOff = $derived(off.length === CLASSES.length);
  const where = $derived(joined([classExpression(off), mode === 'hide' ? filter : null], 'and'));
  const highlight = $derived(joined([mode === 'highlight' ? filter : null, searchExpression(search, regex)], 'or'));
  const hitNumbers = $derived(page?.hitNumbers ?? []);
  // The dock keeps the selected frame while the table is loaded again (and when a filter hides it).
  let kept: TraceFrame | null = null;
  const selectedFrame = $derived.by(() => {
    kept = frames.find((f) => f.n === selected) ?? (kept?.n === selected ? kept : null);
    return kept;
  });
  const hitText = $derived.by(() => {
    if (!highlight || !page) return '';
    const at = selected === null ? -1 : hitNumbers.indexOf(selected);
    const of = `${page.hits ?? 0}${page.hitNumbersTruncated ? '+' : ''}`;
    return `${at < 0 ? '–' : at + 1} of ${of}`;
  });

  const verdict = (text: string): Promise<ApiError | null> => filterProblem(text, fetchFn);

  let filterTimer: ReturnType<typeof setTimeout> | undefined;
  let filterAsked = 0;
  function typedFilter(text: string): void {
    filterDraft = text;
    clearTimeout(filterTimer);
    filterTimer = setTimeout(() => void applyFilter(text), debounceMs);
  }

  async function applyFilter(text: string): Promise<void> {
    const mine = ++filterAsked;
    const problem = await verdict(text);
    if (mine !== filterAsked) return;
    filterError = problem;
    if (!problem) filter = text.trim();
  }

  /** "Filter on this": the condition joined to what is typed, applied at once. */
  function addCondition(condition: string): void {
    clearTimeout(filterTimer);
    filterDraft = withCondition(filterDraft, condition);
    void applyFilter(filterDraft);
  }

  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  let searchAsked = 0;
  function typedSearch(text: string, asRegex: boolean): void {
    searchDraft = text;
    clearTimeout(searchTimer);
    searchTimer = setTimeout(async () => {
      const mine = ++searchAsked;
      const problem = await verdict(searchExpression(text, asRegex) ?? '');
      if (mine !== searchAsked) return;
      searchError = problem;
      if (!problem) {
        search = text;
        regex = asRegex;
      }
    }, debounceMs);
  }

  onMount(() => {
    void (async () => {
      const [f, s] = await Promise.all([verdict(filterDraft), verdict(searchExpression(searchDraft, regex) ?? '')]);
      filterError = f;
      if (!f) filter = filterDraft.trim();
      searchError = s;
      if (!s) search = searchDraft;
      ready = true;
    })();
    return () => {
      clearTimeout(filterTimer);
      clearTimeout(searchTimer);
    };
  });

  async function load(offset: number): Promise<void> {
    const mine = offset === 0 ? ++asked : asked;
    loading = true;
    if (offset === 0) error = null;
    try {
      const answer = await getTrace({ path, offset, limit: pageSize, where, highlight }, fetchFn);
      if (mine !== asked) return;
      page = answer;
      counts = answer.classCounts ?? null;
      frames = offset === 0 ? answer.frames : [...frames, ...answer.frames];
    } catch (cause) {
      if (mine === asked) error = asApiError(cause);
    } finally {
      if (mine === asked) loading = false;
    }
  }

  // A new trace or new filters: the first page again (and the selected frame's page, when it is further on).
  $effect(() => {
    if (!ready || !path || allOff) return;
    void [where, highlight];
    untrack(() => {
      frames = [];
      page = null;
      void load(0).then(() => (selected !== null ? reach(selected) : undefined));
    });
  });

  // The page address follows the applied state (the typed drafts too, so a reload shows the same text).
  $effect(() => {
    const query = toQuery({ path, filter: filterDraft, mode, search: searchDraft, regex, off, frame: selected });
    if (typeof history !== 'undefined' && location.pathname === '/trace') history.replaceState(null, '', `/trace${query}`);
  });

  /** Loads pages until frame `n` is loaded or every matching frame is (at most 100 pages). */
  async function reach(n: number): Promise<boolean> {
    for (let i = 0; i < 100 && !frames.some((f) => f.n === n); i += 1) {
      if (!page || frames.length >= page.matched) return false;
      const before = frames.length;
      await load(frames.length);
      if (frames.length === before) return false;
    }
    return frames.some((f) => f.n === n);
  }

  async function select(n: number): Promise<void> {
    selected = n;
    if (await reach(n)) {
      await tick();
      document.getElementById(`trace-frame-${n}`)?.scrollIntoView?.({ block: 'nearest' });
    }
  }

  function step(direction: 1 | -1): void {
    if (hitNumbers.length === 0) return;
    const current = selected ?? (direction === 1 ? -Infinity : Infinity);
    const next =
      direction === 1
        ? (hitNumbers.find((n) => n > current) ?? hitNumbers[0])
        : ([...hitNumbers].reverse().find((n) => n < current) ?? hitNumbers[hitNumbers.length - 1]);
    void select(next);
  }

  function open(next: string): void {
    if (next === path) return;
    selected = null;
    kept = null;
    counts = null;
    path = next;
  }

  function toggle(name: string): void {
    off = off.includes(name) ? off.filter((c) => c !== name) : CLASSES.filter((c) => c === name || off.includes(c));
  }

  const startDir = initial.path.includes('/') ? initial.path.slice(0, initial.path.lastIndexOf('/')) : '';
</script>

<h1 class="heading">Trace</h1>

<div class="layout">
  <FilesPanel start={startDir} current={path} onopen={open} {fetchFn} />

  {#if path}
    <header class="trace-head">
      <p class="path mono">{path}</p>
      {#if page}
        <p class="counts" role="status">
          {page.total} frames in the trace · {page.matched} shown{page.matched < page.total ? ' (filtered)' : ''}
        </p>
      {/if}
    </header>

    <FilterPanel
      {counts}
      {off}
      ontoggle={toggle}
      filter={filterDraft}
      {filterError}
      onfilter={typedFilter}
      {mode}
      onmode={(m) => (mode = m)}
      search={searchDraft}
      {regex}
      {searchError}
      onsearch={typedSearch}
      {hitText}
      canStep={hitNumbers.length > 0}
      onstep={step}
    />

    <Panel id="trace-frames" title="Frames" summary={page ? `${frames.length} of ${page.matched} loaded` : ''}>
      {#if allOff}
        <p class="muted state">Every class is switched off.</p>
      {:else if error}
        <div class="error state" role="alert">
          <p class="mono">{error.kind}</p>
          <p>{error.message}</p>
          {#if error.location}<p class="mono">{error.location}</p>{/if}
        </div>
      {:else if !page}
        <p class="muted state" role="status">Loading…</p>
      {:else if page.total === 0}
        <p class="muted state">The trace has no frames.</p>
      {:else if page.matched === 0}
        <p class="muted state">No frames match.</p>
      {:else}
        <FramesTable {frames} {selected} matched={page.matched} {loading} onselect={select} onmore={() => load(frames.length)} />
      {/if}
    </Panel>

    <FrameDock {path} frame={selectedFrame} onfilter={addCondition} {fetchFn} />
  {:else}
    <p class="muted">Open a trace from the Files panel.</p>
  {/if}
</div>

<style>
  .heading {
    margin: 0 0 var(--space-3);
    font-size: 18px;
    font-weight: 600;
  }
  .layout {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .trace-head {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-4);
    align-items: baseline;
  }
  .trace-head p {
    margin: 0;
  }
  .path {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .counts {
    color: var(--muted);
  }
  .state {
    margin: 0;
  }
  .error {
    color: var(--fail);
  }
  .error p {
    margin: 0;
  }
</style>
