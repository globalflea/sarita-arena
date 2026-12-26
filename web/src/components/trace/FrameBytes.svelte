<!-- Copyright (c) 2026 the Sarita project authors -->
<!-- The bytes of a frame's message as a hex dump, in a section that can be closed. -->
<script lang="ts">
  import { copyToClipboard } from '../../lib/clipboard';
  import { hexDump, lengthNote } from '../../lib/json/hex';
  import type { FrameBytes } from '../../lib/trace/evidence';

  interface Props {
    bytes: FrameBytes;
  }

  let { bytes }: Props = $props();

  // What copying came to, for the bytes it was said of.
  let copied = $state.raw<{ hex: string; note: string } | null>(null);
  const note = $derived(copied?.hex === bytes.hex ? copied.note : '');

  async function copy(): Promise<void> {
    const { hex } = bytes;
    copied = { hex, note: await copyToClipboard(hex, 'Hex') };
  }
</script>

<details class="bytes" open>
  <summary>Bytes</summary>
  <div class="bar">
    <span class="length">{lengthNote(bytes.shown.length, bytes.length)}</span>
    <button type="button" class="control" disabled={bytes.hex === ''} onclick={copy}>Copy hex</button>
    <span class="muted" role="status">{note}</span>
  </div>
  {#if bytes.shown.length > 0}
    <!-- The rows can be scrolled with the keyboard, so they take the focus. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <pre class="dump mono" tabindex="0" aria-label="Bytes of the message">{hexDump(bytes.shown)}</pre>
  {/if}
</details>

<style>
  .bytes {
    flex: none;
  }
  summary {
    line-height: var(--control-height);
    cursor: pointer;
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
    margin-bottom: var(--space-2);
  }
  .dump {
    max-height: 240px;
    margin: 0;
    overflow: auto;
    font-size: var(--font-size-small);
    user-select: text;
  }
</style>
