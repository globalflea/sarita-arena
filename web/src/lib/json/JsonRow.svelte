<!-- Copyright (c) 2026 the Sarita project authors -->
<!--
  One row of the JSON tree. Clicks and keys are handled by the tree: `data-row`, `.chevron` and `.parse` tell it what
  was meant.
-->
<script lang="ts">
  import type { Match, Row } from './tree';
  import { scalarText } from './value';

  interface Props {
    row: Row;
    id: string;
    index: number;
    /** Where the keyboard is. */
    cursor: boolean;
    /** The match the search is at. */
    current: boolean;
    picked: boolean;
    match: Match | undefined;
    canParse: boolean;
  }

  let { row, id, index, cursor, current, picked, match, canParse }: Props = $props();

  const VALUE_CHARS = 300;
  const branch = $derived(row.count > 0 && row.kind !== 'more');

  const text = $derived.by(() => {
    if (row.kind === 'object') return row.open ? '{' : `{ ${row.count} }`;
    if (row.kind === 'array') return row.open ? '[' : `[ ${row.count} ]`;
    if (typeof row.value !== 'string') return scalarText(row.value);
    // Cut before quoting: a string may be megabytes long.
    return JSON.stringify(row.value.slice(0, VALUE_CHARS)) + (row.value.length > VALUE_CHARS ? '…' : '');
  });
</script>

<div
  {id}
  class="row"
  class:cursor
  class:current
  role="treeitem"
  data-row={index}
  aria-level={row.depth + 1}
  aria-posinset={row.position}
  aria-setsize={row.siblings}
  aria-expanded={branch ? row.open : undefined}
  aria-selected={picked}
  style:padding-left="{row.depth * 16}px"
>
  <span class="chevron" aria-hidden="true">{branch ? (row.open ? '▾' : '▸') : ''}</span>
  {#if row.kind === 'more'}
    <span class="more">Show more ({row.count} not shown)</span>
  {:else}
    {#if row.name !== null}
      <span><span class="name" class:index={typeof row.name === 'number'} class:hit={match?.inName}>{row.name}</span>:</span>
    {/if}
    <span class="value {row.kind}" class:hit={match?.inValue}>{text}</span>
    {#if row.parsed || canParse}
      <button type="button" class="parse" tabindex="-1">{row.parsed ? 'show as string' : 'parse as JSON'}</button>
    {/if}
  {/if}
</div>

<style>
  .row {
    display: flex;
    gap: var(--space-1);
    align-items: center;
    height: 28px;
    overflow: hidden;
    white-space: nowrap;
    cursor: pointer;
  }
  .row:hover {
    background: var(--ground);
  }
  .row[aria-selected='true'] {
    background: var(--selected-ground);
  }
  :global(.rows:focus) > .row.cursor {
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .chevron {
    flex: none;
    width: 28px;
    line-height: 28px;
    text-align: center;
    color: var(--muted);
  }
  .name {
    flex: none;
    color: var(--json-name);
    font-weight: 600;
  }
  .index,
  .object,
  .array {
    color: var(--muted);
    font-weight: 400;
  }
  .value {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .string {
    color: var(--json-string);
  }
  .number {
    color: var(--json-number);
  }
  .boolean {
    color: var(--json-boolean);
  }
  .null {
    color: var(--json-null);
    font-style: italic;
  }
  .hit {
    background: var(--hit-ground);
  }
  .current .hit {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .parse {
    flex: none;
    height: 24px;
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    font-family: var(--font-text);
    cursor: pointer;
  }
  .more {
    color: var(--accent);
  }
</style>
