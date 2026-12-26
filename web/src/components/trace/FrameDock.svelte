<!-- Copyright (c) 2026 the Sarita project authors -->
<!--
  The frame detail dock: the selected frame's body as a JSON tree, "Filter on this" for a picked value, and the bytes
  of a binary body or of a described message, with where it came from. A page carries only the start of a large body: "Load all" fetches the frame whole.
-->
<script lang="ts">
  import { type ApiError, type Fetch, asApiError } from '../../lib/api';
  import Dock from '../../lib/Dock.svelte';
  import JsonTree from '../../lib/json/JsonTree.svelte';
  import { hexDump } from '../../lib/json/hex';
  import { binaryBytes, parseJson, sizeText } from '../../lib/json/value';
  import { type TraceFrame, getFrame, timeText } from '../../lib/trace/api';
  import { bytesOf } from '../../lib/trace/evidence';
  import { type PickedValue, pickedCondition } from '../../lib/trace/expr';
  import FrameBytes from './FrameBytes.svelte';
  import FrameFacts from './FrameFacts.svelte';

  interface Props {
    path: string;
    frame: TraceFrame | null;
    /** Adds a condition to the typed filter and applies it. */
    onfilter: (condition: string) => void;
    fetchFn?: Fetch;
  }

  let { path, frame, onfilter, fetchFn = fetch }: Props = $props();

  const HEX_BYTES = 256;
  const SHOWN = ['n', 'class', 'sourceNode', 'eventType', 'payload', 'timestamp', 'hit', 'truncated', 'payloadSize'];

  // The whole payload of a truncated frame, once loaded, and the state of loading it, for the frame `key` names.
  const key = $derived(frame ? `${frame.n} ${path}` : '');
  let whole = $state.raw<{ key: string; payload: string } | null>(null);
  let failed = $state.raw<{ key: string; error: ApiError } | null>(null);
  let loadingKey = $state('');

  const loaded = $derived(whole !== null && whole.key === key);
  const partial = $derived(frame?.truncated === true && !loaded);
  const payload = $derived(whole && loaded ? whole.payload : (frame?.payload ?? ''));
  const bytes = $derived(new TextEncoder().encode(payload));
  const size = $derived(frame?.payloadSize ?? bytes.length);
  const json = $derived(partial ? undefined : parseJson(payload));

  let picked = $state.raw<PickedValue | null>(null);
  let added = $state('');
  const built = $derived(picked ? pickedCondition(picked) : null);
  const binary = $derived((picked && binaryBytes(picked.value)) ?? binaryBytes(json));

  const messageBytes = $derived(frame && bytesOf(frame.eventType, json));

  const others = $derived(
    frame
      ? Object.keys(frame)
          .filter((name) => !SHOWN.includes(name))
          .sort()
      : [],
  );
  const summary = $derived(
    frame
      ? `#${frame.n} ${frame.eventType} · ${frame.sourceNode} · ${timeText(frame)} s · ${frame.class} · ${sizeText(size)}`
      : 'none selected',
  );

  async function loadAll(): Promise<void> {
    if (!frame) return;
    const mine = key;
    loadingKey = mine;
    failed = null;
    try {
      const answer = await getFrame(path, frame.n, fetchFn);
      if (mine === key) whole = { key: mine, payload: answer.payload };
    } catch (cause) {
      if (mine === key) failed = { key: mine, error: asApiError(cause) };
    } finally {
      if (loadingKey === mine) loadingKey = '';
    }
  }

  function addFilter(): void {
    if (!built || !('condition' in built)) return;
    onfilter(built.condition);
    added = `Added to the filter: ${built.condition}`;
  }
</script>

{#snippet pickActions()}
  <button type="button" class="control" disabled={!built || 'reason' in built} onclick={addFilter}>Filter on this</button>
  <span class="muted note" role="status">{built && 'reason' in built ? built.reason : added}</span>
{/snippet}

<Dock id="trace-detail" title="Frame" {summary}>
  {#if !frame}
    <p class="muted line">Select a frame in the table.</p>
  {:else}
    {#if partial}
      <div class="notice">
        <span>Showing the first {sizeText(bytes.length)} of {sizeText(size)}.</span>
        <button type="button" class="control" disabled={loadingKey === key} onclick={loadAll}
          >{loadingKey === key ? 'Loading…' : 'Load all'}</button
        >
        {#if failed && failed.key === key}
          <span class="problem" role="alert">{failed.error.kind}: {failed.error.message}</span>
        {/if}
      </div>
    {/if}
    <FrameFacts eventType={frame.eventType} payload={json} />
    {#if json !== undefined}
      <JsonTree
        value={json}
        label="Body of frame {frame.n}"
        actions={pickActions}
        onpick={(pick) => {
          picked = pick;
          added = '';
        }}
      />
    {:else if payload === ''}
      <p class="muted line">The body is empty.</p>
    {:else}
      {#if !partial}<p class="muted line">Not JSON: {sizeText(size)} of text.</p>{/if}
      <pre class="text mono">{payload}</pre>
    {/if}
    {#if json !== undefined && binary}
      <p class="line">Binary, {sizeText(binary.length)}{binary.length > HEX_BYTES ? `; the first ${HEX_BYTES} bytes` : ''}:</p>
      <pre class="hex mono">{hexDump(binary, HEX_BYTES)}</pre>
    {/if}
    {#if messageBytes}<FrameBytes bytes={messageBytes} />{/if}
    <details class="fields">
      <summary>More fields</summary>
      <dl>
        {#each others as name (name)}
          <dt>{name}</dt>
          <dd class="mono">{typeof frame[name] === 'string' ? frame[name] : JSON.stringify(frame[name])}</dd>
        {/each}
      </dl>
      {#if json === undefined && payload !== ''}
        <p class="line">The body's first bytes:</p>
        <pre class="hex mono">{hexDump(bytes, HEX_BYTES)}</pre>
      {/if}
    </details>
  {/if}
</Dock>

<style>
  .notice {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-3);
    align-items: center;
    padding: 0 0 0 var(--space-3);
    border-radius: var(--radius);
    background: var(--warn-ground);
    color: var(--warn-text);
  }
  .problem {
    color: var(--fail);
  }
  .line {
    flex: none;
    margin: 0;
  }
  .note {
    overflow-wrap: anywhere;
  }
  .text {
    flex: 1;
    min-height: 100px;
    margin: 0;
    overflow: auto;
    padding: var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    font-size: var(--font-size-small);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .hex {
    flex: none;
    max-height: 160px;
    margin: 0;
    overflow: auto;
    font-size: var(--font-size-small);
  }
  .fields {
    flex: none;
  }
  .fields summary {
    line-height: var(--control-height);
    cursor: pointer;
  }
  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-1) var(--space-4);
    margin: 0;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
</style>
