<script lang="ts">
  // A small board to choose where a new game starts, in Classic's dialogs:
  // both sides' pieces move, and nobody answers.
  import { onMount } from "svelte";
  import { Chessground } from "@lichess-org/chessground";
  import type { Api } from "@lichess-org/chessground/api";
  import type { Key } from "@lichess-org/chessground/types";
  import { turnOf } from "../../play";
  import { play } from "../../stores/play.svelte";
  import PromotionPicker from "../PromotionPicker.svelte";

  let el: HTMLDivElement;
  let cg: Api | undefined = $state();

  onMount(() => {
    cg = Chessground(el, {
      animation: { enabled: true, duration: 160 },
      premovable: { enabled: false },
      drawable: { enabled: false },
      movable: { free: false, events: { after: (orig, dest) => void play.place(orig, dest) } },
    });
    return () => cg?.destroy();
  });

  $effect(() => {
    void play.redraw;
    const [fen, last] = [play.startFen, play.start?.moves.at(-1)];
    const dests = new Map(Object.entries(play.startDests) as [Key, Key[]][]);
    cg?.set({
      fen,
      orientation: play.startSide,
      turnColor: turnOf(fen),
      lastMove: last ? ([last.slice(0, 2), last.slice(2, 4)] as Key[]) : undefined,
      movable: { color: dests.size ? turnOf(fen) : undefined, dests },
    });
  });
</script>

<div class="wrap">
  <div class="chessboard" data-board-theme={play.squares} bind:this={el}></div>
  {#if play.promotion}
    <PromotionPicker color={turnOf(play.startFen)} onPick={(role) => play.promoteStart(role)} />
  {/if}
</div>

<style>
  .wrap {
    position: relative;
    width: 320px;
    height: 320px;
    max-width: 100%;
  }

  .chessboard {
    width: 320px;
    height: 320px;
  }
</style>
