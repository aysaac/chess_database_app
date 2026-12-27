<script lang="ts">
  // The board colours (UI-01), in Settings and in "Board appearance". A
  // change applies at once, in every window.
  import { onMount } from "svelte";
  import { BOARD_THEME_GROUPS } from "../boardThemes";
  import { board } from "../stores/board.svelte";

  const uid = $props.id();
  let list: HTMLDivElement;

  // The list scrolls: start at the chosen theme.
  onMount(() => list.querySelector(".board-theme.on")?.scrollIntoView({ block: "nearest" }));
</script>

<div class="list" role="radiogroup" aria-label="Board colours" bind:this={list}>
  {#each BOARD_THEME_GROUPS as group, i (group.label)}
    <div role="group" aria-labelledby="{uid}-{i}">
      <h4 id="{uid}-{i}">{group.label}</h4>
      <div class="grid">
        {#each group.themes as t (t.id)}
          <label class="board-theme" class:on={board.theme === t.id}>
            <input
              type="radio"
              name="{uid}-board-theme"
              value={t.id}
              checked={board.theme === t.id}
              onchange={() => (board.theme = t.id)}
            />
            <span class="swatch" data-board-theme={t.id} aria-hidden="true"></span>
            <span>{t.label}</span>
          </label>
        {/each}
      </div>
    </div>
  {/each}
</div>

<style>
  .list {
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
  .board-theme {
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

  .board-theme.on {
    border-color: var(--felt);
    background: var(--felt-soft);
  }

  .board-theme:has(input:focus-visible) {
    outline: 2px solid var(--felt);
    outline-offset: 1px;
  }

  /* The radio itself is the whole label; keep it for keyboard and screen readers. */
  .board-theme input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }

  .swatch {
    width: 48px;
    height: 48px;
    border-radius: 3px;
    background-color: var(--board-light);
    background-image: conic-gradient(
      var(--board-dark) 0 90deg,
      var(--board-light) 0 180deg,
      var(--board-dark) 0 270deg,
      var(--board-light) 0
    );
    background-size: 50% 50%;
    box-shadow: 0 0 0 1px var(--rule);
  }
</style>
