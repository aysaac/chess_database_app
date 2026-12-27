<script lang="ts">
  // The interface's colours (UI-09): each swatch is a small window, its left
  // half as in the light theme and its right half as in the dark one. A
  // change applies at once, in every window.
  import { APP_COLORS } from "../appColors";
  import { appearance } from "../stores/appearance.svelte";
  import SwatchPicker from "./SwatchPicker.svelte";
</script>

<SwatchPicker
  label="App colours"
  groups={[{ swatches: APP_COLORS }]}
  value={appearance.colors}
  onpick={(id) => (appearance.colors = id)}
>
  {#snippet swatch(id)}
    <span class="swatch" data-app-colors={id} aria-hidden="true">
      <span class="half light"><i></i><b></b></span>
      <span class="half dark"><i></i><b></b></span>
    </span>
  {/snippet}
</SwatchPicker>

<style>
  .swatch {
    display: flex;
    width: 64px;
    height: 40px;
    border-radius: 3px;
    overflow: hidden;
    box-shadow: 0 0 0 1px var(--rule);
  }

  .half {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  /* The window's bar, a selected row and a button. */
  .half::before {
    content: "";
    height: 10px;
  }

  .half i,
  .half b {
    height: 6px;
    margin: 0 5px;
    border-radius: 2px;
  }

  .half b {
    width: 14px;
  }

  .light {
    background: var(--paper-light);
  }
  .light::before {
    background: var(--panel-light);
  }
  .light i {
    background: var(--felt-soft-light);
  }
  .light b {
    background: var(--felt-light);
  }

  .dark {
    background: var(--paper-dark);
  }
  .dark::before {
    background: var(--panel-dark);
  }
  .dark i {
    background: var(--felt-soft-dark);
  }
  .dark b {
    background: var(--felt-dark);
  }
</style>
