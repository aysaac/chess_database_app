<script lang="ts">
  // The Play zone's board (PLAY-13). Either side's pieces move while a game
  // is on: moving one of the engine's takes over its side (PLAY-14).
  import { onMount } from "svelte";
  import { Chessground } from "@lichess-org/chessground";
  import type { Api } from "@lichess-org/chessground/api";
  import type { Key } from "@lichess-org/chessground/types";
  import { board as boardPrefs } from "../../stores/board.svelte";
  import { play } from "../../stores/play.svelte";
  import PromotionPicker from "../PromotionPicker.svelte";

  let el: HTMLDivElement;
  let cg: Api | undefined = $state();

  onMount(() => {
    cg = Chessground(el, {
      animation: { enabled: true, duration: 160 },
      premovable: { enabled: false },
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
    if (!cg || play.game?.checking) return;
    const fen = play.fen;
    const turn = fen.split(" ")[1] === "b" ? "black" : "white";
    const last = play.lastMove;
    const dests = new Map<Key, Key[]>();
    if (play.canMove) {
      for (const [from, to] of Object.entries(play.game!.dests)) dests.set(from as Key, (to ?? []) as Key[]);
    }
    const shown = play.ply ? play.game?.moves[play.ply - 1] : undefined;
    cg.set({
      fen,
      orientation: play.orientation,
      turnColor: turn,
      lastMove: last ? ([last.slice(0, 2), last.slice(2, 4)] as Key[]) : undefined,
      check: !play.settingUp && !play.game?.ask && !!shown?.check,
      movable: { color: play.canMove ? turn : undefined, dests },
    });
  });

  $effect(() => {
    cg?.setAutoShapes(play.live ? play.shapes : []);
  });

  // Coordinates are drawn once, so they need a redraw.
  $effect(() => {
    const { coordinates, legalMoves: showDests, lastMove } = boardPrefs;
    if (!cg) return;
    cg.set({ coordinates, movable: { showDests }, highlight: { lastMove, check: true } });
    cg.redrawAll();
  });
</script>

<div class="board chessboard" bind:this={el}></div>
{#if play.promotion}
  <PromotionPicker color={play.game?.turn === "black" ? "black" : "white"} onPick={(role) => play.promote(role)} />
{/if}

<style>
  .board {
    width: 100%;
    height: 100%;
  }
</style>
