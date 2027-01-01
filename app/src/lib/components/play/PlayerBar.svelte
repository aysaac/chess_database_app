<script lang="ts">
  // A player above or below the board: the name, what they took and their clock.
  import { captured, clockDifference, clockText, ratingText, spentText, type Side } from "../../play";
  import { play } from "../../stores/play.svelte";
  import PlayerFace from "./PlayerFace.svelte";

  let { side, clock = true }: { side: Side; clock?: boolean } = $props();

  const g = $derived(play.inGame ? play.game! : null);
  const me = $derived(play.isMe(side));
  const opponent = $derived(g ? g.opponent : play.nextOpponent);
  const elo = $derived(g ? g.elo : play.rated ? play.ratedElo : play.elo);
  /** The player's own, in a rated game. */
  const rating = $derived(g ? g.rated : play.rated ? play.myRating : null);
  const took = $derived(g ? captured(g.startFen, play.fen, side) : null);
  const ms = $derived(clock && !(play.inGame && play.analysing) ? play.clock(side) : null);
  const on = $derived(!!g && play.playing && g.turn === side);
  const stopped = $derived(!!g?.clocks.stopped);
  const classic = $derived(play.style === "classic");
  const [white, black] = $derived([play.clock("white"), play.clock("black")]);
</script>

<div class="player" data-side={side}>
  <PlayerFace person={me || !!g?.loaded} {opponent} />
  <div class="who">
    <div class="name">
      <b>{play.who(side)}</b>
      {#if me && rating}<span class="soft">{ratingText(rating.rating, rating.provisional)}</span>{:else if !me && !g?.loaded}<span class="soft">{elo ?? "full strength"}</span>{/if}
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
  {#if ms !== null && g}
    {#if play.shows("difference") && side === play.orientation && white !== null && black !== null}
      <span class="extra">{clockDifference(white, black)}</span>
    {/if}
    {#if classic && play.shows("double")}<span class="extra">This move {on ? spentText(play.thinking) : "0:00"}</span>{/if}
  {/if}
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
    height: 56px;
    padding: 0 6px;
    border-radius: 6px;
    background: var(--paper);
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

  .extra {
    color: var(--ink-soft);
    font-size: 13px;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }

  @container (max-width: 760px) {
    .extra {
      display: none;
    }
  }

  time {
    min-width: 118px;
    padding: 1px 14px;
    border-radius: 5px;
    background: var(--panel);
    color: var(--ink-soft);
    font-size: 28px;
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
