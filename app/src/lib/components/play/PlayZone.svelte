<script lang="ts">
  // The Play zone's window (PLAY-13): one game against the engine in a
  // Modern style (the board and a panel, like Chess.com and Lichess; the
  // default) or a Classic one (panes, like Fritz). Both show the same store
  // and have the same ribbon, where View switches between them.
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { api, errorMessage } from "../../api";
  import { other, paceLabel } from "../../play";
  import { notices } from "../../stores/notify.svelte";
  import { play } from "../../stores/play.svelte";
  import { prefs } from "../../stores/prefs.svelte";
  import { beforeClose } from "../../windowClose";
  import Modal from "../Modal.svelte";
  import ClassicPanes from "./ClassicPanes.svelte";
  import LevelDialog from "./LevelDialog.svelte";
  import ModernPanel from "./ModernPanel.svelte";
  import NewGameForm from "./NewGameForm.svelte";
  import PlayBoard from "./PlayBoard.svelte";
  import PlayerBar from "./PlayerBar.svelte";
  import PlayRibbon from "./PlayRibbon.svelte";

  const classic = $derived(play.style === "classic");
  const panes = $derived((play.shows("clocks") && !play.clocksAtBoard) || play.shows("notation") || play.game !== null);
  const bars = $derived(!classic || play.clocksAtBoard);

  // The board: the largest square between the player bars (keep in step
  // with the CSS below and PlayerBar's height).
  const PAD = 12;
  const BAR = 52 + 6;
  let court: HTMLElement;
  let width = $state(0);
  let height = $state(0);
  let dpr = $state(window.devicePixelRatio || 1);
  const size = $derived.by(() => {
    const fit = Math.min(width - 2 * PAD, height - 2 * PAD - (bars ? 2 * BAR : 0));
    // Whole squares in device pixels, as chessground draws them (fitBoard() in App.svelte).
    return Math.max(160, (Math.floor((fit * dpr) / 8) * 8 + 0.5) / dpr);
  });

  /** Why a game couldn't be saved when the window was to close. */
  let unsaved = $state<string | null>(null);
  async function closeAnyway() {
    await prefs.flush().catch((e) => console.error(e));
    await getCurrentWindow().destroy();
  }

  onMount(() => {
    const stop = play.init();
    // An unfinished game is saved. A save that hangs doesn't hold the window;
    // one that fails asks, as the game would be gone.
    const stopCheck = beforeClose(async () => {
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
    const mine = g.turn === g.player;
    return `${g.turn === "white" ? "White" : "Black"} to move, ${mine ? "your turn" : `${g.engine} is thinking`}. ${paceLabel(g.pace)}${g.clocks.stopped ? ", stopped" : ""}`;
  });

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
            n: () => play.prepare(),
            f: () => play.flip(),
            z: () => !play.settingUp && !play.held && play.game?.moves.length && play.takeBack(),
            y: () => play.open && play.game?.canReplay && play.replay(),
            f1: () => (play.ribbonOpen = !play.ribbonOpen),
          }
        : {
            arrowleft: () => play.goTo(play.ply - 1),
            arrowright: () => play.goTo(play.ply + 1),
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

<div class="zone" class:classic style:--board="{size}px">
  <PlayRibbon />
  <main class:alone={classic && !panes}>
    <section class="court board-background" aria-label="Board" bind:this={court}>
      {#if bars}<PlayerBar side={other(play.orientation)} clock={play.shows("clocks")} />{/if}
      <div class="square"><PlayBoard /></div>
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

{#if unsaved !== null}
  <Modal title="The game isn’t saved" onClose={() => (unsaved = null)}>
    <p>It couldn’t be saved to Played games: {unsaved}. If you close the window now, it’s lost.</p>
    {#snippet actions()}
      <button onclick={closeAnyway}>Close anyway</button>
      <button class="primary" onclick={() => (unsaved = null)}>Keep the window open</button>
    {/snippet}
  </Modal>
{:else if play.dialog === "new"}
  <Modal title="New game" onClose={() => play.back()}>
    <NewGameForm />
    {#snippet actions()}
      <button onclick={() => play.back()}>Cancel</button>
      <button class="primary" disabled={play.starting || !play.engine} onclick={() => play.begin()}>Start game</button>
    {/snippet}
  </Modal>
{:else if play.dialog === "resign"}
  <Modal title="Resign" onClose={() => (play.dialog = null)}>
    <p>Give up this game?</p>
    {#snippet actions()}
      <button onclick={() => (play.dialog = null)}>Keep playing</button>
      <button
        class="primary"
        onclick={() => {
          play.dialog = null;
          void play.resign();
        }}>Resign</button
      >
    {/snippet}
  </Modal>
{:else if play.dialog}
  {#key play.dialog}<LevelDialog kind={play.dialog} />{/key}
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

  .classic main {
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 0;
    padding: 0;
  }

  .classic main.alone {
    grid-template-columns: minmax(0, 1fr);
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
    .classic main {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: minmax(0, 6fr) minmax(0, 5fr);
    }

    .classic main.alone {
      grid-template-rows: minmax(0, 1fr);
    }
  }
</style>
