<!-- Copyright (c) 2026 the Sarita project authors -->
<!--
  Search and filter: class chips with counts over the whole trace, the typed filter expression (checked by the
  runner; a mistake is shown with its position) with its mode, and the search box (text or regular expression) with
  previous and next hit. The screen owns the state; this panel shows it and reports changes.
-->
<script lang="ts">
  import type { ApiError } from '../../lib/api';
  import Panel from '../../lib/Panel.svelte';
  import { CLASSES } from '../../lib/trace/expr';
  import type { FilterMode } from '../../lib/trace/state';

  interface Props {
    counts: Record<string, number> | null;
    off: string[];
    ontoggle: (name: string) => void;
    filter: string;
    filterError: ApiError | null;
    onfilter: (text: string) => void;
    mode: FilterMode;
    onmode: (mode: FilterMode) => void;
    search: string;
    regex: boolean;
    searchError: ApiError | null;
    onsearch: (text: string, regex: boolean) => void;
    /** "k of N" for the search and highlight hits, or '' without a highlight. */
    hitText: string;
    canStep: boolean;
    onstep: (direction: 1 | -1) => void;
  }

  let p: Props = $props();

  /** The line of the mistake split around the marked character. */
  const mark = $derived.by(() => {
    const position = p.filterError?.position;
    if (!position) return null;
    const line = p.filter.split('\n')[position.line - 1] ?? '';
    const chars = [...line];
    const at = Math.max(0, position.column - 1);
    return {
      before: chars.slice(0, at).join(''),
      at: chars[at] ?? ' ',
      after: chars.slice(at + 1).join(''),
      line: position.line,
      column: position.column,
    };
  });

  const summary = $derived(
    [
      p.off.length ? `${p.off.length} class${p.off.length === 1 ? '' : 'es'} off` : 'all classes',
      p.filter ? `filter: ${p.filter}` : '',
      p.search ? `search: ${p.search}` : '',
    ]
      .filter(Boolean)
      .join(' · '),
  );
</script>

<Panel id="trace-filter" title="Search and filter" {summary}>
  <div class="chips" role="group" aria-label="Frame classes">
    {#each CLASSES as name (name)}
      <button
        type="button"
        class="chip"
        aria-pressed={!p.off.includes(name)}
        onclick={() => p.ontoggle(name)}
      >
        {name} <span class="count">{p.counts ? (p.counts[name] ?? 0) : '…'}</span>
      </button>
    {/each}
  </div>

  <div class="row">
    <label class="label" for="trace-filter-text">Filter</label>
    <input
      id="trace-filter-text"
      class="field mono"
      type="text"
      spellcheck="false"
      autocomplete="off"
      placeholder="e.g. class = faults or source = Device1"
      value={p.filter}
      aria-invalid={p.filterError ? 'true' : undefined}
      aria-describedby={p.filterError ? 'trace-filter-error' : undefined}
      oninput={(event) => p.onfilter(event.currentTarget.value)}
    />
    <div class="modes" role="radiogroup" aria-label="Filter mode">
      <label class="mode"
        ><input type="radio" name="trace-filter-mode" checked={p.mode === 'highlight'} onchange={() => p.onmode('highlight')} />
        Highlight matches</label
      >
      <label class="mode"
        ><input type="radio" name="trace-filter-mode" checked={p.mode === 'hide'} onchange={() => p.onmode('hide')} /> Hide
        the rest</label
      >
    </div>
  </div>
  {#if p.filterError}
    <div class="problem" id="trace-filter-error" role="alert">
      <p class="message">{p.filterError.message}</p>
      {#if mark}
        <pre class="mono caret">{mark.before}<mark>{mark.at}</mark>{mark.after}</pre>
        <p class="muted position">line {mark.line}, column {mark.column}</p>
      {/if}
    </div>
  {/if}

  <div class="row">
    <label class="label" for="trace-search-text">Search</label>
    <input
      id="trace-search-text"
      class="field mono"
      type="search"
      spellcheck="false"
      autocomplete="off"
      value={p.search}
      aria-invalid={p.searchError ? 'true' : undefined}
      oninput={(event) => p.onsearch(event.currentTarget.value, p.regex)}
    />
    <label class="mode"
      ><input type="checkbox" checked={p.regex} onchange={(event) => p.onsearch(p.search, event.currentTarget.checked)} />
      Regular expression</label
    >
    <button type="button" class="step" disabled={!p.canStep} onclick={() => p.onstep(-1)}>Previous</button>
    <button type="button" class="step" disabled={!p.canStep} onclick={() => p.onstep(1)}>Next</button>
    <span class="hits" aria-live="polite">{p.hitText}</span>
  </div>
  {#if p.searchError}
    <p class="problem message" role="alert">{p.searchError.message}</p>
  {/if}
</Panel>

<style>
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
  }
  .chip {
    min-height: var(--control-height);
    padding: 0 var(--space-3);
    border: 1px solid var(--border);
    border-radius: 22px;
    background: var(--surface);
    color: var(--muted);
    cursor: pointer;
  }
  .chip[aria-pressed='true'] {
    background: var(--selected-ground);
    border-color: var(--accent);
    color: var(--text);
  }
  .count {
    font-family: var(--font-mono);
    font-size: var(--font-size-small);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    margin-bottom: var(--space-2);
  }
  .label {
    min-width: 4em;
    font-weight: 600;
  }
  .field {
    flex: 1 1 320px;
    min-height: var(--control-height);
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    font-size: var(--font-size);
  }
  .field[aria-invalid='true'] {
    border-color: var(--fail);
  }
  .modes {
    display: flex;
    gap: var(--space-3);
  }
  .mode {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    min-height: var(--control-height);
    cursor: pointer;
  }
  .step {
    min-height: var(--control-height);
    padding: 0 var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    cursor: pointer;
  }
  .step:disabled {
    color: var(--muted);
    cursor: default;
  }
  .hits {
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .problem {
    margin: 0 0 var(--space-2);
    color: var(--fail);
  }
  .message {
    margin: 0;
  }
  .caret {
    margin: var(--space-1) 0 0;
    padding: var(--space-1) var(--space-2);
    background: var(--ground);
    color: var(--text);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .caret mark {
    background: var(--fail);
    color: var(--surface);
  }
  .position {
    margin: 0;
  }
</style>
