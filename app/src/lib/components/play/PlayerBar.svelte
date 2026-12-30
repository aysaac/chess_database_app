<script lang="ts">
  // A player above or below the board: the name, what they took and their clock.
  import { captured, clockText, type Side } from "../../play";
  import { play } from "../../stores/play.svelte";
  import Icon from "../Icon.svelte";

  let { side, clock = true }: { side: Side; clock?: boolean } = $props();

  const setup = $derived(play.settingUp);
  /** While a colour is drawn at random, you're at the bottom. */
  const me = $derived(setup ? side === play.orientation : side === play.game!.player);
  const elo = $derived(setup ? play.elo : play.game!.elo);
  const engine = $derived((setup ? play.engine?.name : play.game!.engine) ?? "No engine");
  const took = $derived(setup ? null : captured(play.game!.startFen, play.fen, side));
  const ms = $derived(clock ? play.clock(side) : null);
  const on = $derived(!setup && play.playing && play.game!.turn === side);
  const stopped = $derived(!setup && play.game!.clocks.stopped);
</script>

<div class="player" data-side={side}>
  <span class="face"><Icon name={me ? "user" : "cpu"} size={20} /></span>
  <div class="who">
    <div class="name">
      <b>{me ? play.name.trim() || "You" : engine}</b>
      {#if !me}<span class="soft">{elo ?? "full strength"}</span>{/if}
    </div>
    {#if took?.pieces.length && play.shows("captured")}
      <div class="took">
        <span class="taken cg-wrap" aria-hidden="true">
          {#each took.pieces as role, i (i)}<piece class="{role} {side === 'white' ? 'black' : 'white'}"></piece>{/each}
        </span>
        {#if took.lead}<small>+{took.lead}</small>{/if}
      </div>
    {/if}
  </div>
  {#if ms !== null}
    <time class:on class:stopped class:low={on && ms < 20_000} aria-label="{side === 'white' ? 'White' : 'Black'}’s clock"
      >{clockText(ms)}</time
    >
  {/if}
</div>

<style>
  .player {
    display: flex;
    align-items: center;
    gap: 10px;
    width: var(--board);
    height: 52px;
    padding: 0 6px;
    border-radius: 6px;
    background: var(--paper);
  }

  .face {
    display: grid;
    place-items: center;
    flex: none;
    width: 36px;
    height: 36px;
    border-radius: 5px;
    background: var(--felt-soft);
    color: var(--felt);
  }

  .who {
    flex: 1;
    min-width: 0;
    line-height: 1.25;
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .name b {
    font-weight: 600;
  }

  .soft,
  small {
    color: var(--ink-soft);
  }

  .took {
    display: flex;
    align-items: center;
    height: 18px;
  }

  /* chessground sizes and places both; here they stand in a row. */
  .taken.cg-wrap {
    position: static;
    display: flex;
    width: auto;
    height: 18px;
  }

  .taken piece {
    position: static;
    width: 18px;
    height: 18px;
    margin-right: -7px;
    background-size: cover;
    pointer-events: none;
  }

  small {
    margin-left: 11px;
    font-size: 12px;
  }

  time {
    min-width: 112px;
    padding: 1px 12px;
    border-radius: 5px;
    background: var(--panel);
    color: var(--ink-soft);
    font-size: 27px;
    font-weight: 600;
    line-height: 1.4;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  time.on {
    background: var(--felt);
    color: var(--paper);
  }

  time.on.low {
    background: var(--danger);
  }

  time.on.stopped {
    background: var(--felt-soft);
    color: var(--ink);
  }
</style>
