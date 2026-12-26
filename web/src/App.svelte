<!-- Copyright (c) 2026 the Sarita project authors -->
<!--
  The application shell: the top bar (product name, navigation, the served root and mode from /api/v1/info) and the
  current page. The overview and the trace screen are built; Run, Suites and Explore say they are not built yet.
-->
<script lang="ts">
  import { onMount } from 'svelte';
  import { ApiError, type Info, getInfo, modeOf } from './lib/api';
  import { NAV, navigate, router } from './lib/router.svelte';
  import NotBuilt from './pages/NotBuilt.svelte';
  import Overview from './pages/Overview.svelte';
  import Trace from './pages/Trace.svelte';

  let info = $state<Info | null>(null);
  let error = $state<ApiError | null>(null);

  onMount(() => {
    getInfo()
      .then((answer) => {
        info = answer;
      })
      .catch((cause: unknown) => {
        error =
          cause instanceof ApiError
            ? cause
            : new ApiError({ kind: 'client', message: String(cause), location: null }, 0);
      });
  });

  const page = $derived(NAV.find((entry) => entry.path === router.path));
</script>

<header class="topbar">
  <a class="brand" href="/" onclick={(event) => navigate(event, '/')}>Sarita Arena</a>
  <nav aria-label="Main">
    <ul>
      {#each NAV as entry (entry.path)}
        <li>
          <a
            href={entry.path}
            aria-current={router.path === entry.path ? 'page' : undefined}
            onclick={(event) => navigate(event, entry.path)}>{entry.label}</a
          >
        </li>
      {/each}
    </ul>
  </nav>
  <div class="served" aria-live="polite">
    {#if info}
      <span class="root mono" title={info.root}>{info.root}</span>
      <span class="mode">{modeOf(info)}</span>
    {:else if error}
      <span class="mode">not connected</span>
    {/if}
  </div>
</header>

<main class="content" class:wide={router.path === '/trace'}>
  {#if router.path === '/'}
    <Overview {info} {error} />
  {:else if router.path === '/trace'}
    <Trace />
  {:else if page}
    <NotBuilt title={page.label} known={true} />
  {:else}
    <NotBuilt title="Not found" known={false} />
  {/if}
</main>

<style>
  .topbar {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    min-height: var(--topbar-height);
    padding: 0 var(--space-4);
    background: var(--topbar);
    color: var(--topbar-text);
  }
  .topbar a {
    color: var(--topbar-text);
    text-decoration: none;
  }
  .topbar a:focus-visible {
    outline-color: var(--focus-on-dark);
  }
  .brand {
    display: inline-flex;
    align-items: center;
    min-height: var(--control-height);
    font-weight: 600;
  }
  nav ul {
    display: flex;
    gap: var(--space-1);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  nav a {
    display: inline-flex;
    align-items: center;
    min-height: var(--control-height);
    padding: 0 var(--space-3);
    border-bottom: 2px solid transparent;
  }
  nav a:hover {
    border-bottom-color: var(--topbar-muted);
  }
  nav a[aria-current='page'] {
    border-bottom-color: var(--topbar-text);
  }
  .served {
    display: flex;
    gap: var(--space-3);
    align-items: baseline;
    min-width: 0;
    margin-left: auto;
    color: var(--topbar-muted);
    font-size: var(--font-size-small);
  }
  .root {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 40vw;
  }
  .mode {
    white-space: nowrap;
  }
  .content {
    max-width: 1100px;
    padding: var(--space-4);
  }
  /* The trace screen uses the whole window: its table and the frame dock hold long lines. */
  .content.wide {
    max-width: none;
  }
</style>
