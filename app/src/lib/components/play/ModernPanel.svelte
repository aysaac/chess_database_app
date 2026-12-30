<script lang="ts">
  // The one panel beside the board in the Modern style: a new game's setup,
  // or the game's moves, coach and commands.
  import type { IconName } from "../../icons/lucide";
  import { moveRows, paceLabel, type MoveCell } from "../../play";
  import { play } from "../../stores/play.svelte";
  import Icon from "../Icon.svelte";
  import CoachBubble from "./CoachBubble.svelte";
  import NewGameForm from "./NewGameForm.svelte";

  const g = $derived(play.game);
  const rows = $derived(g ? moveRows(g.moves, g.whiteFirst, g.firstNumber) : []);
  let list = $state<HTMLElement>();

  // Keeps the move shown in sight.
  $effect(() => {
    void rows;
    if (play.at === null) list?.scrollTo({ top: list.scrollHeight });
    else list?.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
  });
</script>

{#snippet cell(m: MoveCell | null, first: boolean)}
  {#if m}
    <button aria-current={play.ply === m.ply ? "true" : undefined} onclick={() => play.goTo(m.ply)}>{m.san}</button>
  {:else}
    <span class="gap">{first ? "…" : ""}</span>
  {/if}
{/snippet}

{#snippet nav(icon: IconName, label: string, act: () => unknown)}
  <button aria-label={label} title={label} onclick={act}><Icon name={icon} size={20} /></button>
{/snippet}

{#snippet command(icon: IconName, label: string, title: string, on: boolean, act: () => unknown)}
  <button {title} disabled={!on} onclick={act}><Icon name={icon} size={18} />{label}</button>
{/snippet}

<aside class="panel" aria-label={play.settingUp ? "New game" : "Game"}>
  {#if play.settingUp || !g}
    <header>
      New game
      {#if g}<button onclick={() => (play.setup = false)}>Back to {g.outcome ? "the last game" : "your game"}</button>{/if}
    </header>
    <div class="body"><NewGameForm /></div>
    <div class="foot">
      <button class="go" disabled={play.starting || !play.engine} onclick={() => play.begin()}>
        {play.starting ? "Starting…" : "Play"}
      </button>
    </div>
  {:else}
    <header>{g.outcome ? "Game over" : paceLabel(g.pace)}</header>
    <div class="moves" bind:this={list}>
      {#each rows as r (r.number)}
        <i>{r.number}</i>{@render cell(r.white, true)}{@render cell(r.black, false)}
      {:else}
        <p class="none">{g.turn === g.player ? "Your move." : `${g.engine} moves first.`}</p>
      {/each}
    </div>
    <CoachBubble />
    <div class="nav" role="toolbar" aria-label="Step through the game">
      {@render nav("chevrons-left", "First move (Home)", () => play.goTo(0))}
      {@render nav("chevron-left", "Back (Left arrow)", () => play.goTo(play.ply - 1))}
      {@render nav("chevron-right", "Forward (Right arrow)", () => play.goTo(play.ply + 1))}
      {@render nav("chevrons-right", "Last move (End)", () => play.goTo(Infinity))}
      {@render nav("arrow-up-down", "Flip board (Ctrl+F)", () => play.flip())}
    </div>
    {#if !g.outcome}
      <div class="commands">
        {@render command("lightbulb", "Hint", "A piece to look at, then the move", play.myTurn && !play.asking, () => play.hint())}
        {@render command("undo-2", "Take back", "Take back your last move (Ctrl+Z)", play.open && g.moves.length > 0, play.takeBack)}
        {@render command("arrow-up", "Move now", "The engine moves at once. On your turn it plays your move, and you take the other side", play.open, () => play.moveNow())}
        {@render command("scale", "Draw", "Offer a draw", play.open && g.started, () => play.offerDraw())}
        {@render command("flag", "Resign", "Give up this game", play.open && g.started, () => (play.dialog = "resign"))}
      </div>
    {/if}
  {/if}
</aside>

<style>
  .panel {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border: 1px solid var(--rule);
    border-radius: 8px;
    background: var(--paper);
    overflow: hidden;
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: 40px;
    padding: 4px 8px 4px 14px;
    border-bottom: 1px solid var(--rule);
    background: var(--panel);
    font-weight: 600;
  }

  header button {
    color: var(--felt);
    font-weight: 400;
  }

  .body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 12px 16px;
  }

  .foot {
    padding: 10px 16px 16px;
  }

  .go {
    width: 100%;
    padding: 10px;
    border-radius: 6px;
    background: var(--action);
    color: var(--action-ink);
    font-size: 19px;
    font-weight: 600;
  }

  .go:hover:not(:disabled) {
    background: color-mix(in srgb, var(--action) 86%, var(--ink));
  }

  .moves {
    flex: 1;
    min-height: 40px;
    overflow-y: auto;
    display: grid;
    grid-template-columns: 44px 1fr 1fr;
    align-content: start;
    font-size: 15px;
  }

  .moves i {
    padding: 4px 0;
    background: var(--panel);
    color: var(--ink-soft);
    font-size: 13px;
    font-style: normal;
    text-align: center;
  }

  .moves button,
  .gap {
    padding: 3px 12px;
    border-radius: 0;
    text-align: left;
  }

  .moves [aria-current] {
    background: var(--felt-soft);
    font-weight: 600;
  }

  .none {
    grid-column: 1 / -1;
    margin: 12px 14px;
    color: var(--ink-soft);
  }

  .nav,
  .commands {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 1fr;
    border-top: 1px solid var(--rule);
  }

  .nav {
    background: var(--panel);
  }

  .nav button {
    display: grid;
    place-items: center;
    height: 34px;
    border-radius: 0;
  }

  .commands button {
    display: grid;
    justify-items: center;
    gap: 3px;
    padding: 8px 2px;
    border-radius: 0;
    font-size: 13px;
  }
</style>
