<!-- Copyright (c) 2026 the Sarita project authors -->
<!--
  A collapsible panel: a header with the title, an optional one-line summary (kept when collapsed) and a chevron
  button at the right (aria-expanded, a real button, so Enter and Space work). The collapsed state is remembered per
  panel id in the browser (lib/panelState.ts). Every screen is built from these.
-->
<script lang="ts">
  import type { Snippet } from 'svelte';
  import { readCollapsed, writeCollapsed } from './panelState';

  interface Props {
    /** Unique and stable: the key the collapsed state is remembered under. */
    id: string;
    title: string;
    summary?: string;
    /** Controls in the header, before the chevron. */
    actions?: Snippet;
    /** Whether the panel is collapsed; read from the browser when the panel is made. */
    collapsed?: boolean;
    children: Snippet;
  }

  let { id, title, summary = '', actions, collapsed = $bindable(false), children }: Props = $props();

  // Read once the id is known (and again if a parent reuses the component for another panel).
  $effect.pre(() => {
    collapsed = readCollapsed(id);
  });

  const bodyId = $derived(`panel-body-${id}`);
  const titleId = $derived(`panel-title-${id}`);

  function toggle(): void {
    collapsed = !collapsed;
    writeCollapsed(id, collapsed);
  }
</script>

<section class="panel" class:collapsed aria-labelledby={titleId}>
  <header class="head">
    <h2 class="title" id={titleId}>{title}</h2>
    {#if summary}
      <p class="summary">{summary}</p>
    {/if}
    {@render actions?.()}
    <button
      type="button"
      class="chevron"
      aria-expanded={!collapsed}
      aria-controls={bodyId}
      aria-label={collapsed ? `Expand ${title}` : `Collapse ${title}`}
      onclick={toggle}
    >
      <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true" focusable="false">
        <path d="M4 6l4 4 4-4" fill="none" stroke="currentColor" stroke-width="1.8" />
      </svg>
    </button>
  </header>
  <div class="body" id={bodyId} hidden={collapsed}>
    {@render children()}
  </div>
</section>

<style>
  .panel {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: var(--control-height);
    padding: 0 0 0 var(--space-3);
  }
  .collapsed .head {
    border-bottom: none;
  }
  .panel:not(.collapsed) .head {
    border-bottom: 1px solid var(--border);
  }
  .title {
    margin: 0;
    font-size: var(--font-size);
    font-weight: 600;
    white-space: nowrap;
  }
  .summary {
    flex: 1;
    margin: 0;
    min-width: 0;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chevron {
    margin-left: auto;
    flex: none;
    width: var(--control-height);
    height: var(--control-height);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    background: none;
    border: none;
    border-radius: var(--radius);
    color: var(--muted);
    cursor: pointer;
  }
  .chevron:hover {
    color: var(--text);
    background: var(--ground);
  }
  .chevron svg {
    transition: transform 120ms ease-out;
  }
  .collapsed .chevron svg {
    transform: rotate(-90deg);
  }
  .body {
    padding: var(--space-3);
  }
  .body[hidden] {
    display: none;
  }
</style>
