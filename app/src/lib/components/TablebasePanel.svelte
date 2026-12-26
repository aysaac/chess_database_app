<script lang="ts">
  // The Tablebase panel tab (NET-07): what Lichess's online tablebase says
  // of the position on the board (7 pieces or fewer) and of each legal
  // move, from the point of view of the side that moves.
  import { figurine } from "../format";
  import type { TbCategoryDto } from "../bindings/TbCategoryDto";
  import { game } from "../stores/game.svelte";
  import { panels } from "../stores/panels.svelte";
  import { tablebase } from "../stores/tablebase.svelte";

  // Only while the tab is showing (UI-19): look up when it's shown, then
  // again when the position changes. The wait lets a quick run through
  // moves settle before anything is asked.
  // The position as a string of its own: a new view of the same position
  // (any update of the game) must not restart the wait.
  const fen = $derived(game.view?.fen);
  $effect(() => {
    if (!panels.isShowing("tablebase")) return;
    void fen;
    const t = setTimeout(() => tablebase.refresh(), 200);
    return () => clearTimeout(t);
  });

  const data = $derived(tablebase.current);
  const position = $derived(data?.position ?? null);
  /** Whether the game goes on: distances mean nothing once it's mated, stalemated or can't be won. */
  const ongoing = $derived(!(position?.checkmate || position?.stalemate || position?.insufficientMaterial));
  const side = $derived(game.view?.fen.split(" ")[1] === "b" ? "Black" : "White");

  const LABELS: Record<TbCategoryDto, string> = {
    win: "Win",
    cursedWin: "Cursed win",
    draw: "Draw",
    blessedLoss: "Blessed loss",
    loss: "Loss",
    maybeWin: "Win or draw",
    maybeLoss: "Loss or draw",
    unknown: "Unknown",
  };
  const HINTS: Record<TbCategoryDto, string> = {
    win: "Won with best play",
    cursedWin: "Won, but the 50-move rule makes it a draw",
    draw: "Drawn",
    blessedLoss: "Lost, but the 50-move rule saves it",
    loss: "Lost with best play",
    maybeWin: "Won or drawn, depending on the 50-move counter",
    maybeLoss: "Lost or drawn, depending on the 50-move counter",
    unknown: "The tablebase has no result",
  };
  const kind = (c: TbCategoryDto) =>
    c === "win" || c === "maybeWin" ? "good" : c === "loss" || c === "maybeLoss" ? "bad" : "level";

  /** Plies as the panel shows them: "15", or "-15" when the mover loses; "–" when unknown. */
  const plies = (n: number | null) => (n === null ? "–" : String(n));
  const dist = (n: number | null, rounded = false) =>
    n === null || n === 0 ? "" : `${rounded ? "≈" : ""}${Math.abs(n)}`;
</script>

<div class="tb">
  {#if tablebase.failure}
    <p class="note" role="alert">
      {tablebase.failure.message}
      {#if tablebase.canRetry}
        <button onclick={() => tablebase.retry()}>Try again</button>
      {/if}
    </p>
  {:else if data && !position}
    <p class="note">
      The tablebase covers positions with up to {data.maxPieces} pieces, kings included; this one has {data.pieces}.
    </p>
  {:else if data && position}
    <header>
      <span class="verdict {kind(position.category)}" title={HINTS[position.category]}>
        {#if position.checkmate}
          Checkmate
        {:else if position.stalemate}
          Stalemate
        {:else if position.insufficientMaterial}
          Insufficient material
        {:else}
          {LABELS[position.category]} for {side}
        {/if}
      </span>
      {#if ongoing && position.dtz !== null && position.category !== "draw"}
        <span
          class="num"
          title={position.dtzRounded
            ? "About this many plies to the next capture or pawn move (DTZ); the server only has a rounded figure"
            : "Plies to the next capture or pawn move (DTZ)"}>DTZ {position.dtzRounded ? "≈" : ""}{Math.abs(position.dtz)}</span
        >
      {/if}
      {#if ongoing && position.dtm !== null && position.category !== "draw" && position.dtm !== 0}
        <span class="num" title="Plies to mate with best play (DTM)">DTM {Math.abs(position.dtm)}</span>
      {/if}
    </header>
    {#if position.moves.length}
      <div class="scroll">
        <table class="stats-table">
          <thead>
            <tr>
              <th scope="col">Move</th>
              <th scope="col">Result</th>
              <th scope="col" class="num" title="Plies to the next capture or pawn move">DTZ</th>
              <th scope="col" class="num" title="Plies to mate with best play">DTM</th>
            </tr>
          </thead>
          <tbody>
            {#each position.moves as m (m.uci)}
              <tr>
                <td>
                  <button class="move" title="Play {m.san}" onclick={() => tablebase.play(m.uci)}
                    >{figurine(m.san)}</button
                  >
                </td>
                <td class="result {kind(m.category)}" title={HINTS[m.category]}>{LABELS[m.category]}</td>
                {#if m.checkmate}
                  <td class="num"></td>
                  <td class="num mate" title="This move mates">Mate</td>
                {:else}
                  <td class="num" title={plies(m.dtz)}>{dist(m.dtz, m.dtzRounded)}</td>
                  <td class="num" title={plies(m.dtm)}>{dist(m.dtm)}</td>
                {/if}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  {:else}
    <!-- Nothing yet: a lookup is about to start (or is waiting for the server). -->
    <p class="note">Asking the tablebase…</p>
  {/if}
</div>

<style>
  .tb {
    display: flex;
    flex-direction: column;
    height: 100%;
    font-size: 13px;
  }

  header {
    display: flex;
    align-items: baseline;
    gap: 12px;
    padding: 5px 10px 4px 14px;
    background: var(--panel);
    border-bottom: 1px solid var(--rule);
  }

  .verdict {
    flex: 1;
    min-width: 0;
    font-weight: 600;
  }

  .good {
    color: var(--felt);
    font-weight: 600;
  }

  .bad {
    color: var(--danger);
  }

  .level {
    color: var(--ink-soft);
  }

  .mate {
    font-weight: 600;
  }

  .num {
    font-variant-numeric: tabular-nums;
    text-align: right;
    white-space: nowrap;
  }

  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 10px 0 14px;
  }

  .note {
    margin: 10px 14px;
    color: var(--ink-soft);
  }

  .note button {
    margin-left: 8px;
    padding: 1px 9px;
    border-color: var(--rule);
  }
</style>
