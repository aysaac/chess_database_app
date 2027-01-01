<script lang="ts">
  // The game's evaluation move by move, as the opponent's engine saw it
  // after its own moves. A click goes to the move.
  import { formatEval } from "../../format";
  import { whiteChance } from "../../stores/analysis.svelte";
  import { play } from "../../stores/play.svelte";

  const points = $derived(
    (play.game?.moves ?? []).flatMap((m, i) => (m.eval ? [{ ply: i + 1, san: m.san, eval: m.eval, chance: whiteChance(m.eval) }] : [])),
  );
  const plies = $derived(Math.max(1, play.game?.moves.length ?? 1));
</script>

{#if points.length}
  <div class="profile" role="group" aria-label="Evaluation of each engine move">
    {#each points as p (p.ply)}
      <button
        style:left="{((p.ply - 1) / plies) * 100}%"
        style:width="{100 / plies}%"
        aria-current={play.ply === p.ply ? "true" : undefined}
        aria-label="{p.san}, {formatEval(p.eval)}"
        title="{p.san} {formatEval(p.eval)}"
        onclick={() => play.goTo(p.ply)}
        ><i class:black={p.chance < 0.5} style:height="{Math.max(1, Math.abs(p.chance - 0.5) * 100)}%"></i></button
      >
    {/each}
  </div>
{:else}
  <p>{play.serious ? "Shown once the rated game is over." : "The profile fills in as the engine moves."}</p>
{/if}

<style>
  .profile {
    position: relative;
    height: 64px;
    background: linear-gradient(var(--rule), var(--rule)) 0 50% / 100% 1px no-repeat;
  }

  button {
    position: absolute;
    top: 0;
    bottom: 0;
    max-width: 24px;
    padding: 0;
    border-radius: 0;
  }

  i {
    position: absolute;
    right: 1px;
    bottom: 50%;
    left: 1px;
    border: 1px solid var(--ink-soft);
    background: var(--eval-white);
  }

  i.black {
    top: 50%;
    bottom: auto;
    background: var(--eval-black);
  }

  [aria-current] {
    background: var(--felt-soft);
  }

  p {
    margin: 0;
    color: var(--ink-soft);
  }
</style>
