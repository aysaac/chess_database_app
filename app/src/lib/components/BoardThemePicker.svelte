<script lang="ts">
  // The board colours (UI-01). A change applies at once, in every window.
  import { BOARD_THEME_GROUPS } from "../boardThemes";
  import { board } from "../stores/board.svelte";
  import SwatchPicker from "./SwatchPicker.svelte";
</script>

<SwatchPicker
  label="Board colours"
  groups={BOARD_THEME_GROUPS}
  value={board.theme}
  onpick={(id) => (board.theme = id)}
  scrolls
>
  {#snippet swatch(id)}
    <span class="swatch" data-board-theme={id} aria-hidden="true"></span>
  {/snippet}
</SwatchPicker>

<style>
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
