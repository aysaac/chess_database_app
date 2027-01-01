<script lang="ts">
  // The Play zone's board (PLAY-13). Either side's pieces move while a game
  // is on: moving one of the engine's takes over its side (PLAY-14). Before
  // a game they set up where it starts, and nobody answers.
  import { onMount } from "svelte";
  import { Chessground } from "@lichess-org/chessground";
  import type { Api } from "@lichess-org/chessground/api";
  import type { DrawShape } from "@lichess-org/chessground/draw";
  import type { Key } from "@lichess-org/chessground/types";
  import { board as boardPrefs } from "../../stores/board.svelte";
  import { turnOf } from "../../play";
  import { play } from "../../stores/play.svelte";
  import PromotionPicker from "../PromotionPicker.svelte";

  let el: HTMLDivElement;
  let cg: Api | undefined = $state();

  onMount(() => {
    cg = Chessground(el, {
      animation: { enabled: true, duration: 160 },
      premovable: { enabled: false },
      // Or a board redrawn while calculating, which doesn't draw, has the webview's menu.
      disableContextMenu: true,
      movable: { free: false, events: { after: (orig, dest) => void play.move(orig, dest) } },
    });
    const resize = new ResizeObserver(() => cg?.redrawAll());
    resize.observe(el);
    return () => {
      resize.disconnect();
      cg?.destroy();
    };
  });

  $effect(() => {
    void play.redraw;
    // While the coach looks at a move, the piece stays where it was put.
    if (!cg || (play.inGame && play.game!.checking)) return;
    const calc = play.calc;
    if (calc) {
      // The pieces stand still; the squares are taken by `down` and `up`.
      cg.cancelMove();
      cg.set({
        fen: play.peeking ? calc.board : calc.start,
        orientation: play.orientation,
        lastMove: undefined,
        check: false,
        movable: { color: undefined, dests: new Map() },
        drawable: { enabled: false },
      });
      return;
    }
    const turn = turnOf(play.fen);
    const last = play.lastMove;
    const dests = new Map(Object.entries(play.dests) as [Key, Key[]][]);
    cg.set({
      fen: play.fen,
      orientation: play.orientation,
      turnColor: turn,
      lastMove: last ? ([last.slice(0, 2), last.slice(2, 4)] as Key[]) : undefined,
      check: play.check,
      movable: { color: dests.size ? turn : undefined, dests },
      drawable: { enabled: true },
    });
  });

  $effect(() => {
    const calc = play.calc;
    if (calc) {
      // The move just entered: green for the side that starts, red for the other.
      const last = calc.steps.find((s) => s.id === calc.at);
      const shapes: DrawShape[] = [];
      if (last) {
        const brush = last.white === calc.steps[0].white ? "green" : "red";
        shapes.push({ orig: last.uci.slice(0, 2) as Key, dest: last.uci.slice(2, 4) as Key, brush });
      }
      if (play.picked) shapes.push({ orig: play.picked as Key, brush: "blue" });
      cg?.setAutoShapes(shapes);
    }
    else cg?.setAutoShapes(play.live ? play.shapes : []);
  });

  // Calculating (TRN-08), a move is its two squares, clicked or dragged over,
  // whatever stands there: the pieces may have moved in the player's mind.
  const keyAt = (e: PointerEvent) => (el.contains(e.target as Node) ? cg?.getKeyAtDomPos([e.clientX, e.clientY]) : undefined);
  let pressed: string | null = null;
  function down(e: PointerEvent) {
    if (!play.calc || play.promotion) return;
    const key = keyAt(e);
    if (e.button === 2 && key) return play.peek(true);
    if (e.button !== 0 || !key || play.peeking) return;
    const from = play.picked;
    if (from) {
      play.picked = null;
      if (from !== key) void play.calcMove(from, key);
    } else {
      play.picked = pressed = key;
    }
  }
  function up(e: PointerEvent) {
    if (e.button === 2) return play.peek(false);
    const from = pressed;
    pressed = null;
    const key = play.calc && from && keyAt(e);
    if (key && key !== from && play.picked === from) void play.calcMove(from, key);
  }

  // Coordinates are drawn once, so they need a redraw.
  $effect(() => {
    const { coordinates, legalMoves: showDests, lastMove } = boardPrefs;
    if (!cg) return;
    cg.set({ coordinates, movable: { showDests }, highlight: { lastMove, check: true } });
    cg.redrawAll();
  });
</script>

<svelte:window onpointerdown={down} onpointerup={up} onpointercancel={() => play.peek(false)} onblur={() => play.peek(false)} />
<div class="board chessboard" bind:this={el}></div>
{#if play.promotion && !(play.settingUp && play.dialog)}
  <PromotionPicker color={play.calc ? (play.promotion.dest[1] === "8" ? "white" : "black") : turnOf(play.fen)} onPick={(role) => play.promote(role)} />
{/if}

<style>
  .board {
    width: 100%;
    height: 100%;
  }
</style>
