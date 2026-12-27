<script lang="ts">
  // What's around the board (UI-01). A change applies at once, in every window.
  import { BOARD_BACKGROUNDS } from "../boardThemes";
  import { board } from "../stores/board.svelte";
  import SwatchPicker from "./SwatchPicker.svelte";
</script>

<SwatchPicker
  label="Board background"
  groups={[{ swatches: BOARD_BACKGROUNDS }]}
  value={board.background}
  onpick={(id) => (board.background = id)}
>
  {#snippet swatch(id)}
    <span class="swatch board-background" data-board-background={id} aria-hidden="true"></span>
  {/snippet}
</SwatchPicker>

<style>
  .swatch {
    width: 56px;
    height: 36px;
    border-radius: 3px;
    box-shadow: 0 0 0 1px var(--rule);
  }
</style>
