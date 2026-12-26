<!-- Copyright (c) 2026 the Sarita project authors -->
<!--
  The Files panel of the trace screen: one folder of the served root at a time (GET /api/v1/files). Folders open in
  place, trace files open in the screen; other kinds are listed but inert.
-->
<script lang="ts">
  import { type ApiError, type Fetch, asApiError } from '../../lib/api';
  import Panel from '../../lib/Panel.svelte';
  import { type FileEntry, getFolder } from '../../lib/trace/api';

  interface Props {
    /** The folder shown first. */
    start: string;
    /** The open trace, marked in the list. */
    current: string;
    onopen: (path: string) => void;
    fetchFn?: Fetch;
  }

  let { start, current, onopen, fetchFn = fetch }: Props = $props();

  let dir = $state('');
  let entries = $state<FileEntry[]>([]);
  let truncated = $state(false);
  let loading = $state(true);
  let error = $state<ApiError | null>(null);
  let asked = 0;

  async function show(folder: string): Promise<void> {
    const mine = ++asked;
    loading = true;
    error = null;
    try {
      const answer = await getFolder(folder, fetchFn);
      if (mine !== asked) return;
      dir = answer.dir;
      entries = answer.entries;
      truncated = answer.truncated;
    } catch (cause) {
      if (mine === asked) error = asApiError(cause);
    } finally {
      if (mine === asked) loading = false;
    }
  }

  $effect.pre(() => {
    void show(start);
  });

  const parent = $derived(dir.includes('/') ? dir.slice(0, dir.lastIndexOf('/')) : '');
  const summary = $derived(current || (dir ? `/${dir}` : '/'));
</script>

<Panel id="trace-files" title="Files" {summary}>
  <p class="where mono">/{dir}</p>
  {#if error}
    <p class="error" role="alert"><span class="mono">{error.kind}</span> {error.message}</p>
  {:else if loading && entries.length === 0}
    <p class="muted" role="status">Loading…</p>
  {/if}
  <ul class="entries">
    {#if dir !== ''}
      <li><button type="button" class="entry" onclick={() => show(parent)}>.. (up)</button></li>
    {/if}
    {#each entries as entry (entry.path)}
      <li>
        {#if entry.kind === 'folder'}
          <button type="button" class="entry" onclick={() => show(entry.path)}>
            <span class="mono">{entry.name}/</span>
          </button>
        {:else if entry.kind === 'trace'}
          <button
            type="button"
            class="entry trace"
            aria-current={entry.path === current ? 'true' : undefined}
            onclick={() => onopen(entry.path)}
          >
            <span class="mono">{entry.name}</span><span class="kind">trace</span>
          </button>
        {:else}
          <span class="entry inert"><span class="mono">{entry.name}</span><span class="kind">{entry.kind}</span></span>
        {/if}
      </li>
    {/each}
  </ul>
  {#if !loading && !error && entries.length === 0}
    <p class="muted">This folder is empty.</p>
  {/if}
  {#if truncated}
    <p class="muted">Only the first entries are listed.</p>
  {/if}
</Panel>

<style>
  .where {
    margin: 0 0 var(--space-2);
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .entries {
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: 320px;
    overflow: auto;
  }
  .entry {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    width: 100%;
    min-height: var(--control-height);
    padding: 0 var(--space-2);
    background: none;
    border: none;
    border-radius: var(--radius);
    text-align: left;
    cursor: pointer;
  }
  button.entry:hover {
    background: var(--ground);
  }
  .entry.trace {
    color: var(--accent);
  }
  .entry[aria-current='true'] {
    background: var(--selected-ground);
  }
  .entry.inert {
    color: var(--muted);
    cursor: default;
  }
  .kind {
    margin-left: auto;
    color: var(--muted);
    font-size: var(--font-size-small);
  }
  .error {
    color: var(--fail);
  }
</style>
