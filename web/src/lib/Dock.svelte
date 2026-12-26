<!-- Copyright (c) 2026 the Sarita project authors -->
<!--
  A panel docked to the bottom of the window, over the page's full width. Its height is set by dragging the top edge
  (or with the arrow keys on it) and remembered; "Maximise" fills the window until Escape or "Restore".
-->
<script lang="ts">
  import type { Snippet } from 'svelte';
  import Panel from './Panel.svelte';
  import { readNumber, writeNumber } from './panelState';

  interface Props {
    /** Unique and stable: the panel's id, and the key its height is remembered under. */
    id: string;
    title: string;
    summary: string;
    children: Snippet;
  }

  let { id, title, summary, children }: Props = $props();

  const MIN_HEIGHT = 160;
  const DEFAULT_HEIGHT = 360;
  const STEP = 24;

  const maxHeight = (): number => Math.max(MIN_HEIGHT, window.innerHeight - 160);
  const clamp = (value: number): number => Math.round(Math.min(maxHeight(), Math.max(MIN_HEIGHT, value)));

  let height = $state(DEFAULT_HEIGHT);
  $effect.pre(() => {
    height = clamp(readNumber(`${id}.height`) ?? DEFAULT_HEIGHT);
  });
  let collapsed = $state(false);
  let maximised = $state(false);
  let dock = $state<HTMLElement | null>(null);
  let maximiseButton = $state<HTMLButtonElement | null>(null);

  function resize(value: number): void {
    height = clamp(value);
    writeNumber(`${id}.height`, height);
  }

  let drag: { y: number; height: number } | null = null;
  function dragStart(event: PointerEvent & { currentTarget: HTMLElement }): void {
    if (event.button !== 0) return;
    drag = { y: event.clientY, height };
    event.currentTarget.setPointerCapture?.(event.pointerId);
  }
  function dragMove(event: PointerEvent): void {
    if (drag) height = clamp(drag.height + drag.y - event.clientY);
  }
  function dragEnd(): void {
    if (drag) resize(height);
    drag = null;
  }
  function resizeKey(event: KeyboardEvent): void {
    const to = { ArrowUp: height + STEP, ArrowDown: height - STEP, Home: MIN_HEIGHT, End: maxHeight() }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    resize(to);
  }

  function setMaximised(on: boolean): void {
    if (on) collapsed = false;
    maximised = on;
    maximiseButton?.focus();
  }
  // Collapsing the panel leaves the full window.
  $effect(() => {
    if (collapsed) maximised = false;
  });

  /** While maximised: Escape restores, and Tab stays inside the dock (the page behind is covered). */
  function windowKey(event: KeyboardEvent): void {
    if (!maximised || event.defaultPrevented) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      setMaximised(false);
    } else if (event.key === 'Tab' && dock) {
      const stops = [...dock.querySelectorAll<HTMLElement>('button, input, summary, [tabindex="0"]')].filter(
        (e) => e.tabIndex >= 0 && !e.matches(':disabled') && e.getClientRects().length > 0,
      );
      const at = stops.indexOf(document.activeElement as HTMLElement);
      const wraps = at < 0 || (event.shiftKey ? at === 0 : at === stops.length - 1);
      if (!wraps || stops.length === 0) return;
      event.preventDefault();
      stops[event.shiftKey ? stops.length - 1 : 0].focus();
    }
  }
</script>

<svelte:window onkeydown={windowKey} onresize={() => (height = clamp(height))} />

{#snippet actions()}
  <button
    type="button"
    class="control"
    aria-pressed={maximised}
    bind:this={maximiseButton}
    onclick={() => setMaximised(!maximised)}>{maximised ? 'Restore' : 'Maximise'}</button
  >
{/snippet}

<div
  class="dock"
  class:maximised
  bind:this={dock}
  role={maximised ? 'dialog' : 'group'}
  aria-modal={maximised ? 'true' : undefined}
  aria-label={title}
>
  {#if !collapsed && !maximised}
    <!-- A window splitter: a focusable separator with a value is interactive (WAI-ARIA), which the check misses. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
    <div
      class="edge"
      role="separator"
      tabindex="0"
      aria-label="Height of {title}"
      aria-orientation="horizontal"
      aria-valuenow={height}
      aria-valuemin={MIN_HEIGHT}
      aria-valuemax={maxHeight()}
      onpointerdown={dragStart}
      onpointermove={dragMove}
      onpointerup={dragEnd}
      onpointercancel={dragEnd}
      onkeydown={resizeKey}
    ></div>
  {/if}
  <Panel {id} {title} {summary} {actions} bind:collapsed>
    <div class="content" style:height={maximised ? null : `${height}px`}>
      {@render children()}
    </div>
  </Panel>
</div>

<style>
  .dock {
    position: sticky;
    bottom: 0;
    z-index: 2;
    box-shadow: 0 -2px 8px rgb(22 24 29 / 12%);
  }
  .dock.maximised {
    position: fixed;
    inset: 0;
    z-index: 10;
    background: var(--surface);
  }
  .edge {
    position: absolute;
    top: -14px;
    right: 0;
    left: 0;
    height: 20px;
    cursor: ns-resize;
    touch-action: none;
  }
  .edge::after {
    position: absolute;
    top: 11px;
    left: 50%;
    width: 48px;
    height: 5px;
    margin-left: -24px;
    border-radius: 3px;
    background: var(--muted);
    content: '';
  }
  .content {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    overflow: auto;
  }
  .maximised .content {
    /* The window less the panel's header, padding and borders. */
    height: calc(100vh - var(--control-height) - 2 * var(--space-3) - 3px);
  }
</style>
