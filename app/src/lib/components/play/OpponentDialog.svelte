<script lang="ts">
  // Classic's Select opponent (PLAY-05): who to play and how strong, and the game starts.
  import { LEVELS, nearestLevel } from "../../play";
  import { play } from "../../stores/play.svelte";
  import Modal from "../Modal.svelte";
  import OpponentPicker from "./OpponentPicker.svelte";

  let { onClose }: { onClose: () => void } = $props();
  const group = $props.id();
  let opponent = $state(play.opponent);
  let level = $state(nearestLevel(play.elo));
</script>

<Modal title="Select opponent" {onClose} width="560px">
  <OpponentPicker bind:value={opponent} large />
  {#if play.eloRange}
    <fieldset>
      <legend>Playing level</legend>
      {#each LEVELS as l, i (l.name)}
        <label><input type="radio" name={group} value={i} bind:group={level} /> {l.name} <small>{l.elo ?? ""}</small></label>
      {/each}
    </fieldset>
  {/if}
  {#snippet actions()}
    <button onclick={onClose}>Cancel</button>
    <button class="primary" disabled={!play.engine || play.starting} onclick={() => play.beginAgainst(opponent, LEVELS[level].elo)}>Start game</button>
  {/snippet}
</Modal>

<style>
  fieldset {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px 16px;
    margin: 0;
    padding: 8px 12px 10px;
    border: 1px solid var(--line);
    border-radius: 6px;
  }

  legend {
    padding: 0 4px;
  }

  label {
    display: flex;
    align-items: center;
    gap: 7px;
  }

  small {
    color: var(--ink-soft);
  }
</style>
