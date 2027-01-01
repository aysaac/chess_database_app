<script lang="ts">
  // Where a new game starts: moves on the board, an opening from the tree,
  // or pieces set up by hand.
  import type { PlayLineDto } from "../../bindings/PlayLineDto";
  import { api } from "../../api";
  import { lineText, turnOf } from "../../play";
  import { play } from "../../stores/play.svelte";
  import OpeningPicker from "./OpeningPicker.svelte";
  import StartBoard from "./StartBoard.svelte";

  let { tree = false, board = false }: { /** The tree is always open. */ tree?: boolean; /** With a board of its own. */ board?: boolean } = $props();

  let open = $state(false);
  /** What's known about the start; null until it's looked up. */
  let line = $state.raw<PlayLineDto | null>(null);
  $effect(() => {
    const start = play.start;
    let gone = false;
    line = null;
    if (start) api.playLine(start.fen, start.moves).then((l) => !gone && (line = l), () => {});
    return () => (gone = true);
  });
  const moves = $derived(play.start?.moves.length ?? 0);
</script>

<section>
  <h3>Start position</h3>
  {#if board}<StartBoard />{/if}
  {#if play.start}
    <p class="where">
      <b>{play.start.title || (line?.opening ? `${line.opening.eco} ${line.opening.name}` : play.start.fen ? "Set-up position" : "Your position")}</b>
      {#if line?.moves.length}<span class="line">{lineText(line.moves)}</span>{/if}
      <span class="soft">{turnOf(play.start.position) === "black" ? "Black" : "White"} to move</span>
    </p>
  {:else}
    <p class="soft">Move the pieces of both sides to start from another position{tree ? ", or choose an opening" : ""}.</p>
  {/if}
  <div class="chips">
    <button disabled={!moves} onclick={() => play.stepBack()}>Undo move</button>
    <button disabled={!play.start} onclick={() => play.resetStart()}>Reset</button>
    {#if !tree}<button aria-pressed={open} aria-expanded={open} onclick={() => (open = !open)}>Openings</button>{/if}
    <button onclick={() => play.openOver("position")}>Set up pieces…</button>
  </div>
  {#if tree || open}<OpeningPicker />{/if}
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }

  h3,
  p {
    margin: 0;
  }

  h3 {
    font-size: 14px;
    font-weight: 600;
  }

  .where {
    display: grid;
    gap: 2px;
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--felt-soft);
    overflow-wrap: anywhere;
  }

  .line {
    max-height: 4.5em;
    overflow-y: auto;
  }

  .soft {
    color: var(--ink-soft);
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .chips button {
    flex: 1 1 auto;
    padding: 6px 8px;
    background: var(--panel);
  }

  .chips button:hover:not(:disabled) {
    background: var(--felt-soft);
  }

  [aria-pressed="true"] {
    border-color: var(--felt);
    background: var(--felt-soft);
    font-weight: 600;
  }
</style>
