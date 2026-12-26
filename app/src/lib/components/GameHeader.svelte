<script lang="ts">
  import { untrack } from "svelte";
  import { api } from "../api";
  import type { HeadersDto } from "../bindings/HeadersDto";
  import type { MarkDto } from "../bindings/MarkDto";
  import type { MedalDto } from "../bindings/MedalDto";
  import { hasDossier } from "../dossier";
  import { playerLabel, resultLabel } from "../format";
  import { MARKS, changeMarks } from "../marks";
  import { MEDALS } from "../medals";
  import { placeUnder } from "../popover";
  import { db } from "../stores/db.svelte";
  import { dossier } from "../stores/dossier.svelte";
  import { game } from "../stores/game.svelte";
  import CrossTableDialog from "./CrossTableDialog.svelte";
  import HeaderEditor from "./HeaderEditor.svelte";
  import MarkBadges from "./MarkBadges.svelte";
  import MedalMarks from "./MedalMarks.svelte";
  import TagPicker from "./TagPicker.svelte";

  let editing = $state(false);
  /** The cross-table of the game's event (DB-16): its database and game, while open. */
  let crossTable = $state<{ handle: number; game: number } | null>(null);

  const view = $derived(game.view);
  const h = $derived(view?.headers);

  // The saved game's medals (GAME-11) and marks (DB-11). They're its database's, not the
  // editing session's: given at once, with no Save.
  const sourceDb = $derived(view?.source?.db);
  const sourceGame = $derived(view?.source?.game);
  const session = $derived(view?.session);
  let medals = $state<MedalDto[]>([]);
  let marks = $state<MarkDto[]>([]);
  let medalsFor = "";
  let picking = $state<{ handle: number; session: number } | null>(null);
  /** The game being marked, likewise. */
  let marking = $state<{ handle: number; session: number } | null>(null);
  let markButton = $state<HTMLButtonElement>();
  let medalButton = $state<HTMLButtonElement>();

  $effect(() => {
    // They may have been changed in the list.
    void db.listVersion;
    const [handle, id, tab] = [sourceDb, sourceGame, session];
    const key = `${handle}:${id}`;
    if (key !== medalsFor) {
      medalsFor = key;
      medals = [];
      marks = [];
      picking = null;
      marking = null;
    }
    if (handle === undefined || id === undefined || tab === undefined) return;
    let stale = false;
    api.gameMedals(tab).then(
      (m) => {
        if (!stale) medals = m;
      },
      // Its database was closed: it can't be given any either.
      () => {},
    );
    api.gameMarks(tab).then(
      (m) => {
        if (!stale) marks = m;
      },
      () => {},
    );
    return () => (stale = true);
  });

  async function setMarks(change: MarkDto[], on: boolean): Promise<boolean> {
    const at = marking;
    if (!at) return false;
    const ok = await db.setMarks(at.handle, at.session, change, on);
    if (ok && at.session === session) marks = changeMarks(marks, change, on);
    return ok;
  }

  // Each tab's players as saved: a name typed in but not saved yet isn't in
  // the database, or is someone else there, so it has no dossier (REF-01).
  let savedPlayers = $state.raw<Record<number, string[]>>({});
  $effect(() => {
    if (!view || view.dirty) return;
    const { session, headers } = view;
    untrack(() => (savedPlayers = { ...savedPlayers, [session]: [headers.white, headers.black] }));
  });

  async function changeMedals(change: MedalDto[], on: boolean): Promise<boolean> {
    const at = picking;
    if (!at) return false;
    const ok = await db.setMedals(at.handle, at.session, change, on);
    if (ok && at.session === session) {
      const rest = medals.filter((m) => !change.includes(m));
      medals = on ? [...rest, ...change] : rest;
    }
    return ok;
  }

  const details = $derived.by(() => {
    if (!h) return "";
    const round = h.round ? `round ${h.round}` : "";
    return [h.event, h.site, h.date, round, h.eco].filter(Boolean).join(", ");
  });

  const status = $derived.by(() => {
    if (!view) return null;
    const side = view.winner === "white" ? "White" : "Black";
    switch (view.status) {
      case "checkmate":
        return `${side} wins by checkmate`;
      case "stalemate":
        return "Draw by stalemate";
      case "insufficientMaterial":
        return "Draw by insufficient material";
      case "fiftyMoves":
        return "Fifty moves without a capture or pawn move: a draw can be claimed";
      case "threefold":
        return "Third repetition of this position: a draw can be claimed";
      default:
        return null;
    }
  });
</script>

{#snippet player(name: string, elo: number | null)}
  {#if view?.source && hasDossier(name) && savedPlayers[view.session]?.includes(name)}
    {@const handle = view.source.db}
    <button class="player" title="{name}: results, openings, opponents and best games" onclick={() => dossier.show(handle, name)}
      >{playerLabel(name, elo)}</button
    >
  {:else}
    {playerLabel(name, elo)}
  {/if}
{/snippet}

{#if view && h}
  <header>
    <div class="title">
      <h1>
        {#if !h.white && !h.black}
          New game
        {:else}
          {@render player(h.white, h.whiteElo)}
          <span class="vs">vs</span>
          {@render player(h.black, h.blackElo)}
        {/if}
        {#if resultLabel(h.result)}<span class="result">{resultLabel(h.result)}</span>{/if}
      </h1>
      <div class="buttons">
        {#if view.source && h.event}
          <button
            title="Standings and results of {h.event}"
            onclick={() => (crossTable = view.source ? { handle: view.source.db, game: view.source.game } : null)}
            >Cross-table</button
          >
        {/if}
        {#if view.source}
          <button
            bind:this={medalButton}
            aria-haspopup="menu"
            aria-expanded={picking !== null}
            title="Give this game medals (best game, novelty, endgame…)"
            onclick={() => (picking = picking || !view.source ? null : { handle: view.source.db, session: view.session })}
            >Medals</button
          >
          <button
            bind:this={markButton}
            aria-haspopup="menu"
            aria-expanded={marking !== null}
            title="Mark this game with a colour or a flag of your own"
            onclick={() => (marking = marking || !view.source ? null : { handle: view.source.db, session: view.session })}
            >Marks</button
          >
        {/if}
        <button onclick={() => (editing = true)}>Edit details</button>
      </div>
    </div>
    {#if view.opening}
      <p class="opening">{view.opening.eco} · {view.opening.name}</p>
    {/if}
    <p class="details">
      {details || "No event details yet."}
      {#if view.dirty}<span class="dirty">Unsaved changes</span>{/if}
    </p>
    {#if medals.length}<p class="details"><MedalMarks {medals} names /></p>{/if}
    {#if marks.length}<p class="details"><MarkBadges {marks} names /></p>{/if}
    {#if status}<p class="status">{status}</p>{/if}
  </header>
{/if}

{#if crossTable}
  {@const { handle, game: gameId } = crossTable}
  <CrossTableDialog {handle} {gameId} onClose={() => (crossTable = null)} />
{/if}

{#if picking && medalButton}
  <TagPicker
    items={MEDALS}
    given={medals}
    rows={8}
    removeAll="Remove all medals"
    label="Medals of this game"
    opener={() => medalButton}
    place={(box) => placeUnder(medalButton!, box)}
    onChange={changeMedals}
    onClose={() => (picking = null)}
  />
{/if}

{#if marking && markButton}
  <TagPicker
    items={MARKS}
    given={marks}
    rows={6}
    removeAll="Remove all marks"
    label="Marks of this game"
    opener={() => markButton}
    place={(box) => placeUnder(markButton!, box)}
    onChange={setMarks}
    onClose={() => (marking = null)}
  />
{/if}

{#if editing && h}
  <HeaderEditor
    headers={h}
    onSave={(next: HeadersDto) => {
      editing = false;
      game.setHeaders(next);
    }}
    onCancel={() => (editing = false)}
  />
{/if}

<style>
  header {
    padding: 12px 18px 10px;
    border-bottom: 1px solid var(--rule);
  }

  /* In a narrow panel the buttons go under the players, then wrap. */
  .title {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 0 12px;
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    margin-left: auto;
    gap: 2px;
  }

  h1 {
    flex: 1 1 180px;
    margin: 0;
    font-family: var(--font-book);
    font-size: 21px;
    font-weight: 600;
    line-height: 1.25;
  }

  /* A player's name opens their dossier (REF-01). */
  .player {
    padding: 0;
    border: 0;
    font: inherit;
    text-align: left;
    /* A long name still wraps in a narrow panel. */
    white-space: normal;
  }

  .player:hover {
    background: none;
    text-decoration: underline;
    text-decoration-thickness: 1px;
    text-underline-offset: 3px;
  }

  .vs {
    font-weight: 400;
    font-style: italic;
    color: var(--ink-soft);
    margin: 0 4px;
  }

  .result {
    margin-left: 10px;
    font-weight: 400;
    white-space: nowrap;
    color: var(--felt);
  }

  .details {
    margin: 3px 0 0;
    color: var(--ink-soft);
  }

  .opening {
    margin: 3px 0 0;
    font-family: var(--font-book);
    font-style: italic;
  }

  .dirty {
    margin-left: 10px;
    padding: 1px 7px;
    border-radius: 10px;
    background: var(--brass-soft);
    color: var(--brass);
    font-weight: 600;
    font-size: 12px;
  }

  .status {
    margin: 8px 0 0;
    padding: 5px 10px;
    border-left: 3px solid var(--felt);
    background: var(--felt-soft);
    font-weight: 600;
  }
</style>
