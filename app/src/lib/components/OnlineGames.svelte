<script lang="ts">
  // An online tree's strongest games (OPEN-02), used like the Reference
  // tab's top games (TopGames.svelte): a click or ↑/↓ shows one on the mini
  // board, where ←/→ step through it; Enter or a double-click opens it as a
  // new game, where it reaches the position.
  import type { ExplorerGameDto } from "../bindings/ExplorerGameDto";
  import { resultLabel } from "../format";
  import { explorer } from "../stores/explorer.svelte";
  import { reference } from "../stores/reference.svelte";

  let { games }: { games: ExplorerGameDto[] } = $props();

  const index = $derived(games.findIndex((g) => g.id === explorer.selected));
  const speeds = $derived(games.some((g) => g.speed));

  function select(i: number) {
    const g = games[Math.max(0, Math.min(games.length - 1, i))];
    if (!g) return;
    void explorer.selectGame(g);
    queueMicrotask(() => document.getElementById(`online-game-${g.id}`)?.scrollIntoView({ block: "nearest" }));
  }

  function onKey(e: KeyboardEvent) {
    if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
    const actions: Record<string, () => void> = {
      ArrowDown: () => select(index + 1),
      ArrowUp: () => select(index - 1),
      Home: () => select(0),
      End: () => select(games.length - 1),
      // The selected game steps on the mini board, not on the main one.
      ArrowLeft: () => reference.step("back"),
      ArrowRight: () => reference.step("forward"),
      Enter: () => void (index >= 0 && explorer.openGame(games[index])),
    };
    if (!(e.key in actions)) return;
    actions[e.key]();
    e.preventDefault();
    e.stopPropagation();
  }
</script>

<div class="online-games">
  <div class="title" id="online-games-title">Top games</div>
  <div class="scroll">
    <table
      role="grid"
      aria-labelledby="online-games-title"
      aria-activedescendant={index >= 0 ? `online-game-${games[index].id}` : undefined}
      tabindex="0"
      onkeydown={onKey}
    >
      <thead>
        <tr>
          <th scope="col">White</th>
          <th scope="col" class="num">Elo</th>
          <th scope="col">Black</th>
          <th scope="col" class="num">Elo</th>
          <th scope="col">Result</th>
          <th scope="col" class="num">Year</th>
          {#if speeds}<th scope="col">Time control</th>{/if}
        </tr>
      </thead>
      <tbody>
        {#each games as g, i (g.id)}
          <tr
            id="online-game-{g.id}"
            aria-selected={i === index}
            class:selected={i === index}
            title="Double-click to open the game"
            onclick={() => select(i)}
            ondblclick={() => explorer.openGame(g)}
          >
            <td>{g.white}</td>
            <td class="num">{g.whiteElo ?? ""}</td>
            <td>{g.black}</td>
            <td class="num">{g.blackElo ?? ""}</td>
            <td>{resultLabel(g.result)}</td>
            <td class="num">{g.year ?? ""}</td>
            {#if speeds}<td class="speed">{g.speed ?? ""}</td>{/if}
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
</div>

<style>
  .online-games {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 0;
    min-height: 0;
  }

  .title {
    padding: 3px 10px 3px 14px;
    background: var(--panel);
    border-bottom: 1px solid var(--rule);
    color: var(--ink-soft);
  }

  .scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }

  table {
    width: 100%;
    border-collapse: collapse;
  }

  table:focus-visible {
    outline-offset: -2px;
  }

  th,
  td {
    padding: 1px 8px 1px 0;
    text-align: left;
    white-space: nowrap;
    max-width: 14em;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  th:first-child,
  td:first-child {
    padding-left: 14px;
  }

  thead th {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--paper);
    color: var(--ink-soft);
    font-weight: 500;
  }

  tbody tr {
    cursor: default;
  }

  tbody tr:hover {
    background: color-mix(in srgb, var(--felt-soft) 50%, transparent);
  }

  tbody tr.selected {
    background: var(--felt-soft);
  }

  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .speed::first-letter {
    text-transform: uppercase;
  }
</style>
