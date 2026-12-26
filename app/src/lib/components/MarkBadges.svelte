<script lang="ts">
  // A game's marks (DB-11): its colour and its flags' icons for the game
  // list, their names in the tooltip, or with `names` each one by its name.
  import type { MarkDto } from "../bindings/MarkDto";
  import { markInfos } from "../marks";
  import Icon from "./Icon.svelte";

  let { marks, names = false }: { marks: MarkDto[]; names?: boolean } = $props();

  const all = $derived(markInfos(marks));
  const title = $derived(all.map((m) => m.name).join(", "));
</script>

{#if all.length}
  <span class="marks" class:names role="img" aria-label="Marks: {title}" title={names ? undefined : title}>
    {#each all as m (m.id)}
      <span class="mark" data-mark={m.id}>
        {#if m.color}<span class="swatch" style:background="var(--mark-{m.id})"></span>{/if}
        {#if m.icon}<Icon name={m.icon} size={13} />{/if}
        {#if names}{m.name}{/if}
      </span>
    {/each}
  </span>
{/if}

<style>
  .marks {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    vertical-align: middle;
    color: var(--ink-soft);
  }

  .names {
    flex-wrap: wrap;
    gap: 4px;
  }

  .mark {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }

  .names .mark {
    padding: 1px 8px;
    border: 1px solid var(--rule);
    border-radius: 10px;
    font-size: 12px;
    line-height: 1.4;
  }

  .swatch {
    width: 11px;
    height: 11px;
    border-radius: 3px;
  }
</style>
