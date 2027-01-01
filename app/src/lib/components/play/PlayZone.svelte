<script lang="ts">
  // The Play zone's window (PLAY-13): one game against the engine in a
  // Modern style (the board and a panel, like Chess.com and Lichess; the
  // default) or a Classic one (panes, like Fritz). Both show the same store
  // and have the same ribbon, where View switches between them.
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { api, errorMessage } from "../../api";
  import type { IconName } from "../../icons/lucide";
  import { other, paceLabel, turnOf } from "../../play";
  import { whiteChance } from "../../stores/analysis.svelte";
  import { notices } from "../../stores/notify.svelte";
  import { play } from "../../stores/play.svelte";
  import { prefs } from "../../stores/prefs.svelte";
  import { beforeClose } from "../../windowClose";
  import Icon from "../Icon.svelte";
  import Modal from "../Modal.svelte";
  import ClassicPanes from "./ClassicPanes.svelte";
  import CoachDialog from "./CoachDialog.svelte";
  import ModernPanel from "./ModernPanel.svelte";
  import PlayBoard from "./PlayBoard.svelte";
  import PlayerBar from "./PlayerBar.svelte";
  import PlayRibbon from "./PlayRibbon.svelte";
  import ZoneDialogs from "./ZoneDialogs.svelte";

  const classic = $derived(play.style === "classic");
  // The calculation's panel is one of them, whatever the layout.
  const panes = $derived(
    !!play.calc || (play.shows("clocks") && !play.clocksAtBoard) || play.shows("notation") || play.shows("engine") || play.shows("profile"),
  );
  const bars = $derived(!classic || play.clocksAtBoard);

  // The board: the largest square between the player bars (keep in step
  // with the CSS below and PlayerBar's height).
  const PAD = 14;
  const BAR = 56 + 6;
  /** Beside the board: the evaluation in Modern, the lamp in Classic. */
  const SIDE = 26;
  let court: HTMLElement;
  let width = $state(0);
  let height = $state(0);
  let dpr = $state(window.devicePixelRatio || 1);
  const size = $derived.by(() => {
    const fit = Math.min(width - 2 * SIDE, height - 2 * PAD - (bars ? 2 * BAR : 0));
    // Whole squares in device pixels, as chessground draws them (fitBoard() in App.svelte).
    return Math.max(160, (Math.floor((fit * dpr) / 8) * 8 + 0.5) / dpr);
  });

  /** What couldn't be saved when the window was to close. */
  let unsaved = $state<string | null>(null);
  /** Closing would lose the rated game going on: asked first. */
  let leaving = $state(false);
  let leaves = false;
  // Its clock may run out while it asks.
  $effect(() => {
    if (!play.serious) leaving = false;
  });
  async function resignAndClose() {
    leaves = true;
    leaving = false;
    await getCurrentWindow().close();
  }
  async function closeAnyway() {
    await prefs.flush().catch((e) => console.error(e));
    await getCurrentWindow().destroy();
  }

  onMount(() => {
    const stop = play.init();
    // An unfinished game is saved. A save that hangs doesn't hold the window;
    // one that fails asks, as the game would be gone.
    const stopCheck = beforeClose(async () => {
      // The answer is for this game only.
      const answered = leaves;
      leaves = false;
      if (play.serious && !play.game?.rated?.canCancel && !answered) {
        leaving = true;
        return false;
      }
      try {
        await Promise.race([api.playClose(), new Promise((r) => setTimeout(r, 3000))]);
        return true;
      } catch (e) {
        unsaved = errorMessage(e);
        return false;
      }
    });
    const resize = new ResizeObserver(() => {
      [width, height] = [court.clientWidth, court.clientHeight];
      dpr = window.devicePixelRatio || 1;
    });
    resize.observe(court);
    return () => {
      stop();
      stopCheck();
      resize.disconnect();
    };
  });

  const status = $derived.by(() => {
    const g = play.game;
    if (play.settingUp || !g) return play.engine ? `New game against ${play.engine.name}` : "New game";
    if (g.outcome) return `Game over: ${g.outcome.result}`;
    if (g.checking) return "The coach looks at your move";
    if (play.mode !== "play") return `${g.turn === "white" ? "White" : "Black"} to move, ${play.analysing ? "infinite analysis" : "the engine is switched off"}`;
    const mine = g.turn === g.player;
    return `${g.turn === "white" ? "White" : "Black"} to move, ${mine ? "your turn" : `${g.engine} is thinking`}. ${paceLabel(g.pace)}${g.rated ? ", rated" : ""}${g.clocks.stopped ? ", stopped" : ""}`;
  });

  const toMove = $derived(turnOf(play.fen));
  const bar = $derived(!classic && play.analysing && play.shows("bar"));
  const chance = $derived(play.thoughts?.lines[0] ? whiteChance(play.thoughts.lines[0].eval) : 0.5);

  function onKey(e: KeyboardEvent) {
    const t = e.target as HTMLElement | null;
    const typing =
      (t instanceof HTMLInputElement && t.type !== "checkbox") || t instanceof HTMLTextAreaElement || t instanceof HTMLSelectElement;
    if (typing || play.promotion || document.querySelector("[aria-modal='true']")) return;
    const pressed = e.key.toLowerCase();
    // Ctrl+Shift+Z is Ctrl+Y.
    const key = pressed === "z" && e.shiftKey ? "y" : pressed;
    const actions: Record<string, () => unknown> =
      e.ctrlKey || e.metaKey
        ? {
            n: () => play.another(),
            s: () => play.inGame && play.game?.moves.length && play.save(),
            f: () => play.flip(),
            z: () => (play.calc ? play.calcUndo() : play.settingUp ? play.stepBack() : play.canTakeBack && play.takeBack()),
            y: () => play.canReplay && play.replay(),
            f1: () => (play.ribbonOpen = !play.ribbonOpen),
          }
        : {
            f3: () => (play.dialog = "engines"),
            backspace: () => play.calc && play.calcUndo(),
            arrowleft: () => (play.calc ? play.calcStep(-1) : play.settingUp ? play.stepBack() : play.goTo(play.ply - 1)),
            arrowright: () => (play.calc ? play.calcStep(1) : play.goTo(play.ply + 1)),
            home: () => play.goTo(0),
            end: () => play.goTo(Infinity),
          };
    const action = actions[key];
    if (!action || e.altKey) return;
    e.preventDefault();
    action();
  }
</script>

<svelte:window onkeydown={onKey} />

{#snippet quick(icon: IconName, label: string, off: boolean, act: () => unknown)}
  <button aria-label={label} title={label} disabled={off} onclick={act}><Icon name={icon} size={16} /></button>
{/snippet}

<div class="zone" class:classic style:--board="{size}px">
  {#if classic}
    <div class="caption" role="toolbar" aria-label="Quick access">
      {@render quick("save", "Save (Ctrl+S)", !play.inGame || !play.game?.moves.length, () => play.save())}
      {@render quick("undo-2", "Take back (Ctrl+Z)", !play.canTakeBack, () => play.takeBack())}
      {@render quick("redo-2", "Replay move (Ctrl+Y)", !play.canReplay, () => play.replay())}
      {@render quick("arrow-up-down", "Flip board (Ctrl+F)", false, () => play.flip())}
      <span>{play.inGame ? `${play.title}${play.game!.loaded ? "" : `, ${paceLabel(play.game!.pace)}`} · ` : ""}Play zone</span>
    </div>
  {/if}
  <PlayRibbon />
  <main class="layout-{play.layout}" class:alone={classic && !panes}>
    <section class="court board-background" data-board-background={play.table} data-board-theme={play.squares} aria-label="Board" bind:this={court}>
      {#if bars}<PlayerBar side={other(play.orientation)} clock={play.shows("clocks")} />{/if}
      <div class="square">
        <PlayBoard />
        {#if bar}
          <div class="bar" class:flipped={play.orientation === "black"} role="meter" aria-label="Evaluation" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(chance * 100)}>
            <i style:height="{chance * 100}%"></i>
          </div>
        {/if}
        {#if classic && !bars}
          <i class="lamp {toMove}" class:top={toMove !== play.orientation} title="{toMove === 'white' ? 'White' : 'Black'} to move"></i>
        {/if}
      </div>
      {#if bars}<PlayerBar side={play.orientation} clock={play.shows("clocks")} />{/if}
    </section>
    {#if !classic}
      <ModernPanel />
    {:else if panes}
      <ClassicPanes />
    {/if}
  </main>
  {#if play.shows("status")}<footer>{status}</footer>{/if}
</div>

{#if notices.current}
  <div class="toast" class:error={notices.current.kind === "error"} role="status">{notices.current.text}</div>
{/if}

{#if leaving}
  <Modal title="Leave the rated game?" onClose={() => (leaving = false)}>
    <p>If you close the window now, you lose the game and it counts for your rating. The clocks go on.</p>
    {#snippet actions()}
      <button onclick={resignAndClose}>Resign and close</button>
      <button class="primary" onclick={() => (leaving = false)}>Keep playing</button>
    {/snippet}
  </Modal>
{:else if unsaved !== null}
  <Modal title="Close without saving?" onClose={() => (unsaved = null)}>
    <p>{unsaved}. If you close the window now, it’s lost.</p>
    {#snippet actions()}
      <button onclick={closeAnyway}>Close anyway</button>
      <button class="primary" onclick={() => (unsaved = null)}>Keep the window open</button>
    {/snippet}
  </Modal>
{:else if classic && play.inGame && play.game?.ask}
  <CoachDialog />
{:else if play.dialog}
  <ZoneDialogs />
{/if}

<style>
  .zone {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
    height: 100%;
    container-type: inline-size;
  }

  main {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(320px, 390px);
    grid-template-rows: minmax(0, 1fr);
    gap: 10px;
    padding: 10px;
    min-height: 0;
  }

  .zone.classic {
    grid-template-rows: auto auto minmax(0, 1fr) auto;
  }

  .classic main {
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 0;
    padding: 0;
  }

  /* The panes get more room than the board. */
  .classic main.layout-notation,
  .classic main.layout-engine {
    grid-template-columns: minmax(0, 2fr) minmax(0, 3fr);
  }

  .classic main.alone {
    grid-template-columns: minmax(0, 1fr);
  }

  .caption {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 3px 8px;
    background: var(--panel);
  }

  .caption button {
    display: flex;
    padding: 4px 6px;
  }

  .caption span {
    flex: 1;
    overflow: hidden;
    color: var(--ink-soft);
    font-size: 13px;
    text-align: center;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .bar {
    position: absolute;
    top: 0;
    bottom: 0;
    left: -20px;
    width: 12px;
    overflow: hidden;
    border-radius: 3px;
    background: var(--eval-black);
  }

  .bar i {
    position: absolute;
    right: 0;
    bottom: 0;
    left: 0;
    background: var(--eval-white);
    transition: height 0.2s;
  }

  .bar.flipped i {
    top: 0;
    bottom: auto;
  }

  /* Fritz's lamp: by the side to move. */
  .lamp {
    position: absolute;
    right: -20px;
    bottom: 0;
    width: 12px;
    height: 12px;
    border: 1px solid var(--eval-black-ink);
    background: var(--eval-white);
  }

  .lamp.top {
    top: 0;
    bottom: auto;
  }

  .lamp.black {
    background: var(--eval-black);
  }

  .court {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-width: 0;
    min-height: 0;
    border-radius: 8px;
    overflow: hidden;
  }

  .classic .court {
    border-radius: 0;
  }

  .square {
    position: relative;
    flex: none;
    width: var(--board);
    height: var(--board);
  }

  footer {
    padding: 3px 10px;
    border-top: 1px solid var(--rule);
    background: var(--panel);
    color: var(--ink-soft);
    font-size: 13px;
  }

  .toast {
    position: fixed;
    top: 40px;
    left: 50%;
    z-index: 120;
    max-width: 80vw;
    padding: 7px 14px;
    border-radius: 5px;
    background: var(--ink);
    color: var(--paper);
    translate: -50% 0;
    pointer-events: none;
  }

  .toast.error {
    background: var(--danger);
  }

  /* Narrow windows: the panel goes under the board. */
  @container (max-width: 760px) {
    main,
    .classic main,
    .classic main.layout-notation,
    .classic main.layout-engine {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: minmax(0, 6fr) minmax(0, 5fr);
    }

    .classic main.alone {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: minmax(0, 1fr);
    }
  }
</style>
