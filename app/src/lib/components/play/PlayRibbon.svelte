<script lang="ts">
  // The Play zone's ribbon, the same in both styles (PLAY-13): Fritz's pages
  // with the commands that are built. The rest are in the mockup linked from
  // AGENTS.md. Modern folds it to its tabs, over which a page opens; Classic
  // keeps it open.
  import { api } from "../../api";
  import { appearance } from "../../stores/appearance.svelte";
  import { board } from "../../stores/board.svelte";
  import { notices } from "../../stores/notify.svelte";
  import { play } from "../../stores/play.svelte";
  import BoardBackgroundPicker from "../BoardBackgroundPicker.svelte";
  import BoardThemePicker from "../BoardThemePicker.svelte";
  import EngineDialog from "../EngineDialog.svelte";
  import Icon from "../Icon.svelte";
  import RibbonButton from "../RibbonButton.svelte";
  import RibbonCheck from "../RibbonCheck.svelte";
  import RibbonDropdown from "../RibbonDropdown.svelte";

  const PAGES = [
    { id: "home", label: "Home" },
    { id: "board", label: "Board" },
    { id: "view", label: "View" },
  ] as const;
  let page = $state<(typeof PAGES)[number]["id"]>("home");
  /** The folded ribbon's page is open over the window. */
  let dropped = $state(false);
  let engines = $state(false);
  let root: HTMLElement;

  const open = $derived(play.ribbonOpen || dropped);
  const g = $derived(play.game);

  function choose(id: typeof page) {
    dropped = !play.ribbonOpen && !(dropped && page === id);
    page = id;
  }
  /** A command was chosen: the page opened over the window goes. */
  function onClick(e: MouseEvent) {
    const button = (e.target as HTMLElement).closest("button");
    if (!button || button.hasAttribute("aria-expanded") || button.getAttribute("role") === "checkbox") return;
    dropped = false;
  }

  function openDatabase() {
    api.openEditorWindow(null).catch((e) => notices.error(e));
  }
  function switchTheme() {
    const dark =
      appearance.theme === "dark" ||
      (appearance.theme === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
    appearance.theme = dark ? "light" : "dark";
  }
</script>

<svelte:window
  onmousedown={(e) => {
    if (dropped && !root.contains(e.target as Node)) dropped = false;
  }}
  onkeydown={(e) => {
    if (e.key === "Escape") dropped = false;
  }}
/>

<div class="ribbon" bind:this={root}>
  <div class="pages">
    <div class="tablist" role="tablist" aria-label="Ribbon pages">
      {#each PAGES as p (p.id)}
        <button role="tab" aria-selected={open && page === p.id} aria-controls="play-ribbon" onclick={() => choose(p.id)}>{p.label}</button>
      {/each}
    </div>
    <button
      aria-label="{play.ribbonOpen ? 'Fold' : 'Keep open'} the ribbon"
      title="{play.ribbonOpen ? 'Fold' : 'Keep open'} the ribbon (Ctrl+F1)"
      onclick={() => {
        dropped = false;
        play.ribbonOpen = !play.ribbonOpen;
      }}><Icon name={play.ribbonOpen ? "chevron-up" : "chevron-down"} size={16} /></button
    >
  </div>
  {#if open}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="groups" class:over={!play.ribbonOpen} id="play-ribbon" role="tabpanel" tabindex="-1" onclick={onClick}>
      {#if page === "home"}
        <div class="group" role="group" aria-label="Clipboard">
          <div class="commands">
            <div class="col">
              <RibbonButton icon="grid-3x3" label="Paste position" title="Play from the FEN on the clipboard" onclick={() => play.pastePosition()} />
              <RibbonButton icon="clipboard-copy" label="Copy position" title="Copy the position’s FEN" onclick={() => play.copyPosition()} />
            </div>
          </div>
          <div class="caption">Clipboard</div>
        </div>
        <div class="group" role="group" aria-label="Game">
          <div class="commands">
            <RibbonButton size="large" icon="undo-2" label="Take back" title="Take back your last move (Ctrl+Z)" disabled={play.settingUp || play.held || !g?.moves.length} onclick={() => play.takeBack()} />
            <RibbonButton size="large" icon="redo-2" label="Replay move" title="Play the moves taken back again (Ctrl+Y)" disabled={!play.open || !g?.canReplay} onclick={() => play.replay()} />
            <RibbonButton size="large" icon="arrow-up" label="Move now" title="The engine moves at once. On your turn it plays your move, and you take the other side" disabled={!play.open} onclick={() => play.moveNow()} />
            <div class="col">
              <RibbonButton icon="flag" label="Resign" title="Give up this game" disabled={!play.open || !g?.started} onclick={() => (play.dialog = "resign")} />
              <RibbonButton icon="scale" label="Offer draw" disabled={!play.open || !g?.started} onclick={() => play.offerDraw()} />
              <RibbonCheck label="Stop clocks" title="Pause the game; a move lets the clocks go on" checked={!!g?.clocks.stopped} disabled={!play.open} onchange={(on) => play.stopClocks(on)} />
            </div>
          </div>
          <div class="caption">Game</div>
        </div>
        <div class="group" role="group" aria-label="Levels">
          <div class="commands">
            <RibbonButton size="large" icon="file-plus" label="New game" title="New game (Ctrl+N)" onclick={() => play.prepare()} />
            <RibbonDropdown size="large" icon="history" label="Levels" title="Start a game with other times">
              <button role="menuitem" onclick={() => (play.dialog = "blitz")}>Blitz game…</button>
              <button role="menuitem" onclick={() => (play.dialog = "long")}>Long game…</button>
              <button role="menuitem" onclick={() => (play.dialog = "time")}>Fixed time…</button>
              <button role="menuitem" onclick={() => (play.dialog = "depth")}>Fixed depth…</button>
            </RibbonDropdown>
          </div>
          <div class="caption">Levels</div>
        </div>
        <div class="group" role="group" aria-label="Coach">
          <div class="commands">
            <RibbonButton size="large" icon="lightbulb" label="Hint" title="A piece to look at, then the move" disabled={!play.myTurn || play.asking} onclick={() => play.hint()} />
            <div class="col">
              <RibbonButton icon="circle-help" label="Suggestion" title="Show a move to play" disabled={!play.myTurn || play.asking} onclick={() => play.suggest()} />
              <RibbonButton icon="circle-alert" label="Threat" title="What the opponent wants to do" disabled={!play.myTurn || play.asking} onclick={() => play.threat()} />
              <RibbonCheck label="Coach is watching" title="Warns you before a mistake" checked={play.coach} onchange={(on) => play.setCoach(on)} />
            </div>
          </div>
          <div class="caption">Coach</div>
        </div>
        <div class="group" role="group" aria-label="App">
          <div class="commands">
            <RibbonButton size="large" icon="database" label="Database app" title="Open a board of the database app" onclick={openDatabase} />
            <RibbonButton size="large" icon="cpu" label="Engines…" title="Choose the engine to play against" onclick={() => (engines = true)} />
          </div>
          <div class="caption">App</div>
        </div>
      {:else if page === "board"}
        <div class="group" role="group" aria-label="Board">
          <div class="commands">
            <RibbonButton size="large" icon="arrow-up-down" label="Flip board" title="Flip board (Ctrl+F)" onclick={() => play.flip()} />
            <div class="col">
              <RibbonCheck label="Coordinates" title="Show the coordinates around the board" checked={board.coordinates} onchange={(on) => (board.coordinates = on)} />
              <RibbonCheck label="Legal moves" title="Show where the picked-up piece can move" checked={board.legalMoves} onchange={(on) => (board.legalMoves = on)} />
              <RibbonCheck label="Last move" title="Highlight the last move" checked={board.lastMove} onchange={(on) => (board.lastMove = on)} />
            </div>
          </div>
          <div class="caption">Board</div>
        </div>
        <div class="group" role="group" aria-label="Appearance">
          <div class="commands">
            <RibbonDropdown size="large" kind="panel" icon="grid-2x2" label="Squares" title="The colours of the board’s squares">
              <div class="swatches"><BoardThemePicker /></div>
            </RibbonDropdown>
            <RibbonDropdown size="large" kind="panel" icon="palette" label="Background" title="What’s around the board">
              <div class="swatches"><BoardBackgroundPicker /></div>
            </RibbonDropdown>
          </div>
          <div class="caption">Appearance</div>
        </div>
      {:else}
        <div class="group" role="group" aria-label="Style">
          <div class="commands">
            <RibbonButton size="large" icon="app-window" label="Modern" title="The board and one panel beside it, like Chess.com and Lichess" aria-pressed={play.style === "modern"} onclick={() => (play.style = "modern")} />
            <RibbonButton size="large" icon="panel-right" label="Classic" title="The ribbon and panes, like Fritz" aria-pressed={play.style === "classic"} onclick={() => (play.style = "classic")} />
          </div>
          <div class="caption">Style</div>
        </div>
        <div class="group" role="group" aria-label="Show">
          <div class="commands">
            <div class="col">
              <RibbonCheck label="Clocks" title="Show the clocks" checked={play.shows("clocks")} onchange={(on) => play.show("clocks", on)} />
              {#if play.style === "classic"}
                <RibbonCheck label="Clocks at the board" title="The players and clocks above and below the board, as in Modern" checked={play.clocksAtBoard} onchange={(on) => (play.clocksAtBoard = on)} />
                <RibbonCheck label="Notation" title="Show the moves" checked={play.shows("notation")} onchange={(on) => play.show("notation", on)} />
              {/if}
            </div>
            <div class="col">
              <RibbonCheck label="Captured pieces" title="Show what each player took" checked={play.shows("captured")} onchange={(on) => play.show("captured", on)} />
              <RibbonCheck label="Status bar" title="Show the line at the bottom" checked={play.shows("status")} onchange={(on) => play.show("status", on)} />
            </div>
          </div>
          <div class="caption">Show</div>
        </div>
        <div class="group" role="group" aria-label="App">
          <div class="commands">
            <RibbonButton size="large" icon="sun-moon" label="Light or dark" title="Switch between light and dark" onclick={switchTheme} />
          </div>
          <div class="caption">App</div>
        </div>
      {/if}
    </div>
  {/if}
</div>

{#if engines}
  <EngineDialog
    onClose={() => {
      engines = false;
      void play.loadEngine();
    }}
  />
{/if}

<style>
  .ribbon {
    position: relative;
    z-index: 10;
    min-width: 0;
    border-bottom: 1px solid var(--rule);
    background: var(--panel);
  }

  .pages {
    display: flex;
    justify-content: space-between;
    height: 28px;
    padding: 0 6px;
  }

  .tablist {
    display: flex;
    min-width: 0;
  }

  .tablist button {
    position: relative;
    height: 28px;
    padding: 0 11px;
    border: 0;
    color: var(--ink-soft);
  }

  .tablist [aria-selected="true"] {
    color: var(--ink);
    font-weight: 600;
  }

  .tablist [aria-selected="true"]::after {
    content: "";
    position: absolute;
    right: 9px;
    bottom: 1px;
    left: 9px;
    height: 2px;
    background: var(--felt);
  }

  /* Wraps rather than scrolls in a narrow window: a scrolling box would clip
     the dropdowns. */
  .groups {
    display: flex;
    flex-wrap: wrap;
    padding: 0 4px;
    background: var(--panel);
  }

  .groups.over {
    position: absolute;
    top: 100%;
    right: 0;
    left: 0;
    border-bottom: 1px solid var(--rule);
    box-shadow: 0 8px 18px color-mix(in srgb, var(--ink) 18%, transparent);
  }

  .group {
    height: 96px;
    padding: 4px 6px 0;
    border-right: 1px solid var(--rule);
  }

  .group:last-child {
    border-right: 0;
  }

  .commands {
    display: flex;
    gap: 2px;
    height: 74px;
  }

  .col {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .caption {
    padding: 1px 0 2px;
    color: var(--ink-soft);
    font-size: 12px;
    line-height: 13px;
    text-align: center;
  }

  .swatches {
    width: 340px;
    padding: 4px 6px;
  }
</style>
