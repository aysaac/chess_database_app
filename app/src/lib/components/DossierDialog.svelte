<script lang="ts">
  // A player's dossier (REF-01): results with each colour, the score by year
  // and the opponents (Overview), what they play and meet with each colour
  // (Openings: the moves, the top games and the mini board of the Reference
  // tab, on a tree of its own), and their best wins. Opened from a player's
  // name in the game header, the game list's menu and the Players list.
  import { tick, untrack } from "svelte";
  import { bestGamesTitle, dossierSummary, opponentsTitle } from "../dossier";
  import { figurine, formatCount } from "../format";
  import { db } from "../stores/db.svelte";
  import { dossier, type DossierView } from "../stores/dossier.svelte";
  import { jobs } from "../stores/jobs.svelte";
  import { panels } from "../stores/panels.svelte";
  import { moveLabel } from "../stores/mini.svelte";
  import DossierScore from "./DossierScore.svelte";
  import MiniBoard from "./MiniBoard.svelte";
  import Modal from "./Modal.svelte";
  import StatsCells from "./StatsCells.svelte";
  import StatsHead from "./StatsHead.svelte";
  import TopGames from "./TopGames.svelte";

  const VIEWS: { id: DossierView; label: string }[] = [
    { id: "overview", label: "Overview" },
    { id: "openings", label: "Openings" },
    { id: "best", label: "Best games" },
  ];

  let root = $state<HTMLDivElement>();

  const data = $derived(dossier.data);
  const tree = $derived(dossier.tree);
  const line = $derived(tree?.path.slice(1) ?? []);
  const name = $derived(dossier.target?.name ?? "");
  const job = $derived(jobs.running.find((j) => j.id === dossier.job) ?? null);
  const progress = $derived(job && job.total > 0 ? Math.floor((job.done / job.total) * 100) : 0);
  const inList = $derived(!!data && db.info?.handle === dossier.target?.handle);

  // What was clicked may be gone after a move or another player: the focus
  // stays in the dialog, so Escape still closes it.
  $effect(() => {
    void tree;
    void data;
    void dossier.error;
    void tick().then(() => {
      const at = document.activeElement;
      if (!at || at === document.body) root?.focus();
    });
  });

  // The list says the database's games may have changed.
  let version = db.listVersion;
  $effect(() => {
    if (db.listVersion === version) return;
    version = db.listVersion;
    untrack(() => dossier.refresh());
  });

  // The player's games in the game list, brought forward as the cross-table does.
  async function showGames() {
    dossier.close();
    await db.showPlayerGames(name);
    panels.show("games");
    const group = panels.groupOf("games");
    if (group?.collapsed) panels.restore(group.id);
  }
</script>

<Modal title={name} onClose={() => dossier.close()} width="1080px">
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div class="dossier" tabindex="-1" bind:this={root}>
    <div class="bar">
      {#if dossier.back.length}
        <button class="outlined" onclick={() => dossier.goBack()}>Back to {dossier.back.at(-1)?.target.name}</button>
      {/if}
      <p class="summary">
        {data ? dossierSummary(data) : ""}
        {#if data && dossier.outdated}
          <span class="outdated" role="status">
            · May be out of date. <button class="link" onclick={() => dossier.reload()}>Update</button>
          </span>
        {/if}
      </p>
      {#if data?.all.games}
        <div class="views" role="group" aria-label="Show">
          {#each VIEWS as v (v.id)}
            <button aria-pressed={dossier.view === v.id} onclick={() => dossier.setView(v.id)}>{v.label}</button>
          {/each}
        </div>
      {/if}
    </div>

    <div class="body" class:stale={dossier.settling} inert={dossier.settling}>
      {#if dossier.error}
        <p class="message" role="alert">
          {dossier.error}
          <button class="link" onclick={() => dossier.reload()}>Try again</button>
        </p>
      {:else if !data}
        <p class="message soft" role="status">
          Finding the player's games…{#if job}{" "}{progress}%{/if}
        </p>
      {:else if data.all.games === 0}
        <p class="message">All of this player's games are marked as deleted.</p>
      {:else if dossier.view === "overview"}
        <div class="overview">
          <section class="results" aria-label="Results">
            <table class="stats-table">
              <thead>
                <tr>
                  <th scope="col">Results</th>
                  <th scope="col" class="num">Games</th>
                  <th scope="col" class="bar-col">Won · drawn · lost</th>
                  <th scope="col" class="num">Score</th>
                  <th scope="col" class="num">Won</th>
                  <th scope="col" class="num">Drawn</th>
                  <th scope="col" class="num">Lost</th>
                  <th scope="col" class="num" title="Average Elo of the opponents who have one, without unfinished games and forfeits">Opp. Elo</th>
                  <th scope="col" class="num" title="Performance rating (FIDE), over the games against opponents with an Elo"
                    >Perf</th
                  >
                </tr>
              </thead>
              <tbody>
                {#each [{ label: "All games", s: data.all }, { label: "With White", s: data.white }, { label: "With Black", s: data.black }] as r (r.label)}
                  <tr>
                    <th scope="row">{r.label}</th>
                    <DossierScore score={r.s} />
                    <td class="num">{formatCount(r.s.wins)}</td>
                    <td class="num">{formatCount(r.s.draws)}</td>
                    <td class="num">{formatCount(r.s.losses)}</td>
                    <td class="num" title="Over {formatCount(r.s.ratedGames)} games">{r.s.avgOpponent ?? ""}</td>
                    <td class="num">{r.s.performance ?? ""}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </section>
          <section class="years" aria-label="Score by year">
            <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
            <div class="scroll" tabindex="0" role="group" aria-label="Score by year">
              <table class="stats-table">
                <thead>
                  <tr>
                    <th scope="col">Year</th>
                    <th scope="col" class="num">Games</th>
                    <th scope="col" class="bar-col">Won · drawn · lost</th>
                    <th scope="col" class="num">Score</th>
                    <th scope="col" class="num" title="The player's average Elo in the year's games">Elo</th>
                    <th scope="col" class="num" title="Performance rating (FIDE) in the year">Perf</th>
                  </tr>
                </thead>
                <tbody>
                  {#each data.years as y (y.year)}
                    <tr>
                      <th scope="row">{y.year ?? "No date"}</th>
                      <DossierScore score={y.score} />
                      <td class="num">{y.elo ?? ""}</td>
                      <td class="num">{y.score.performance ?? ""}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          </section>
          <section class="opponents" aria-label={opponentsTitle(data)}>
            <div class="scroll">
              <table class="stats-table">
                <thead>
                  <tr>
                    <th scope="col" class="name">{opponentsTitle(data)}</th>
                    <th scope="col" class="num">Games</th>
                    <th scope="col" class="bar-col">Won · drawn · lost</th>
                    <th scope="col" class="num">Score</th>
                    <th scope="col" class="num" title="Their average Elo, without unfinished games and forfeits">Elo</th>
                    <th scope="col" class="num" title="Year they last met">Last</th>
                  </tr>
                </thead>
                <tbody>
                  {#each data.opponents as o (o.name)}
                    <tr>
                      <td class="name">
                        <button class="link" title="{o.name}: open their dossier" onclick={() => dossier.showOpponent(o.name)}
                          >{o.name}</button
                        >
                      </td>
                      <DossierScore score={o.score} />
                      <td class="num">{o.score.avgOpponent ?? ""}</td>
                      <td class="num">{o.lastYear ?? ""}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          </section>
        </div>
      {:else if dossier.view === "openings"}
        <div class="openings">
          <div class="path">
            <div class="views" role="group" aria-label="Colour">
              <button aria-pressed={dossier.white} onclick={() => dossier.setWhite(true)}>With White</button>
              <button aria-pressed={!dossier.white} onclick={() => dossier.setWhite(false)}>With Black</button>
            </div>
            <nav aria-label="Moves to this position">
              <button class="step" disabled={!line.length} onclick={() => dossier.goTo(0)}>Start</button>
              {#each line as p, i (i)}
                <button
                  class="step move"
                  aria-current={i === line.length - 1 ? "step" : undefined}
                  onclick={() => dossier.goTo(i + 1)}>{figurine(p.white ? moveLabel(p) : (p.san ?? ""))}</button
                >
              {/each}
            </nav>
            <span class="opening">{#if tree?.opening}{tree.opening.eco} {tree.opening.name}{/if}</span>
          </div>
          {#if tree}
            <div class="moves scroll" class:stale={dossier.treeLoading} inert={dossier.treeLoading}>
              {#if tree.total.games === 0}
                <p class="message">
                  No games with {dossier.white ? "White" : "Black"} {line.length ? "reach this position" : "from the usual start"}.
                </p>
              {:else}
                <table class="stats-table">
                  <thead>
                    <tr><th scope="col">Move</th><StatsHead player /></tr>
                  </thead>
                  <tbody>
                    {#each tree.moves as r (r.uci ?? "end")}
                      <tr>
                        <td>
                          {#if r.uci && r.san}
                            <button class="move" title="Play {r.san} here" onclick={() => dossier.play(r.uci!)}
                              >{figurine(r.san)}</button
                            >
                          {:else}
                            <span class="soft">Game ends</span>
                          {/if}
                        </td>
                        <StatsCells row={r} />
                      </tr>
                    {/each}
                  </tbody>
                  <tfoot>
                    <tr><th scope="row">Total</th><StatsCells row={tree.total} /></tr>
                  </tfoot>
                </table>
              {/if}
              {#if tree.partial}
                <p class="message soft">
                  Some of this player's games aren't indexed yet or reach the position too late, and aren't counted.
                </p>
              {/if}
            </div>
            <div class="bottom">
              <div class="games-cell" class:stale={dossier.treeLoading} inert={dossier.treeLoading}>
                <TopGames games={tree.topGames} store={dossier} name="dossier" />
              </div>
              <div class="mini-cell"><MiniBoard store={dossier} /></div>
            </div>
          {:else if dossier.treeError}
            <p class="message" role="alert">
              {dossier.treeError}
              <button class="link" onclick={() => dossier.retryTree()}>Try again</button>
            </p>
          {:else}
            <p class="message soft" role="status">Looking up the player's openings…</p>
          {/if}
        </div>
      {:else if data.bestGames.length === 0}
        <p class="message">This player has no wins in the database.</p>
      {:else}
        <div class="bottom best">
          <div class="games-cell">
            <TopGames games={data.bestGames} store={dossier} name="dossier" title={bestGamesTitle(data)} />
          </div>
          <div class="mini-cell"><MiniBoard store={dossier} /></div>
        </div>
      {/if}
    </div>
  </div>

  {#snippet actions()}
    <button disabled={!inList} title="List the player's games in the game list" onclick={showGames}>Show games</button>
    <button class="primary" onclick={() => dossier.close()}>Close</button>
  {/snippet}
</Modal>

<style>
  .dossier {
    display: flex;
    flex-direction: column;
    gap: 8px;
    /* The dialog's own padding, title and buttons take the rest. */
    height: min(680px, calc(100vh - 176px));
    min-height: 220px;
    font-size: 13px;
  }

  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .dossier:focus {
    outline: none;
  }

  .bar,
  .path {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 14px;
  }

  .summary {
    flex: 1;
    margin: 0;
    color: var(--ink-soft);
  }

  .outlined {
    padding: 2px 9px;
    border-color: var(--rule);
  }

  .views {
    display: flex;
    flex: none;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    overflow: hidden;
  }

  .views button {
    border-radius: 0;
    padding: 2px 12px;
  }

  .views button[aria-pressed="true"] {
    background: var(--felt-soft);
    font-weight: 600;
  }

  .views button:focus-visible {
    outline-offset: -2px;
  }

  .message {
    margin: 8px 0;
    max-width: 65ch;
  }

  .soft {
    color: var(--ink-soft);
  }

  .link {
    padding: 0;
    color: var(--felt);
    text-decoration: underline;
  }

  .overview {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template: auto minmax(0, 1fr) / minmax(0, 5fr) minmax(0, 6fr);
    gap: 10px;
  }

  .results {
    grid-column: 1 / -1;
  }

  section {
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }

  .results {
    padding: 0 0 2px 10px;
    overflow-x: auto;
  }

  .scroll {
    height: 100%;
    overflow: auto;
    padding-left: 10px;
  }

  .scroll:focus-visible {
    outline-offset: -2px;
  }

  tbody th {
    font-weight: 500;
  }

  /* The name takes what the numbers leave, cut off if it must be. */
  .opponents .name {
    width: 60%;
    max-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .opponents .name .link {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    text-align: left;
    text-decoration: none;
  }

  .opponents .name .link:is(:hover, :focus-visible) {
    text-decoration: underline;
  }

  .openings {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  nav {
    display: flex;
    flex-wrap: wrap;
    min-width: 0;
    max-height: 50px;
    overflow-y: auto;
  }

  .step {
    padding: 1px 5px;
  }

  .step.move {
    font-family: "Source Serif 4 Variable", var(--font-figurine), serif;
    font-size: 15px;
  }

  .step[aria-current] {
    background: var(--felt-soft);
    font-weight: 600;
  }

  .opening {
    font-family: var(--font-book);
    font-style: italic;
    color: var(--ink-soft);
  }

  .moves {
    flex: 0 1 42%;
    height: auto;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }

  /* Only once it takes a moment. */
  .stale {
    opacity: 0.55;
    transition: opacity 100ms 150ms;
  }

  .bottom {
    flex: 1 1 0;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) clamp(200px, 36%, 312px);
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    overflow: hidden;
  }

  .games-cell,
  .mini-cell {
    min-width: 0;
    min-height: 0;
  }

  .mini-cell {
    border-left: 1px solid var(--rule);
  }

  /* A media query, not a container: that would hold the games' menu, which
     is placed in the window (app/AGENTS.md). */
  @media (width < 760px) {
    /* The numbers say the same; the names need the room. */
    .dossier :global(.bar-col) {
      display: none;
    }

    .overview,
    .openings {
      display: flex;
      flex-direction: column;
      overflow-y: auto;
    }

    .overview > section,
    .moves {
      flex: none;
    }

    .overview .scroll,
    .moves {
      max-height: 300px;
    }

    .bottom {
      flex: none;
      display: flex;
      flex-direction: column;
      overflow-y: auto;
    }

    .bottom.best {
      flex: 1 1 0;
    }

    .games-cell {
      flex: 1 0 160px;
      height: 200px;
    }

    .mini-cell {
      flex: none;
      height: calc(min(280px, 100vw - 100px) + 78px);
      border-left: 0;
      border-top: 1px solid var(--rule);
    }
  }
</style>
