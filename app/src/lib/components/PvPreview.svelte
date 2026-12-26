<script lang="ts">
  // ENG-06: the small board that follows the pointer (or the keyboard focus)
  // over a move of an engine line: the position after that move. It's a
  // view-only board of its own, apart from the main board, and it never takes
  // pointer events, so it can't get between the pointer and the move.
  import { onMount } from "svelte";
  import { Chessground } from "@lichess-org/chessground";
  import type { Api } from "@lichess-org/chessground/api";
  import type { Key } from "@lichess-org/chessground/types";
  import { placeUnder } from "../popover";
  import type { PvStep } from "../pvPosition";

  let {
    step,
    anchor,
    orientation,
    label,
    tick = 0,
  }: { step: PvStep; anchor: HTMLElement; orientation: "white" | "black"; label: string; tick?: number } = $props();

  const SIZE = 176;

  let box: HTMLDivElement;
  let el: HTMLDivElement;
  let cg: Api | undefined = $state();
  let pos = $state<{ left: number; top: number } | null>(null);

  onMount(() => {
    cg = Chessground(el, {
      viewOnly: true,
      coordinates: false,
      animation: { enabled: false },
      highlight: { lastMove: true, check: false },
      drawable: { enabled: false, visible: false },
    });
    return () => cg?.destroy();
  });

  $effect(() => {
    cg?.set({ fen: step.fen, orientation, lastMove: step.lastMove as Key[] | undefined });
  });

  // Under the move, or above it with no room below; inside the window.
  $effect(() => {
    void step;
    void tick; // a scroll moved the anchor
    pos = anchor.isConnected ? placeUnder(anchor, box) : null;
  });
</script>

<div
  class="pv-preview"
  bind:this={box}
  aria-hidden="true"
  data-pv-preview={label}
  style:left="{pos?.left ?? 0}px"
  style:top="{pos?.top ?? 0}px"
  style:visibility={pos ? "visible" : "hidden"}
  style:--size="{SIZE}px"
>
  <div class="board chessboard" bind:this={el}></div>
</div>

<style>
  .pv-preview {
    position: fixed;
    z-index: 60;
    padding: 4px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--panel);
    box-shadow: 0 6px 18px rgb(0 0 0 / 0.28);
    pointer-events: none;
  }

  .board {
    width: var(--size);
    height: var(--size);
  }
</style>
