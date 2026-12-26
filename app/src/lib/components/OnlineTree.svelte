<script lang="ts">
  // The Reference tab reading an online tree (OPEN-02): the moves played in
  // the position on the board in Lichess's masters database or in the rated
  // games of its players (of chosen time controls and ratings), and a few of
  // the strongest games with the mini board. The tab's header picks the
  // source (ReferencePanel.svelte).
  import { untrack } from "svelte";
  import { filtersLabel, RATINGS, ratingLabel, SPEEDS, toggled } from "../explorer";
  import { figurine } from "../format";
  import { explorer } from "../stores/explorer.svelte";
  import { game } from "../stores/game.svelte";
  import { lichess } from "../stores/lichess.svelte";
  import { sentence, speedLabel } from "../online";
  import { reference } from "../stores/reference.svelte";
  import LichessAccount from "./LichessAccount.svelte";
  import MiniBoard from "./MiniBoard.svelte";
  import OnlineGames from "./OnlineGames.svelte";
  import StatsCells from "./StatsCells.svelte";
  import StatsHead from "./StatsHead.svelte";

  // Derived, so what they're read from can change without a change of theirs
  // (a dragged divider makes a new layout at every step).
  const showing = $derived(explorer.showing);
  const asked = $derived(explorer.asked);
  const fen = $derived(game.view?.fen);

  // Only while it's on screen, like the rest of the tab. Rust waits a
  // little before it asks Lichess, so stepping through a game asks only for
  // where it stops.
  $effect(() => {
    if (!showing) return;
    void fen;
    void game.view?.session;
    void asked;
    void lichess.account;
    const t = setTimeout(() => explorer.refresh(), 60);
    return () => clearTimeout(t);
  });

  // Hidden, or the tab went back to a database.
  $effect(() => {
    if (showing) return () => untrack(() => explorer.hide());
  });

  $effect(() => {
    void fen;
    untrack(() => explorer.clearSelection());
  });

  const data = $derived(explorer.current ?? explorer.stale);
  const stale = $derived(!explorer.current && !!data);
  const problem = $derived(explorer.current ? null : explorer.problem);
  const filters = $derived(explorer.filters);
</script>

{#if explorer.source === "lichess"}
  <details class="filters">
    <summary title="Choose which games of Lichess's players count">{filtersLabel(filters)}</summary>
    <div class="choices" role="group" aria-label="Time controls">
      {#each SPEEDS as s (s)}
        <label
          ><input
            type="checkbox"
            checked={filters.speeds.includes(s)}
            disabled={filters.speeds.length === 1 && filters.speeds[0] === s}
            onchange={() => (explorer.filters = { ...filters, speeds: toggled(SPEEDS, filters.speeds, s) })}
          />
          {speedLabel("lichess", s)}</label
        >
      {/each}
    </div>
    <div class="choices" role="group" aria-label="Average rating of the players">
      {#each RATINGS as r (r)}
        <label
          ><input
            type="checkbox"
            checked={filters.ratings.includes(r)}
            disabled={filters.ratings.length === 1 && filters.ratings[0] === r}
            onchange={() => (explorer.filters = { ...filters, ratings: toggled(RATINGS, filters.ratings, r) })}
          />
          {ratingLabel(r)}</label
        >
      {/each}
    </div>
  </details>
{/if}

{#if !game.view}
  <p class="note">Open a game or a position to see what was played there.</p>
{:else if problem?.kind === "login"}
  <div class="login">
    <LichessAccount why="Lichess shows its opening explorer only to users who are logged in." />
  </div>
{:else if problem?.kind === "wait"}
  <p class="note" role="status">
    Lichess has had too many requests from this computer for now. Asking again in {problem.seconds}
    {problem.seconds === 1 ? "second" : "seconds"}.
  </p>
{:else if problem?.kind === "error"}
  <p class="note" role="alert">
    {sentence(problem.message)}
    <button class="link" disabled={explorer.loading} onclick={() => explorer.refresh(true)}>Try again</button>
  </p>
{:else if data && data.total.games === 0}
  <p class="note" class:stale>
    {explorer.source === "masters"
      ? "No game in the masters database reaches this position."
      : "No game of these time controls and ratings reaches this position."}
  </p>
{:else if data}
  <div class="tree" class:stale aria-busy={stale}>
    <section class="moves" aria-label="Moves" inert={stale}>
      <table class="stats-table online-moves">
        <thead>
          <tr>
            <th scope="col">Move</th>
            <StatsHead year={false} />
            <th scope="col" class="opening">Opening</th>
          </tr>
        </thead>
        <tbody>
          {#each data.moves as m (m.uci)}
            <tr>
              <td>
                <button class="move" title="Play {m.san}" onclick={() => reference.play(m.uci!)}
                  >{figurine(m.san!)}</button
                >
              </td>
              <StatsCells row={m} year={false} />
              <td class="opening" title={m.opening?.name}
                >{#if m.opening}{m.opening.eco} {m.opening.name}{/if}</td
              >
            </tr>
          {/each}
        </tbody>
        <tfoot>
          <tr>
            <th scope="row">Total</th>
            <StatsCells row={data.total} year={false} />
            <td></td>
          </tr>
        </tfoot>
      </table>
    </section>
    <section class="bottom" aria-label="Top games and mini board">
      <div class="games-cell" inert={stale}><OnlineGames games={data.topGames} /></div>
      <div class="mini-cell"><MiniBoard store={reference} /></div>
    </section>
  </div>
{:else if explorer.loading}
  <p class="note">Asking Lichess about the position…</p>
{/if}

<style>
  .filters {
    padding: 4px 14px;
    border-bottom: 1px solid var(--rule);
    color: var(--ink-soft);
  }

  .filters summary {
    cursor: pointer;
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 12px;
    padding: 4px 0;
    color: var(--ink);
  }

  .choices label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
  }

  .note {
    margin: 10px 14px;
    color: var(--ink-soft);
  }

  .login {
    margin: 10px 14px;
  }

  .link {
    padding: 0;
    color: var(--felt);
    text-decoration: underline;
  }

  .tree {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  /* The last position's tree, until this one's arrives. */
  .stale :is(.moves, .games-cell),
  .note.stale {
    opacity: 0.55;
  }

  .moves {
    flex: 0 1 auto;
    max-height: 55%;
    min-height: 0;
    overflow-y: auto;
    padding: 0 10px 0 14px;
    border-bottom: 1px solid var(--rule);
  }

  /* As in the moves of a database (ReferenceMoves.svelte): a set width for
     the bar, and the names take what's left. */
  .online-moves :global(.bar-col) {
    width: 120px;
    min-width: 120px;
  }

  .online-moves .opening {
    width: 100%;
    max-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--ink-soft);
  }

  .bottom {
    flex: 1 1 0;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) clamp(200px, 38%, 312px);
  }

  .games-cell,
  .mini-cell {
    min-width: 0;
    min-height: 0;
  }

  .mini-cell {
    border-left: 1px solid var(--rule);
  }

  /* Narrow (a thin side): no bar, and the mini board under the games. */
  @container reference (width < 560px) {
    .online-moves :global(.bar-col) {
      display: none;
    }

    .bottom {
      display: flex;
      flex-direction: column;
      overflow-y: auto;
    }

    .games-cell {
      flex: 1 0 140px;
    }

    .mini-cell {
      flex: none;
      height: calc(min(280px, 100cqw - 24px) + 78px);
      border-left: 0;
      border-top: 1px solid var(--rule);
    }
  }
</style>
