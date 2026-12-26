<!-- Copyright (c) 2026 the Sarita project authors -->
<!--
  The frames table: number, time, source, type, class and a one-line body preview. One tab stop (a grid): click a row
  or move with the up and down arrow keys; the selected row is marked (aria-selected), hit rows are tinted. Frames
  come in pages; "Load more" at the end asks for the next one.
-->
<script lang="ts">
  import { type TraceFrame, preview, timeText } from '../../lib/trace/api';

  interface Props {
    frames: TraceFrame[];
    selected: number | null;
    matched: number;
    loading: boolean;
    onselect: (n: number) => void;
    onmore: () => void;
  }

  let { frames, selected, matched, loading, onselect, onmore }: Props = $props();

  const PREVIEW_CHARS = 240;
  const rowId = (n: number): string => `trace-frame-${n}`;
  const activeId = $derived(selected !== null && frames.some((f) => f.n === selected) ? rowId(selected) : undefined);

  function rowOf(target: EventTarget | null): number | null {
    const row = target instanceof Element ? target.closest('tr[data-n]') : null;
    const n = Number(row?.getAttribute('data-n'));
    return row && Number.isFinite(n) ? n : null;
  }

  function click(event: MouseEvent): void {
    const n = rowOf(event.target);
    if (n !== null) onselect(n);
  }

  function key(event: KeyboardEvent): void {
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    event.preventDefault();
    if (frames.length === 0) return;
    const at = frames.findIndex((f) => f.n === selected);
    const next = at < 0 ? 0 : Math.min(frames.length - 1, Math.max(0, at + (event.key === 'ArrowDown' ? 1 : -1)));
    onselect(frames[next].n);
  }
</script>

<div class="scroll">
  <table
    class="frames"
    role="grid"
    tabindex="0"
    aria-label="Frames"
    aria-rowcount={matched + 1}
    aria-activedescendant={activeId}
    onclick={click}
    onkeydown={key}
  >
    <colgroup>
      <col class="c-n" />
      <col class="c-time" />
      <col class="c-source" />
      <col class="c-type" />
      <col class="c-class" />
      <col />
    </colgroup>
    <thead>
      <tr>
        <th scope="col">#</th>
        <th scope="col">Time (s)</th>
        <th scope="col">Source</th>
        <th scope="col">Type</th>
        <th scope="col">Class</th>
        <th scope="col">Body</th>
      </tr>
    </thead>
    <tbody>
      {#each frames as frame (frame.n)}
        <tr
          id={rowId(frame.n)}
          data-n={frame.n}
          class:hit={frame.hit === true}
          aria-selected={frame.n === selected}
        >
          <td class="num">{frame.n}</td>
          <td class="num">{timeText(frame)}</td>
          <td title={frame.sourceNode}>{frame.sourceNode}</td>
          <td title={frame.eventType}>{frame.eventType}</td>
          <td>{frame.class}</td>
          <td class="body">{preview(frame.payload).slice(0, PREVIEW_CHARS)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>
<div class="more">
  <span class="muted" role="status"
    >{frames.length < matched ? `${frames.length} of ${matched} frames loaded` : `all ${matched} frames loaded`}</span
  >
  {#if frames.length < matched}
    <button type="button" class="load" disabled={loading} onclick={onmore}>{loading ? 'Loading…' : 'Load more'}</button>
  {/if}
</div>

<style>
  .scroll {
    max-height: 60vh;
    overflow: auto;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .frames {
    width: 100%;
    table-layout: fixed;
    border-collapse: collapse;
    font-family: var(--font-mono);
    font-size: var(--font-size-small);
  }
  .frames:focus-visible {
    outline-offset: -2px;
  }
  .c-n {
    width: 6ch;
  }
  .c-time {
    width: 11ch;
  }
  .c-source,
  .c-type {
    width: 18ch;
  }
  .c-class {
    width: 10ch;
  }
  th {
    position: sticky;
    top: 0;
    background: var(--ground);
    text-align: left;
    font-family: var(--font-text);
    font-weight: 600;
  }
  th,
  td {
    padding: 3px var(--space-2);
    border-bottom: 1px solid var(--border);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  tbody tr {
    cursor: pointer;
  }
  tbody tr:hover {
    background: var(--ground);
  }
  tr.hit {
    background: var(--hit-ground);
  }
  tr[aria-selected='true'] {
    background: var(--selected-ground);
    box-shadow: inset 3px 0 0 var(--accent);
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .more {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-top: var(--space-2);
  }
  .load {
    min-height: var(--control-height);
    padding: 0 var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    cursor: pointer;
  }
</style>
