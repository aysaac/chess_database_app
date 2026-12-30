<script lang="ts">
  // A small board that only shows a position.
  import { onMount } from "svelte";
  import { Chessground } from "@lichess-org/chessground";
  import { turnOf } from "../../play";
  import { play } from "../../stores/play.svelte";

  let { fen }: { fen: string } = $props();
  let el: HTMLDivElement;

  onMount(() => {
    const cg = Chessground(el, { fen, orientation: turnOf(fen), viewOnly: true, coordinates: false });
    return () => cg.destroy();
  });
</script>

<div class="chessboard" data-board-theme={play.squares} bind:this={el}></div>

<style>
  div {
    flex: none;
    width: 208px;
    height: 208px;
  }
</style>
