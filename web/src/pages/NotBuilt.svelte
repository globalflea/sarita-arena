<!-- Copyright (c) 2026 the Sarita project authors -->
<!-- A page that exists in the navigation but is not built yet, or an unknown address. -->
<script lang="ts">
  import { navigate } from '../lib/router.svelte';

  interface Props {
    title: string;
    known: boolean;
  }

  let { title, known }: Props = $props();
</script>

<h1 class="heading">{title}</h1>
<p class="notice" role="status">
  {#if known}
    Not built yet. This screen comes in a later piece of the web interface.
  {:else}
    There is no page at this address.
  {/if}
</p>
<p><a href="/" onclick={(event) => navigate(event, '/')}>Back to the overview</a></p>

<style>
  .heading {
    margin: 0 0 var(--space-3);
    font-size: 18px;
    font-weight: 600;
  }
  .notice {
    display: inline-block;
    margin: 0 0 var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius);
    background: var(--warn-ground);
    color: var(--warn-text);
  }
</style>
