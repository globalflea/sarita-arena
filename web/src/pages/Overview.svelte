<!-- Copyright (c) 2026 the Sarita project authors -->
<!-- The overview: everything GET /api/v1/info answers, with loading and error states. -->
<script lang="ts">
  import { type ApiError, type Info, modeOf } from '../lib/api';
  import Panel from '../lib/Panel.svelte';

  interface Props {
    info: Info | null;
    error: ApiError | null;
  }

  let { info, error }: Props = $props();
</script>

<h1 class="heading">Overview</h1>

{#if error}
  <div class="error" role="alert">
    <p class="error-kind mono">{error.kind}</p>
    <p class="error-message">{error.message}</p>
    {#if error.location}
      <p class="error-location mono">{error.location}</p>
    {/if}
  </div>
{:else if !info}
  <p class="muted" role="status">Loading…</p>
{:else}
  <div class="panels">
    <Panel id="overview-tool" title="Tool" summary={`${info.name} ${info.version}`}>
      <dl class="facts">
        <dt>Name</dt>
        <dd class="mono">{info.name}</dd>
        <dt>Version</dt>
        <dd class="mono">{info.version}</dd>
        <dt>Interface</dt>
        <dd class="mono">{info.api}</dd>
      </dl>
    </Panel>
    <Panel id="overview-root" title="Root" summary={info.root}>
      <dl class="facts">
        <dt>Folder</dt>
        <dd class="mono">{info.root}</dd>
      </dl>
    </Panel>
    <Panel id="overview-permissions" title="Permissions" summary={modeOf(info)}>
      <dl class="facts">
        <dt>Live runs</dt>
        <dd>{info.permissions.live ? 'allowed' : 'not allowed'}</dd>
        <dt>Editing</dt>
        <dd>{info.permissions.edit ? 'allowed' : 'not allowed'}</dd>
      </dl>
    </Panel>
    <Panel
      id="overview-features"
      title="Features"
      summary={info.features.length === 0 ? 'none' : info.features.join(', ')}
    >
      {#if info.features.length === 0}
        <p class="muted">No optional features are built in.</p>
      {:else}
        <ul class="features">
          {#each info.features as feature (feature)}
            <li class="mono">{feature}</li>
          {/each}
        </ul>
      {/if}
    </Panel>
  </div>
{/if}

<style>
  .heading {
    margin: 0 0 var(--space-3);
    font-size: 18px;
    font-weight: 600;
  }
  .panels {
    display: grid;
    gap: var(--space-3);
  }
  .facts {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-1) var(--space-4);
    margin: 0;
  }
  .facts dt {
    color: var(--muted);
  }
  .facts dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .features {
    margin: 0;
    padding-left: var(--space-4);
  }
  .error {
    padding: var(--space-3);
    border: 1px solid var(--fail);
    border-radius: var(--radius);
    background: var(--surface);
    color: var(--fail);
  }
  .error p {
    margin: 0;
  }
  .error-kind {
    font-weight: 600;
  }
  .error-location {
    color: var(--muted);
  }
</style>
