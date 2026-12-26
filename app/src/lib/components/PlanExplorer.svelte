<script lang="ts">
  // The Plan explorer tab (OPEN-16, ChessBase's Plan Explorer): where the
  // pieces go in the games that reach the position on the board, whenever
  // they get there. A tree of plans, each a piece's route, beside the whole
  // routes; choosing one draws it on the main board and lists its strongest
  // games, with a mini board to step through them. It looks as many moves
  // ahead as the header says. Like the Reference tab it queries only while
  // it shows, and reads the reference database or, without one, the open one.
  import { untrack } from "svelte";
  import { figurine, formatCount } from "../format";
  import { MAX_MOVES, MAX_STEPS, MAX_THRESHOLD, planLabel, score, stepLabel, steps, wholeNumber } from "../plans";
  import type { PlanDto } from "../bindings/PlanDto";
  import { game } from "../stores/game.svelte";
  import { DEFAULT_SHARE, plans, type PlanSide } from "../stores/plans.svelte";
  import { reference } from "../stores/reference.svelte";
  import { tree } from "../stores/tree.svelte";
  import Divider from "./Divider.svelte";
  import MiniBoard from "./MiniBoard.svelte";
  import TopGames from "./TopGames.svelte";

  // Derived, so replacing the view or the database's info with the same
  // position and games neither starts a running count again nor drops the
  // plan chosen.
  const boardFen = $derived(game.view?.fen);
  const session = $derived(game.view?.session);
  const handle = $derived(plans.target?.handle);
  const stamp = $derived(tree.referenceStamp);
  // Resizing a panel replaces the layout this reads.
  const showing = $derived(plans.showing);

  $effect(() => {
    if (!showing) {
      untrack(() => plans.hide());
      return;
    }
    void boardFen;
    void session;
    void stamp;
    void plans.moves;
    const t = setTimeout(() => plans.refresh(), 60);
    return () => clearTimeout(t);
  });

  // The plan chosen belongs to a position, a database, a side and a
  // look-ahead.
  $effect(() => {
    void boardFen;
    void handle;
    void plans.white;
    void plans.moves;
    untrack(() => plans.clear());
  });

  const data = $derived(plans.current ?? plans.stale);
  const stale = $derived(!plans.current && !!data);
  const target = $derived(plans.target);
  const average = $derived(data ? score(data.total, plans.white) : null);
  const percent = (n: number | null) => (n === null ? "" : `${Math.round(n * 100)}%`);

  const SIDES: { id: PlanSide; label: string }[] = [
    { id: "move", label: "Side to move" },
    { id: "white", label: "White" },
    { id: "black", label: "Black" },
  ];

  /** A number field was changed: keeps it in range, or puts the old value back. */
  function commit(e: Event, max: number, was: number, set: (n: number) => void) {
    const input = e.currentTarget as HTMLInputElement;
    const n = wholeNumber(input.value, max) ?? was;
    input.value = String(n);
    if (n !== was) set(n);
  }

  // ---- the tree ----------------------------------------------------------

  let treeEl: HTMLElement | undefined = $state();
  const rows = $derived(plans.rows);
  const at = $derived(rows.findIndex((r) => r.plan.key === plans.chosen));

  const rowTitle = (p: PlanDto) => {
    const s = p.stats;
    return (
      `${planLabel(p)}: ${formatCount(s.games)} ${s.games === 1 ? "game" : "games"}, ` +
      `White won ${formatCount(s.whiteWins)}, drew ${formatCount(s.draws)}, Black won ${formatCount(s.blackWins)}`
    );
  };

  function choose(key: number) {
    plans.choose(key);
    queueMicrotask(() => document.getElementById(`plan-${key}`)?.scrollIntoView({ block: "nearest" }));
  }

  function onKey(e: KeyboardEvent) {
    if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || !rows.length) return;
    const row = rows[at];
    const go = (i: number) => choose(rows[Math.max(0, Math.min(rows.length - 1, i))].plan.key);
    const actions: Record<string, () => void> = {
      ArrowDown: () => go(at + 1),
      ArrowUp: () => go(at < 0 ? 0 : at - 1),
      Home: () => go(0),
      End: () => go(rows.length - 1),
      // The WAI-ARIA tree keys: open then go in, close then go out.
      ArrowRight: () => {
        if (row?.open) go(at + 1);
        else if (row?.plan.next.length) plans.toggle(row.plan.key);
      },
      ArrowLeft: () => {
        if (row?.open) plans.toggle(row.plan.key);
        else if (row?.parent != null) choose(row.parent);
      },
      Enter: () => row?.plan.next.length && plans.toggle(row.plan.key),
    };
    if (!(e.key in actions)) return;
    // These keys move in the tree, not through the game on the board.
    e.preventDefault();
    e.stopPropagation();
    actions[e.key]();
  }

  // ---- the divider -------------------------------------------------------

  let sectionsEl: HTMLElement | undefined = $state();
  let start = 0;
  const height = () => Math.max(1, sectionsEl?.clientHeight ?? 1);
</script>

<div class="plans">
  <header>
    <span class="name"
      >{#if target}<span class="db">{target.name}</span>{/if}{#if data}{" · "}{formatCount(data.total.games)}
        {data.total.games === 1 ? "game" : "games"}{#if average !== null}{" · "}<span
            title="{plans.white ? 'White' : 'Black'}'s score in all of them, to compare the plans' scores with"
            >{plans.white ? "White" : "Black"} scores {percent(average)}</span
          >{/if}{/if}</span
    >
    <div class="controls">
      <label>
        Plans of
        <select value={plans.side} onchange={(e) => (plans.side = e.currentTarget.value as PlanSide)}>
          {#each SIDES as s (s.id)}<option value={s.id}>{s.label}</option>{/each}
        </select>
      </label>
      <label title="How many moves of each side to follow from the board's position (1 to {MAX_MOVES})">
        Look ahead
        <input
          type="number"
          name="moves"
          min="1"
          max={MAX_MOVES}
          value={plans.moves}
          onchange={(e) => commit(e, MAX_MOVES, plans.moves, (n) => (plans.moves = n))}
        />
        moves
      </label>
      <label title="Leaves out plans with fewer games than this share of the most played plan's">
        Threshold
        <input
          type="number"
          name="threshold"
          min="1"
          max={MAX_THRESHOLD}
          value={plans.threshold}
          onchange={(e) => commit(e, MAX_THRESHOLD, plans.threshold, (n) => (plans.threshold = n))}
        />
        %
      </label>
      <button disabled={!data?.total.games} onclick={() => plans.toggleAll()}
        >{plans.allOpen ? "Collapse all" : "Expand all"}</button
      >
    </div>
  </header>
  {#if reference.fallbackNote}
    <p class="fallback" role="note">{reference.fallbackNote}</p>
  {/if}

  {#if !target}
    <p class="note">
      Open a database, or choose a reference database in the ribbon's Reference group, to see where the
      pieces go from this position.
    </p>
  {:else if plans.job}
    <p class="note" role="status">
      Finding the plans in {formatCount(plans.job.games)} games. The status bar shows how far it is.
    </p>
  {:else if plans.error}
    <p class="note" role="alert">{plans.error} <button class="link" onclick={() => plans.refresh()}>Try again</button></p>
  {:else if data && !data.indexed}
    <p class="note">The database's positions are being indexed; the tab fills in when that's done.</p>
  {:else if data && data.total.games === 0}
    <p class="note">
      No game in {target.name} reaches this position{data.beyondIndex
        ? ` within the first ${data.maxPly / 2} moves (the indexed part of each game)`
        : ""}.
    </p>
  {:else if data}
    {#if data.partial}
      <p class="note small">Recently added games are still being indexed and aren't counted yet.</p>
    {/if}
    <div class="sections" class:stale aria-busy={stale} bind:this={sectionsEl}>
      <section class="top" id="plans-top" style:flex-basis="{plans.share * 100}%" inert={stale}>
        <div class="scroll tree-cell">
          {#if rows.length}
            <!-- The rows are told apart by aria-activedescendant, as in the top games. -->
            <div
              class="tree"
              role="tree"
              aria-label="{plans.white ? 'White' : 'Black'}'s plans"
              aria-activedescendant={at >= 0 ? `plan-${rows[at].plan.key}` : undefined}
              tabindex="0"
              bind:this={treeEl}
              onkeydown={onKey}
            >
              {#each rows as r, i (r.plan.key)}
                {@const p = r.plan}
                <!-- The tree has the keys (onKey). -->
                <!-- svelte-ignore a11y_click_events_have_key_events -->
                <div
                  id="plan-{p.key}"
                  class="plan"
                  role="treeitem"
                  tabindex="-1"
                  aria-level={r.level}
                  aria-expanded={p.next.length ? r.open : undefined}
                  aria-selected={i === at}
                  class:selected={i === at}
                  style:padding-left="{(r.level - 1) * 18}px"
                  title={rowTitle(p)}
                  onclick={() => {
                    choose(p.key);
                    treeEl?.focus();
                  }}
                  ondblclick={() => p.next.length && plans.toggle(p.key)}
                >
                  <span
                    class="twist"
                    class:open={r.open}
                    aria-hidden="true"
                    onclick={(e) => {
                      if (!p.next.length) return;
                      e.stopPropagation();
                      plans.toggle(p.key);
                    }}
                    ondblclick={(e) => e.stopPropagation()}
                    >{#if p.next.length}<svg viewBox="0 0 16 16"><path d="M5 3v10l7-5z" /></svg>{/if}</span
                  >
                  <span class="piece">{p.piece === "P" ? "" : figurine(p.piece)}</span>
                  <span class="step">{stepLabel(p.piece, p.squares[r.level - 1], p.squares[r.level])}</span>
                  <span class="games">({formatCount(p.stats.games)})</span>
                  <span class="score">{percent(score(p.stats, plans.white))}</span>
                </div>
              {/each}
            </div>
          {:else}
            <p class="note">{plans.white ? "White" : "Black"} has no moves in these games.</p>
          {/if}
        </div>
        <div class="scroll routes-cell">
          <table class="routes" aria-label="Whole routes">
            <thead>
              <tr>
                <th scope="col" class="num">Games</th>
                <th scope="col" class="num">Score</th>
                <th scope="col"><span class="hidden">Piece</span></th>
                {#each { length: MAX_STEPS } as _, i (i)}<th scope="col">Move {i + 1}</th>{/each}
              </tr>
            </thead>
            <tbody>
              {#each plans.routes as p (p.key)}
                {@const moves = steps(p)}
                <tr
                  class:selected={p.key === plans.chosen}
                  aria-selected={p.key === plans.chosen}
                  title={rowTitle(p)}
                  onclick={() => plans.choose(p.key)}
                >
                  <td class="num"
                    ><button aria-label="{planLabel(p)}, {formatCount(p.stats.games)} games"
                      >{formatCount(p.stats.games)}</button
                    ></td
                  >
                  <td class="num">{percent(score(p.stats, plans.white))}</td>
                  <td>{p.piece === "P" ? "" : figurine(p.piece)}</td>
                  {#each { length: MAX_STEPS } as _, i (i)}<td>{moves[i] ?? ""}</td>{/each}
                </tr>
              {/each}
            </tbody>
          </table>
          {#if !plans.routes.length}
            <p class="note">No piece moves twice in enough games. A lower threshold shows more.</p>
          {/if}
        </div>
      </section>
      <Divider
        orientation="horizontal"
        label="Resize the plans and the games"
        now={Math.round(plans.share * 100)}
        min={20}
        max={85}
        controls="plans-top"
        onstart={() => (start = plans.share)}
        onmove={(d) => (plans.share = start + d / height())}
        onstep={(d) => (plans.share += d / height())}
        onreset={() => (plans.share = DEFAULT_SHARE)}
      />
      <section class="bottom" aria-label="Games with the plan and mini board">
        <div class="games-cell">
          {#if plans.plan && plans.games}
            <TopGames
              games={plans.games}
              store={plans}
              name="plan"
              title={plans.games.length < plans.plan.stats.games
                ? `The ${plans.games.length} strongest games with ${figurine(planLabel(plans.plan))}`
                : `Games with ${figurine(planLabel(plans.plan))}`}
            />
          {:else if plans.gamesError}
            <p class="note" role="alert">{plans.gamesError}</p>
          {:else if plans.plan}
            <p class="note">Looking up the games…</p>
          {:else}
            <p class="note">Choose a plan to see it on the board, and the games it was played in.</p>
          {/if}
        </div>
        <div class="mini-cell"><MiniBoard store={plans} /></div>
      </section>
    </div>
  {:else if plans.loading}
    <p class="note">Looking up the position…</p>
  {/if}
</div>

<style>
  .plans {
    container: plans / inline-size;
    display: flex;
    flex-direction: column;
    height: 100%;
    font-size: 13px;
  }

  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 14px;
    padding: 5px 10px 4px 14px;
    background: var(--panel);
    border-bottom: 1px solid var(--rule);
    color: var(--ink-soft);
  }

  .name {
    flex: 1 1 180px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .name .db {
    color: var(--ink);
    font-weight: 600;
  }

  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 12px;
  }

  label {
    display: flex;
    align-items: center;
    gap: 5px;
    white-space: nowrap;
  }

  select,
  input {
    padding: 1px 4px;
    font: inherit;
  }

  input {
    width: 4.2em;
  }

  header button {
    padding: 1px 9px;
    border-color: var(--rule);
  }

  .fallback {
    margin: 0;
    padding: 4px 14px;
    background: var(--brass-soft);
    border-bottom: 1px solid var(--rule);
    color: var(--ink);
  }

  .note {
    margin: 10px 14px;
    color: var(--ink-soft);
  }

  .note.small {
    margin: 4px 14px;
  }

  .link {
    padding: 0;
    color: var(--felt);
    text-decoration: underline;
  }

  .sections {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  /* The last position's plans, until this one's arrive. */
  .stale .top {
    opacity: 0.55;
  }

  .top {
    flex: 0 1 auto;
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 3fr);
    min-height: 0;
  }

  .scroll {
    min-height: 0;
    overflow: auto;
  }

  .routes-cell {
    border-left: 1px solid var(--rule);
  }

  .tree {
    min-height: 100%;
    padding: 4px 0;
  }

  .tree:focus-visible {
    outline-offset: -2px;
  }

  .plan {
    display: flex;
    align-items: center;
    gap: 5px;
    height: 22px;
    padding-right: 12px;
    white-space: nowrap;
    cursor: default;
  }

  .plan:hover,
  .routes tbody tr:hover {
    background: color-mix(in srgb, var(--felt-soft) 50%, transparent);
  }

  .plan.selected,
  .routes tbody tr.selected {
    background: var(--felt-soft);
  }

  .twist {
    flex: none;
    display: grid;
    place-items: center;
    width: 22px;
    height: 100%;
    color: var(--ink-soft);
  }

  .twist svg {
    width: 11px;
    height: 11px;
    fill: currentColor;
  }

  .twist.open svg {
    transform: rotate(90deg);
  }

  .piece {
    width: 1.1em;
    text-align: center;
  }

  .games {
    color: var(--ink-soft);
    font-variant-numeric: tabular-nums;
  }

  .score {
    margin-left: auto;
    color: var(--ink-soft);
    font-variant-numeric: tabular-nums;
  }

  .routes {
    width: 100%;
    border-collapse: collapse;
  }

  .routes th,
  .routes td {
    padding: 2px 12px 2px 0;
    text-align: left;
    white-space: nowrap;
  }

  .routes :is(th, td):first-child {
    padding-left: 12px;
  }

  .routes thead th {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--paper);
    color: var(--ink-soft);
    font-weight: 500;
  }

  .routes tbody tr {
    cursor: default;
  }

  .routes .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  /* The keyboard's way to a route; it looks like its number. */
  .routes button {
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
  }

  .hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }

  .bottom {
    flex: 1 1 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) clamp(200px, 38%, 312px);
    min-height: 0;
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

  /* Narrow (a thin side): the tree over the routes, the games over the mini board. */
  @container plans (width < 560px) {
    .top {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: minmax(0, 3fr) minmax(0, 2fr);
    }

    .routes-cell {
      border-left: 0;
      border-top: 1px solid var(--rule);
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
