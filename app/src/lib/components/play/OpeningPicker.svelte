<script lang="ts">
  // The opening tree to start a game from: the named openings, the reference
  // database's games or the opening book, move by move or found by name.
  import { onMount } from "svelte";
  import type { PlayOpeningDto } from "../../bindings/PlayOpeningDto";
  import type { PlayTreeDto } from "../../bindings/PlayTreeDto";
  import type { PlayTreeSourceDto } from "../../bindings/PlayTreeSourceDto";
  import { api, errorMessage } from "../../api";
  import { formatCount } from "../../format";
  import { book } from "../../stores/book.svelte";
  import { play } from "../../stores/play.svelte";
  import { prefs } from "../../stores/prefs.svelte";

  type Kind = PlayTreeSourceDto["kind"];
  /** The reference database's name; null: none, or it can't be read. */
  let reference = $state<string | null>(null);
  onMount(() => {
    api.referenceDb().then((r) => (reference = r?.info ? r.name : null), () => {});
  });
  const kind = $derived.by((): Kind => {
    const k = prefs.get<string>("playTree", "names");
    return (k === "reference" && reference !== null) || (k === "book" && play.book) ? (k as Kind) : "names";
  });
  const HEADS: Record<Kind, [string, string]> = { names: ["Lines", ""], reference: ["Games", "Score"], book: ["Weight", "Share"] };

  let tree = $state.raw<PlayTreeDto | null>(null);
  let error = $state("");
  $effect(() => {
    const [fen, path] = [play.startFen, play.book];
    const source: PlayTreeSourceDto = kind === "book" ? { kind, path: path! } : { kind };
    let gone = false;
    api.playTree(fen, source).then(
      (t) => !gone && ((tree = t), (error = "")),
      (e) => !gone && ((tree = null), (error = errorMessage(e))),
    );
    return () => (gone = true);
  });

  let text = $state("");
  let found = $state.raw<PlayOpeningDto[] | null>(null);
  $effect(() => {
    const wanted = text.trim();
    if (!wanted) return void (found = null);
    let gone = false;
    const t = setTimeout(() => api.playOpenings(wanted).then((f) => !gone && (found = f), () => {}), 120);
    return () => {
      gone = true;
      clearTimeout(t);
    };
  });
  function take(o: PlayOpeningDto) {
    text = "";
    void play.startAt(null, o.moves);
  }
</script>

<div class="tree">
  <div class="top">
    <input type="search" placeholder="Find an opening" aria-label="Find an opening by name or ECO code" bind:value={text} />
    {#if reference !== null || play.book}
      <select aria-label="Where the moves come from" value={kind} onchange={(e) => prefs.set("playTree", e.currentTarget.value)}>
        <option value="names">Named openings</option>
        {#if reference !== null}<option value="reference">{reference}</option>{/if}
        {#if play.book}<option value="book">{book.name}</option>{/if}
      </select>
    {/if}
  </div>
  <div class="list">
    {#if found}
      {#each found as o (o.line)}
        <button class="found" onclick={() => take(o)}><b>{o.opening.eco} {o.opening.name}</b><span>{o.line}</span></button>
      {:else}
        <p>No opening has that name.</p>
      {/each}
    {:else if error}
      <p role="alert">{error}</p>
    {:else if tree?.moves.length}
      <table>
        <thead>
          <tr><th>Move</th><th class="name">Opening</th><th class="n">{HEADS[kind][0]}</th>{#if HEADS[kind][1]}<th class="n">{HEADS[kind][1]}</th>{/if}</tr>
        </thead>
        <tbody>
          {#each tree.moves as m (m.uci)}
            <tr>
              <td><button class="move" onclick={() => play.step(m.uci)}>{m.san}</button></td>
              <td class="name" title={m.opening?.name}>{m.opening?.name ?? ""}</td>
              <td class="n">{formatCount(m.count)}</td>
              {#if HEADS[kind][1]}<td class="n">{m.part === null ? "" : `${Math.round(m.part * 100)}%`}</td>{/if}
            </tr>
          {/each}
        </tbody>
      </table>
    {:else if tree}
      <p>{!tree.indexed ? "The database’s positions aren’t indexed yet. Open it in the database app to index them." : "The tree ends here. You can start from this position or go on moving."}</p>
    {/if}
  </div>
</div>

<style>
  .tree {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--rule);
    border-radius: 6px;
    overflow: hidden;
  }

  .top {
    display: flex;
    gap: 6px;
    padding: 6px;
    background: var(--panel);
    border-bottom: 1px solid var(--rule);
  }

  .top input {
    flex: 1 1 0;
    min-width: 0;
  }

  .top select {
    flex: 0 1 45%;
    min-width: 0;
  }

  .list {
    height: 220px;
    overflow-y: auto;
  }

  p {
    margin: 10px 12px;
    color: var(--ink-soft);
  }

  table {
    width: 100%;
    table-layout: fixed;
    border-collapse: collapse;
  }

  th {
    position: sticky;
    top: 0;
    width: 58px;
    padding: 4px 8px;
    background: var(--paper);
    color: var(--ink-soft);
    font-size: 13px;
    font-weight: 500;
    text-align: left;
  }

  th.name {
    width: auto;
  }

  td {
    padding: 1px 8px;
  }

  td:first-child {
    padding-left: 4px;
  }

  td.name {
    overflow: hidden;
    color: var(--ink-soft);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .n {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .move {
    padding: 2px 5px;
    font-weight: 600;
  }

  .move:hover,
  .found:hover {
    background: var(--felt-soft);
  }

  .found {
    display: grid;
    width: 100%;
    padding: 5px 12px;
    border-radius: 0;
    text-align: left;
    white-space: normal;
  }

  .found span {
    color: var(--ink-soft);
    font-size: 13px;
  }
</style>
