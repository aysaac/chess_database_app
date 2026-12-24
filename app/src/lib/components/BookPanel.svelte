<script lang="ts">
  // The Book panel tab (IO-06): what a Polyglot opening book plays in the
  // position on the board, and how often.
  import { figurine, formatCount } from "../format";
  import { book } from "../stores/book.svelte";
  import { game } from "../stores/game.svelte";
  import { panels } from "../stores/panels.svelte";

  // Only while the tab is showing (UI-19): look up when it's shown, then
  // again when the position or the book changes.
  $effect(() => {
    if (!panels.isShowing("book")) return;
    void game.view?.fen;
    void game.view?.session;
    void book.source;
    const t = setTimeout(() => book.refresh(), 30);
    return () => clearTimeout(t);
  });

  const data = $derived(book.current);

  function percent(share: number): string {
    return share > 0 && share < 0.01 ? "<1%" : `${Math.round(share * 100)}%`;
  }
</script>

<div class="book">
  <header>
    <span class="name" title={book.path}>{book.name ?? "No book open"}</span>
    <button title="Open a Polyglot opening book (.bin)" onclick={() => book.openDialog()}>Open book…</button>
    {#if book.path}
      <button title="Stop showing this book; the file stays" onclick={() => book.close()}>Close book</button>
    {/if}
  </header>

  {#if !book.path}
    <p class="note">
      Open a Polyglot opening book (.bin) to see the moves it plays here, or build one from the open database
      with Build book… in the ribbon's Database group.
    </p>
  {:else if book.error}
    <p class="note" role="alert">{book.error}. Open another book, or close this one.</p>
  {:else if data && !data.moves.length}
    <p class="note">The book has no move for this position.</p>
  {:else if data}
    <div class="scroll">
      <table class="stats-table">
        <thead>
          <tr>
            <th scope="col">Move</th>
            <th scope="col" class="num" title="How often the book plays the move">Played</th>
            <th scope="col" class="bar-col"></th>
            <th scope="col" class="num" title="The move's weight in the book: its part of the total is how often it's played"
              >Weight</th
            >
          </tr>
        </thead>
        <tbody>
          {#each data.moves as m (m.uci)}
            <tr>
              <td>
                <button class="move" title="Play {m.san}" onclick={() => book.play(m.uci)}>{figurine(m.san)}</button>
              </td>
              <td class="num">{percent(m.share)}</td>
              <td class="bar-col"><span class="share" style:width="{m.share * 100}%"></span></td>
              <td class="num">{formatCount(m.weight)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</div>

<style>
  .book {
    display: flex;
    flex-direction: column;
    height: 100%;
    font-size: 13px;
  }

  header {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 5px 10px 4px 14px;
    background: var(--panel);
    border-bottom: 1px solid var(--rule);
  }

  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink-soft);
  }

  header button {
    flex: none;
    padding: 1px 9px;
    border-color: var(--rule);
  }

  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 10px 0 14px;
  }

  .share {
    display: block;
    height: 8px;
    border-radius: 2px;
    background: var(--brass);
  }

  .note {
    margin: 10px 14px;
    color: var(--ink-soft);
  }
</style>
