<script lang="ts">
  // What was calculated during the game (TRN-08), and what it was worth.
  import type { PlayCalculationDto } from "../../bindings/PlayCalculationDto";
  import { play } from "../../stores/play.svelte";
  import CalcLines from "./CalcLines.svelte";

  const g = $derived(play.game!);
  const kept = $derived(g.calculations.filter((c) => !c.open));
  /** The one shown: the last, unless another is chosen. */
  let chosen = $state<number | null>(null);
  const shown = $derived(chosen === -1 ? null : (kept.find((c) => c.id === chosen) ?? kept.at(-1))?.id);
  function where(c: PlayCalculationDto) {
    const ply = c.ply + (g.whiteFirst ? 0 : 1);
    return `Move ${g.firstNumber + Math.floor(ply / 2)}, ${ply % 2 ? "Black" : "White"}`;
  }
  /** Opens its lines, with the board at their position, or folds them. */
  function toggle(c: PlayCalculationDto) {
    const opening = shown !== c.id;
    chosen = opening ? c.id : -1;
    if (opening) play.goTo(c.ply);
  }
  const live = $derived(!g.outcome && play.mode === "play");
</script>

{#if kept.length}
  <section class="results" aria-label="Calculations">
    <h3>Calculations</h3>
    {#each kept as c (c.id)}
      <button class="row" aria-expanded={shown === c.id} onclick={() => toggle(c)}>
        <span>{where(c)}</span>
        <b>{c.scored ? `${c.points} of ${c.most} points` : c.scoring ? "Scoring…" : c.minimized ? "Minimized" : "Not scored yet"}</b>
      </button>
      {#if shown === c.id}
        <div class="body">
          <CalcLines calc={c} />
          {#if c.scored}
            <p>
              {#if c.illegal}{c.illegal} illegal move{c.illegal > 1 ? "s" : ""}. {:else}Every move is legal. {/if}
              {#if c.missed.length}You didn’t look at {c.missed.join(", ")}. {/if}
              {#if c.peeks}You looked at the position {c.peeks === 1 ? "once" : `${c.peeks} times`}.{/if}
            </p>
          {:else if c.error}
            <p role="alert">It couldn’t be scored: {c.error}</p>
          {:else if live && !c.scoring && !c.minimized}
            <p>It’s scored when the game is over, as that shows the best moves.</p>
          {/if}
          <div class="actions">
            {#if c.minimized}<button disabled={!play.canCalculate} onclick={() => play.calcResume(c.ply)}>Continue</button>{/if}
            {#if !c.scored && !c.scoring && (!live || play.calcScoreInGame)}<button onclick={() => play.calcScore(c.id)}>Score now</button>{/if}
            <button onclick={() => play.calcDelete(c.id)}>Delete</button>
          </div>
        </div>
      {/if}
    {/each}
  </section>
{/if}

<style>
  .results {
    flex: 0 1 auto;
    max-height: 42%;
    min-height: 34px;
    overflow-y: auto;
    padding: 8px 12px;
    border-top: 1px solid var(--rule);
  }

  h3,
  p {
    margin: 0;
  }

  h3 {
    margin-bottom: 3px;
    font-size: 14px;
  }

  .row {
    display: flex;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
    padding: 4px 6px;
    text-align: left;
  }

  .row:hover,
  .row[aria-expanded="true"] {
    background: var(--panel);
  }

  .row b {
    font-variant-numeric: tabular-nums;
    font-weight: 600;
  }

  .body {
    display: grid;
    gap: 8px;
    padding: 6px 6px 10px;
  }

  p {
    color: var(--ink-soft);
    font-size: 13px;
  }

  .actions {
    display: flex;
    gap: 6px;
  }

  .actions button {
    padding: 3px 10px;
    border-color: var(--rule);
  }
</style>
