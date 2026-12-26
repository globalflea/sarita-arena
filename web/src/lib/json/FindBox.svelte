<!-- Copyright (c) 2026 the Sarita project authors -->
<!-- The find controls of the JSON tree: the text, the regular expression switch, previous and next, "k of N". -->
<script lang="ts">
  import { MAX_MATCHES } from './tree';

  interface Props {
    query: string;
    regex: boolean;
    /** What is wrong with the regular expression, or ''. */
    problem: string;
    /** The match shown, from 0. */
    current: number;
    count: number;
    onfind: (text: string, regex: boolean) => void;
    onstep: (by: 1 | -1) => void;
  }

  let { query, regex, problem, current, count, onfind, onstep }: Props = $props();
</script>

<input
  type="text"
  class="find mono"
  aria-label="Find in the body"
  placeholder="Find in the body"
  spellcheck="false"
  autocomplete="off"
  value={query}
  aria-invalid={problem ? 'true' : undefined}
  oninput={(event) => onfind(event.currentTarget.value, regex)}
  onkeydown={(event) => {
    if (event.key === 'Enter') onstep(event.shiftKey ? -1 : 1);
  }}
/>
<label class="regex"
  ><input type="checkbox" checked={regex} onchange={(event) => onfind(query, event.currentTarget.checked)} /> Regex</label
>
<button type="button" class="control" aria-label="Previous match" disabled={!count} onclick={() => onstep(-1)}>↑</button>
<button type="button" class="control" aria-label="Next match" disabled={!count} onclick={() => onstep(1)}>↓</button>
<span class="found" class:problem role="status">
  {#if problem}{problem}{:else if query}{count ? current + 1 : 0} of {count}{count === MAX_MATCHES ? '+' : ''}{/if}
</span>

<style>
  .find {
    flex: 0 1 28ch;
    min-width: 12ch;
    min-height: var(--control-height);
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .regex {
    display: inline-flex;
    gap: var(--space-1);
    align-items: center;
    min-height: var(--control-height);
  }
  .problem {
    color: var(--fail);
  }
</style>
