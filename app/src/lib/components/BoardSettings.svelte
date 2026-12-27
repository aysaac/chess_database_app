<script lang="ts">
  import { board } from "../stores/board.svelte";
  import BoardThemePicker from "./BoardThemePicker.svelte";
  import Modal from "./Modal.svelte";

  /** Board colours and display options (UI-01); changes apply at once. */
  let { onClose }: { onClose: () => void } = $props();
</script>

<Modal title="Board appearance" {onClose} width="520px">
  <div class="colours"><BoardThemePicker /></div>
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
  .colours {
    margin-bottom: 14px;
  }

  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 3px 0;
  }
</style>
