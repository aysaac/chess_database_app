<script lang="ts">
  // The panes beside the board in the Classic style, as Fritz has them: the
  // clocks and the notation, with the coach under it.
  import { clockText, moveRows, paceLabel, spentText, type Side } from "../../play";
  import { play } from "../../stores/play.svelte";
  import Icon from "../Icon.svelte";
  import CoachBubble from "./CoachBubble.svelte";

  const g = $derived(play.game);
  const rows = $derived(g ? moveRows(g.moves, g.whiteFirst, g.firstNumber) : []);
  const clocks = $derived(play.shows("clocks") && !play.clocksAtBoard);
  const names = $derived.by(() => {
    if (!g) return "";
    const engine = g.engine + (g.elo ? ` (${g.elo})` : "");
    const me = play.name.trim() || "You";
    return g.player === "white" ? `${me} – ${engine}` : `${engine} – ${me}`;
  });
  const SIDES: Side[] = ["white", "black"];
  let list = $state<HTMLElement>();

  $effect(() => {
    void rows;
    if (play.at === null) list?.scrollTo({ top: list.scrollHeight });
    else list?.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
  });
</script>

<div class="panes">
  {#if clocks}
    <section class="pane" aria-label="Clocks">
      <header>
        <span>Clocks: {paceLabel(g?.pace ?? play.pace)}{g?.clocks.stopped ? " (stopped)" : ""}</span>
        <button aria-label="Close the clocks" title="Close" onclick={() => play.show("clocks", false)}><Icon name="x" size={14} /></button>
      </header>
      <div class="clocks" class:stopped={g?.clocks.stopped}>
        {#each SIDES as side (side)}
          {@const ms = play.clock(side)}
          {@const on = play.playing && g?.turn === side}
          <div class="face" class:on class:low={on && ms !== null && ms < 20_000}>
            <span class="who"><i class={side}></i>{!g ? "" : g.player === side ? "You" : g.engine}</span>
            {#if ms === null}<time class="none">No limit</time>{:else}<time>{clockText(ms)}</time>{/if}
            <span class="used">This move {on ? spentText(play.thinking) : "0:00"}</span>
          </div>
        {/each}
      </div>
    </section>
  {/if}
  {#if play.shows("notation")}
    <section class="pane grow" aria-label="Notation">
      <header>
        <span>Notation</span>
        <button aria-label="Close the notation" title="Close" onclick={() => play.show("notation", false)}><Icon name="x" size={14} /></button>
      </header>
      <div class="in" bind:this={list}>
        {#if g}
          <div class="title">{names}{g.outcome ? ` ${g.outcome.result}` : ""}</div>
          <div class="moves">
            {#each rows as r (r.number)}
              <span class="pair"
                ><b>{r.number}.{r.white ? "" : "…"}</b>{#each [r.white, r.black] as m (m?.ply ?? "none")}{#if m}<button
                      aria-current={play.ply === m.ply ? "true" : undefined}
                      onclick={() => play.goTo(m.ply)}>{m.san}</button
                    >{/if}{/each}</span
              >{" "}
            {/each}
          </div>
        {:else}
          <p class="soft">Choose New game to start.</p>
        {/if}
      </div>
    </section>
  {/if}
  <!-- The coach needs an answer whichever panes are open. -->
  {#if g}<CoachBubble />{/if}
</div>

<style>
  .panes {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    border-left: 1px solid var(--rule);
    background: var(--paper);
  }

  .pane {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-bottom: 1px solid var(--rule);
  }

  .grow {
    flex: 1;
  }

  header {
    display: flex;
    align-items: center;
    padding: 1px 4px 1px 8px;
    background: var(--felt-soft);
    font-size: 13px;
  }

  header span {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  header button {
    padding: 4px 5px;
  }

  .clocks {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    padding: 10px 12px;
  }

  .face {
    display: grid;
    justify-items: center;
    min-width: 0;
    padding: 7px 10px 8px;
    border-radius: 8px;
    background: var(--panel);
    color: var(--ink-soft);
  }

  .face.on {
    background: var(--felt);
    color: var(--paper);
  }

  .face.on.low {
    background: var(--danger);
  }

  .stopped .face.on {
    background: var(--felt-soft);
    color: var(--ink);
  }

  .face time {
    font-size: 42px;
    font-weight: 500;
    line-height: 1.15;
    font-variant-numeric: tabular-nums;
  }

  .face time.none {
    font-size: 24px;
    line-height: 2;
  }

  .who,
  .used {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }

  .who i {
    display: inline-block;
    width: 10px;
    height: 10px;
    margin-right: 7px;
    border: 1px solid var(--ink-soft);
    border-radius: 50%;
    background: var(--eval-white);
  }

  .who i.black {
    background: var(--eval-black);
  }

  .in {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 8px 12px;
  }

  .title {
    text-align: center;
    font-weight: 600;
  }

  .moves {
    margin-top: 6px;
    font: 16px/1.7 var(--font-book);
  }

  .pair {
    white-space: nowrap;
  }

  .moves b {
    margin-right: 2px;
    color: var(--ink-soft);
    font-weight: 400;
  }

  .moves button {
    padding: 0 3px;
  }

  .moves [aria-current] {
    background: var(--felt);
    color: var(--paper);
  }

  .soft {
    color: var(--ink-soft);
  }
</style>
