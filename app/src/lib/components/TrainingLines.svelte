<script lang="ts">
  import type { NotationMoveDto } from "../bindings/NotationMoveDto";
  import { figurine } from "../format";
  import { training } from "../stores/training.svelte";
  import TrainingLines from "./TrainingLines.svelte";

  // The lines tried out while a training waits (TRN-03): a click on a move
  // goes on from there. They have no comments or symbols, unlike the
  // game's (NotationLine.svelte).
  let { moves, paren = false }: { moves: NotationMoveDto[]; paren?: boolean } = $props();

  const numbered = (i: number) => moves[i].white || i === 0 || moves[i - 1].variations.length > 0;
</script>

<!-- No whitespace between nodes, so parentheses hug their moves. -->
{#if paren}({/if}{#each moves as m, i (m.id)}<button
    class="move"
    class:current={training.state?.lineCursor === m.id}
    onclick={() => training.gotoLine(m.id)}
    >{#if numbered(i)}<span class="number">{m.moveNumber}{m.white ? "." : "…"}</span>{/if}{figurine(m.san)}</button
  >{#each m.variations as line (line[0].id)}{" "}<TrainingLines moves={line} paren />{/each}{#if i < moves.length - 1}{" "}{/if}{/each}{#if paren}){/if}

<style>
  .move {
    display: inline;
    padding: 1px 3px;
    border: 0;
    border-radius: 3px;
    font: inherit;
  }

  .move.current {
    background: var(--felt);
    color: var(--paper);
  }

  .number {
    margin-right: 2px;
    color: var(--ink-soft);
  }

  .current .number {
    color: inherit;
  }
</style>
