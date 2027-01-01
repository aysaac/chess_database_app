<script lang="ts">
  // The one panel beside the board in the Modern style: a new game's setup,
  // or the game's moves, coach and commands.
  import type { IconName } from "../../icons/lucide";
  import { moveRows, paceLabel, type MoveCell } from "../../play";
  import { isMoveNag, nagSymbol } from "../../format";
  import { play } from "../../stores/play.svelte";
  import Icon from "../Icon.svelte";
  import MedalMarks from "../MedalMarks.svelte";
  import CalcPanel from "./CalcPanel.svelte";
  import CalcResults from "./CalcResults.svelte";
  import CoachBubble from "./CoachBubble.svelte";
  import EngineLines from "./EngineLines.svelte";
  import NewGameForm from "./NewGameForm.svelte";
  import ResignButton from "./ResignButton.svelte";

  const TABS = [
    { id: "play", label: "Play", icon: "swords" },
    { id: "practice", label: "Practice", icon: "repeat" },
  ] as const;

  const g = $derived(play.game);
  const rows = $derived(g ? moveRows(g.moves, g.whiteFirst, g.firstNumber) : []);
  /** What's written about the move looked at. */
  const said = $derived(play.ply ? play.note.text : (g?.intro ?? ""));
  const marks = (ply: number) => {
    const nags = g?.moves[ply - 1].note.nags ?? [];
    return nags.map((n) => (isMoveNag(n) ? "" : " ") + nagSymbol(n)).join("");
  };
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
    <button aria-current={play.ply === m.ply ? "true" : undefined} onclick={() => play.goTo(m.ply)}>{m.san}{marks(m.ply)}</button>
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

{#snippet steps()}
  <div class="nav" role="toolbar" aria-label="Step through the game">
    {@render nav("chevrons-left", "First move (Home)", () => play.goTo(0))}
    {@render nav("chevron-left", "Back (Left arrow)", () => play.goTo(play.ply - 1))}
    {@render nav("chevron-right", "Forward (Right arrow)", () => play.goTo(play.ply + 1))}
    {@render nav("chevrons-right", "Last move (End)", () => play.goTo(Infinity))}
    {@render nav("arrow-up-down", "Flip board (Ctrl+F)", () => play.flip())}
  </div>
{/snippet}

<aside class="panel" aria-label={play.settingUp ? "New game" : "Game"}>
  {#if play.settingUp || !g}
    <div class="tabs" role="tablist" aria-label="New game">
      {#each TABS as t (t.id)}
        <button role="tab" aria-selected={play.tab === t.id} onclick={() => (play.tab = t.id)}><Icon name={t.icon} size={18} />{t.label}</button>
      {/each}
    </div>
    {#if g}
      <button class="return" onclick={() => play.back()}>Back to {g.outcome || g.loaded ? "the last game" : "your game"}</button>
    {/if}
    {#if play.tab === "practice"}
      <div class="body">
        <h2>Theme blitz</h2>
        <p class="about">Practise an opening or a position: every new game starts from it.</p>
        <NewGameForm theme />
      </div>
      <div class="foot">
        <button class="go" disabled={!play.start || !play.canBegin} onclick={() => play.beginTheme()}>
          {play.starting ? "Starting…" : "Start Theme blitz"}
        </button>
      </div>
    {:else}
      <div class="body"><NewGameForm /></div>
      <div class="foot">
        <button class="go" disabled={!play.canBegin} onclick={() => (play.rated ? play.beginRated() : play.begin())}>
          {play.starting ? "Starting…" : play.rated ? "Play rated game" : "Play"}
        </button>
      </div>
    {/if}
  {:else}
    <header>
      <span>{play.analysing ? "Analysis" : g.loaded ? `${play.title}${g.result ? ` ${g.result}` : ""}` : g.outcome ? "Game over" : play.theme ? "Theme blitz" : `${paceLabel(g.pace)}${g.rated ? ", rated" : ""}`}</span>
      {#if play.theme}<button title="Another position or opening, time or side" onclick={() => play.openTheme()}>Change…</button>{/if}
      <MedalMarks medals={g.medals} />
    </header>
    {#if play.calc}<CalcPanel />{:else}
    {#if play.analysing}<div class="lines"><EngineLines /></div>{/if}
    <div class="moves" bind:this={list}>
      {#each rows as r (r.number)}
        <i>{r.number}</i>{@render cell(r.white, true)}{@render cell(r.black, false)}
      {:else}
        <p class="none">{play.mode !== "play" || g.turn === g.player ? "Your move." : `${g.engine} moves first.`}</p>
      {/each}
    </div>
    {#if said}<p class="said">{said}</p>{/if}
    <CalcResults />
    <CoachBubble />
    {@render steps()}
    {#if play.mode !== "play"}
      <div class="commands">
        {@render command("undo-2", "Undo", "Take back the last move (Ctrl+Z)", play.canTakeBack, play.takeBack)}
        {#if g.outcome}
          {@render command("arrow-left", "Back", "Back to the finished game", true, () => play.setMode("play"))}
        {:else}
          {@render command("swords", "Play on", "Play on against the engine, with the side to move", !!play.engine, () => play.setMode("play"))}
        {/if}
        {#if !play.analysing}
          {@render command("microscope", "Analysis", "The engine shows its best lines", !!play.engine, () => play.toggleAnalysis())}
        {/if}
        {@render command("brain", "Calculate", "Work out lines while the pieces stand still", play.canCalculate, () => play.calculate())}
        {@render command("database", "Database app", "Open the game in the database app", true, () => play.analyse())}
      </div>
    {:else if play.serious}
      <div class="commands">
        {@render command("scale", "Draw", "Offer a draw", play.against && g.started, () => play.offerDraw())}
        {#if g.rated?.canCancel}
          {@render command("circle-slash", "Cancel", "Leave the game without a result: it doesn’t count yet", true, () => play.cancel())}
        {:else}
          <ResignButton>
            {#snippet children(on, ask)}{@render command("flag", "Resign", "Give up this game", on, ask)}{/snippet}
          </ResignButton>
        {/if}
      </div>
    {:else if !g.outcome}
      <div class="commands">
        {@render command("lightbulb", "Hint", "A piece to look at, then the move", play.canAsk, () => play.hint())}
        {@render command("brain", "Calculate", "Work out lines while the pieces stand still; the game goes on", play.canCalculate, () => play.calculate())}
        {@render command("undo-2", "Take back", "Take back your last move (Ctrl+Z)", play.canTakeBack, play.takeBack)}
        {@render command("arrow-up", "Move now", "The engine moves at once. On your turn it plays your move, and you take the other side", play.canMoveNow, () => play.moveNow())}
        {@render command("scale", "Draw", "Offer a draw", play.against && g.started, () => play.offerDraw())}
        <ResignButton>
          {#snippet children(on, ask)}{@render command("flag", "Resign", "Give up this game", on, ask)}{/snippet}
        </ResignButton>
      </div>
    {/if}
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

  header span {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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

  .tabs {
    display: grid;
    grid-template-columns: 1fr 1fr;
    border-bottom: 1px solid var(--rule);
    background: var(--panel);
  }

  .tabs button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 11px;
    border-radius: 0;
    color: var(--ink-soft);
  }

  .tabs [aria-selected="true"] {
    background: var(--paper);
    color: var(--ink);
    font-weight: 600;
  }

  .return {
    margin: 8px 16px 0;
    color: var(--felt);
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  h2 {
    margin: 0;
    font-size: 18px;
  }

  .about {
    margin: 2px 0 14px;
    color: var(--ink-soft);
  }

  .lines {
    max-height: 45%;
    overflow-y: auto;
    padding: 9px 14px;
    border-bottom: 1px solid var(--rule);
  }

  .said {
    max-height: 90px;
    margin: 0;
    padding: 8px 14px;
    overflow-y: auto;
    border-top: 1px solid var(--rule);
    font: 15px/1.45 var(--font-book);
    overflow-wrap: anywhere;
  }

  .foot {
    padding: 10px 16px 16px;
  }

  .go {
    width: 100%;
    padding: 12px;
    border-radius: 6px;
    background: var(--action);
    color: var(--action-ink);
    font-size: 20px;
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
