<script lang="ts">
  // The puzzle being solved (TRN-01): what to do and how it went, in both styles.
  import { play } from "../../stores/play.svelte";

  const p = $derived(play.puzzle!);
  const side = $derived(p.data.player === "white" ? "White" : "Black");
  const solution = $derived(p.data.steps.slice(1).map((s) => s.san).join(" "));
</script>

<div class="puzzle" aria-live="polite">
  <b>{p.done ? "Solved" : `${side} to move`}</b>
  <p>{p.done ? solution : p.said || "Find the best move."}</p>
  <small>Puzzle {p.data.index + 1} of {p.data.count}, rated {p.data.rating}</small>
  <div class="actions">
    {#if p.done}
      <button class="primary" onclick={() => play.nextPuzzle()}>Next puzzle</button>
    {:else}
      <button class="btn" onclick={() => play.puzzleHint()}>Hint</button>
    {/if}
    <button class="btn" onclick={() => play.allPractice()}>{play.style === "modern" ? "All practice" : "Back to the game"}</button>
  </div>
</div>

<style>
  .puzzle {
    display: grid;
    gap: 7px;
    padding: 11px 14px;
    border-radius: 8px;
    background: var(--felt-soft);
  }

  p {
    margin: 0;
  }

  small {
    color: var(--ink-soft);
    font-size: 13px;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
  }

  .btn {
    border-color: var(--rule);
    background: var(--paper);
  }
</style>
