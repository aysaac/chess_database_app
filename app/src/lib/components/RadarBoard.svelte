<script lang="ts">
  // The radar board of replay training (TRN-03): a small, view-only board
  // with a position a few moves on. It marks no last move, which would give
  // too much away.
  import { onMount } from "svelte";
  import { Chessground } from "@lichess-org/chessground";
  import type { Api } from "@lichess-org/chessground/api";
  import { game } from "../stores/game.svelte";

  let { fen }: { fen: string } = $props();

  const MIN = 120;
  const MAX = 220;
  let area: HTMLDivElement;
  let el: HTMLDivElement;
  let cg: Api | undefined = $state();
  let size = $state(MIN);

  onMount(() => {
    cg = Chessground(el, {
      viewOnly: true,
      coordinates: false,
      animation: { enabled: false },
      drawable: { enabled: false, visible: false },
    });
    let frame = 0;
    const fit = () => {
      // Whole squares in device pixels, like the other boards.
      const dpr = window.devicePixelRatio || 1;
      size = Math.max(MIN, (Math.floor((Math.min(MAX, area.clientWidth) * dpr) / 8) * 8 + 0.5) / dpr);
      cg?.redrawAll();
    };
    // In the next frame: the new size changes the observed area's height.
    const resize = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(fit);
    });
    resize.observe(area);
    resize.observe(el);
    return () => {
      cancelAnimationFrame(frame);
      resize.disconnect();
      cg?.destroy();
    };
  });

  $effect(() => {
    cg?.set({ fen, orientation: game.orientation });
  });
</script>

<div class="area" bind:this={area} style:--radar="{size}px">
  <div class="board chessboard" role="img" aria-label="Radar board: the position a few moves later" bind:this={el}></div>
</div>

<style>
  .area {
    display: flex;
    justify-content: center;
    width: 100%;
  }

  .board {
    width: var(--radar);
    height: var(--radar);
    flex: none;
  }
</style>
