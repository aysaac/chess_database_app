<script lang="ts">
  // Swatches to pick one from, in groups (UI-01): the board's colours and its
  // background, in Settings and in "Board appearance".
  import { onMount, type Snippet } from "svelte";
  import type { SwatchGroup } from "../boardThemes";

  let {
    label,
    groups,
    value,
    onpick,
    scrolls = false,
    swatch,
  }: {
    label: string;
    groups: SwatchGroup[];
    value: string;
    onpick: (id: string) => void;
    /** In a box of its own that scrolls, for a long list. */
    scrolls?: boolean;
    swatch: Snippet<[string]>;
  } = $props();

  const uid = $props.id();
  let list: HTMLDivElement;

  // A list that scrolls starts at the chosen one.
  onMount(() => {
    if (scrolls) list.querySelector(".option.on")?.scrollIntoView({ block: "nearest" });
  });
</script>

<div class="list" class:scrolls role="radiogroup" aria-label={label} bind:this={list}>
  {#each groups as group, i (i)}
    <div role="group" aria-labelledby={group.label ? `${uid}-${i}` : undefined}>
      {#if group.label}<h4 id="{uid}-{i}">{group.label}</h4>{/if}
      <div class="grid">
        {#each group.swatches as t (t.id)}
          <label class="option" class:on={value === t.id}>
            <input
              type="radio"
              name="{uid}-swatch"
              value={t.id}
              checked={value === t.id}
              onchange={() => onpick(t.id)}
            />
            {@render swatch(t.id)}
            <span>{t.label}</span>
          </label>
        {/each}
      </div>
    </div>
  {/each}
</div>

<style>
  .list.scrolls {
    max-height: 290px;
    overflow-y: auto;
    padding: 2px 8px 8px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }

  h4 {
    margin: 8px 0 4px;
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-soft);
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(78px, 1fr));
    gap: 4px;
  }

  /* Positioned, so focusing the hidden radio scrolls to its own label. */
  .option {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 6px 4px;
    border: 1px solid transparent;
    border-radius: var(--radius);
    text-align: center;
    font-size: 12px;
    line-height: 1.2;
    cursor: pointer;
  }

  .option.on {
    border-color: var(--felt);
    background: var(--felt-soft);
  }

  .option:has(input:focus-visible) {
    outline: 2px solid var(--felt);
    outline-offset: 1px;
  }

  /* The radio itself is the whole label; keep it for keyboard and screen readers. */
  .option input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }

</style>
