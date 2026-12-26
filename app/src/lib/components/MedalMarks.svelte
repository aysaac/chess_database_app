<script lang="ts">
  // A game's medals (GAME-11): short marks for the game list, their names
  // in the tooltip, or with `names` each one by its name.
  import type { MedalDto } from "../bindings/MedalDto";
  import { medalInfos, medalMarks } from "../medals";

  let { medals, names = false }: { medals: MedalDto[]; names?: boolean } = $props();

  const all = $derived(medalInfos(medals));
  const marks = $derived(names ? { shown: all, more: 0 } : medalMarks(medals));
  const title = $derived(all.map((m) => m.name).join(", "));
</script>

{#if all.length}
  <span class="medals" class:names role="img" aria-label="Medals: {title}" title={names ? undefined : title}>
    {#each marks.shown as m (m.id)}
      <span class="medal" class:blunder={m.blunder}>{names ? m.name : m.short}</span>
    {/each}
    {#if marks.more}<span class="more">+{marks.more}</span>{/if}
  </span>
{/if}

<style>
  .medals {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    vertical-align: middle;
  }

  .names {
    flex-wrap: wrap;
    gap: 4px;
  }

  .medal {
    padding: 0 2px;
    border-radius: 3px;
    background: var(--brass-soft);
    color: var(--brass);
    font-size: 10px;
    font-weight: 600;
    line-height: 15px;
  }

  .names .medal {
    padding: 1px 7px;
    border-radius: 10px;
    font-size: 12px;
    line-height: 1.4;
  }

  .blunder {
    background: color-mix(in srgb, var(--danger) 16%, transparent);
    color: var(--danger);
  }

  .more {
    font-size: 10px;
    color: var(--ink-soft);
  }
</style>
