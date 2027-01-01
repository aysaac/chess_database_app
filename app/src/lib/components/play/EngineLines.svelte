<script lang="ts">
  // What the engine thinks: its lines while it analyses, or of its last move.
  import { formatEval } from "../../format";
  import { lineText } from "../../play";
  import { play } from "../../stores/play.svelte";

  const t = $derived(play.thoughts);
  const analysing = $derived(play.analysing);
</script>

{#if play.serious}
  <p class="soft">What the engine thinks is hidden until the rated game is over.</p>
{:else if play.inGame && play.mode === "off"}
  <p class="soft">The engine is switched off.</p>
{:else if t?.error}
  <p role="alert">{t.error}</p>
{:else}
  <div class="eng">
    <b>{(analysing ? play.game?.helper : play.game?.engine) ?? play.engine?.name ?? "No engine"}</b>
    <span>{analysing ? "Infinite analysis" : "Playing"}</span>
    {#if t?.depth}<span>Depth {t.depth}</span>{/if}
  </div>
  {#each t?.lines ?? [] as l (l.multipv)}
    <div class="pv"><b>{formatEval(l.eval)}</b>{lineText(l.moves)}</div>
  {:else}
    <p class="soft">{analysing ? "Thinking…" : "Make a move, and the engine answers."}</p>
  {/each}
{/if}

<style>
  .eng {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 16px;
    margin-bottom: 6px;
    color: var(--ink-soft);
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }

  .pv {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    margin-bottom: 4px;
    overflow: hidden;
    font: 15px/1.45 var(--font-book);
  }

  .pv b {
    margin-right: 8px;
    font: 600 14px var(--font-ui, inherit);
    font-variant-numeric: tabular-nums;
  }

  p {
    margin: 0;
  }

  .soft {
    color: var(--ink-soft);
  }
</style>
