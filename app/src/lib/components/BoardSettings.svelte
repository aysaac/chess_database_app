<script lang="ts">
  import { board } from "../stores/board.svelte";
  import BoardBackgroundPicker from "./BoardBackgroundPicker.svelte";
  import BoardThemePicker from "./BoardThemePicker.svelte";
  import Modal from "./Modal.svelte";

  /** Board colours, background and display options (UI-01); changes apply at once. */
  let { onClose }: { onClose: () => void } = $props();
</script>

<Modal title="Board appearance" {onClose} width="520px">
  <h3>Colours</h3>
  <BoardThemePicker />
  <h3>Background</h3>
  <div class="background"><BoardBackgroundPicker /></div>
  <label class="check"><input type="checkbox" bind:checked={board.coordinates} /> Show coordinates</label>
  <label class="check"
    ><input type="checkbox" bind:checked={board.legalMoves} /> Show where the picked-up piece can move</label
  >
  <label class="check"><input type="checkbox" bind:checked={board.lastMove} /> Highlight the last move</label>
  {#snippet actions()}
    <button class="primary" onclick={onClose}>Done</button>
  {/snippet}
</Modal>

<style>
  h3 {
    margin: 0 0 8px;
    font-size: 13px;
    font-weight: 600;
    color: var(--ink-soft);
  }

  h3:not(:first-child) {
    margin-top: 14px;
  }

  .background {
    margin-bottom: 14px;
  }

  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 3px 0;
  }
</style>
