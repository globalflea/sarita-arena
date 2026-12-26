<!-- Copyright (c) 2026 the Sarita project authors -->
<!-- Where a frame's message came from, and the decoder's notes on it: short lines above the body, when it has them. -->
<script lang="ts">
  import { notesOf, originText } from '../../lib/trace/evidence';

  interface Props {
    eventType: string;
    /** The payload as JSON. */
    payload: unknown;
  }

  let { eventType, payload }: Props = $props();

  const origin = $derived(originText(eventType, payload));
  const notes = $derived(notesOf(eventType, payload));
</script>

{#if origin}
  <p class="origin"><span class="muted">Origin:</span> <span class="mono">{origin}</span></p>
{/if}
{#if notes}
  <details class="notes">
    <summary>Notes: {notes.count}</summary>
    <ul class="mono">
      {#each notes.lines as line, i (i)}
        <li>{line}</li>
      {/each}
    </ul>
  </details>
{/if}

<style>
  .origin,
  .notes {
    flex: none;
    margin: 0;
    overflow-wrap: anywhere;
  }
  summary {
    line-height: var(--control-height);
    cursor: pointer;
  }
  ul {
    margin: 0;
    padding-left: var(--space-4);
    font-size: var(--font-size-small);
  }
</style>
