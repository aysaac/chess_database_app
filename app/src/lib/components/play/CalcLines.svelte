<script lang="ts">
  // The lines of a calculation (TRN-08): the one entered first, then what
  // branches off. Until it's scored a move is only its squares: notation
  // would tell which piece stands there. Once scored, each move says what it's worth.
  import type { PlayCalculationDto } from "../../bindings/PlayCalculationDto";
  import type { PlayStepDto } from "../../bindings/PlayStepDto";
  import { calcLines, stepMark, stepNote } from "../../play";
  import { play } from "../../stores/play.svelte";

  let { calc }: { calc: PlayCalculationDto } = $props();
  const lines = $derived(calcLines(calc.steps));
</script>

{#snippet label(s: PlayStepDto, first: boolean)}
  {#if s.white || first}<i>{s.number}{s.white ? "." : "…"}</i>{/if}<span class="san">{calc.scored ? s.san : s.uci}</span>{stepMark(s)}
{/snippet}

<div class="lines">
  {#each lines as line (line.steps[0].id)}
    <div class="line" style:--depth={Math.min(line.depth, 5)}>
      {#each line.steps as s, i (s.id)}
        {#if calc.open}
          <button aria-current={calc.at === s.id ? "true" : undefined} onclick={() => play.calcGoto(s.id)}>{@render label(s, i === 0)}</button>
        {:else}
          <span class="step {s.legal === false ? 'illegal' : (s.grade ?? '')}" class:unknown={calc.scored && s.legal === null} title={stepNote(s, calc.scored)}
            >{@render label(s, i === 0)}{#if s.legal === false}<small>illegal</small>{:else if s.points !== null}<small>{s.points > 0 ? "+" : ""}{s.points}</small>{/if}</span
          >
        {/if}
      {/each}
    </div>
  {/each}
</div>

<style>
  .lines {
    display: grid;
    gap: 3px;
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 1px 2px;
    margin-left: calc(var(--depth) * 14px);
  }

  i {
    margin-right: 2px;
    color: var(--ink-soft);
    font-size: 13px;
    font-style: normal;
  }

  button,
  .step {
    padding: 2px 5px;
    border-radius: 4px;
  }

  button[aria-current] {
    background: var(--felt);
    color: var(--paper);
  }

  button[aria-current] i {
    color: inherit;
  }

  small {
    margin-left: 4px;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }

  .best small,
  .correct small {
    color: var(--felt);
    font-weight: 600;
  }

  .blunder,
  .bigBlunder,
  .illegal {
    background: color-mix(in srgb, var(--danger) 12%, transparent);
  }

  .blunder small,
  .bigBlunder small,
  .illegal small {
    color: var(--danger);
    font-weight: 600;
  }

  .illegal .san {
    text-decoration: line-through;
  }

  .unknown {
    color: var(--ink-soft);
  }
</style>
