<script lang="ts">
  import type { EloModeDto } from "../bindings/EloModeDto";
  import type { HeaderQueryDto } from "../bindings/HeaderQueryDto";
  import type { MarkDto } from "../bindings/MarkDto";
  import type { MedalDto } from "../bindings/MedalDto";
  import type { ResultFilterDto } from "../bindings/ResultFilterDto";
  import { formatCount } from "../format";
  import { MARKS } from "../marks";
  import { MEDALS } from "../medals";
  import { blankMaterial, materialForm, materialQuery, needsPieces } from "../material";
  import { cross } from "../stores/cross.svelte";
  import { db } from "../stores/db.svelte";
  import { game } from "../stores/game.svelte";
  import Icon from "./Icon.svelte";
  import MaterialFields from "./MaterialFields.svelte";
  import Modal from "./Modal.svelte";

  let { onClose }: { onClose: () => void } = $props();

  // Numbers are typed as text and checked on search.
  const blank = {
    white: "",
    black: "",
    ignoreColors: false,
    event: "",
    site: "",
    annotator: "",
    yearFrom: "",
    yearTo: "",
    ecoFrom: "",
    ecoTo: "",
    result: "" as ResultFilterDto | "",
    eloMin: "",
    eloMax: "",
    eloMode: "both" as EloModeDto,
    movesMin: "",
    movesMax: "",
    annotatedOnly: false,
    skipDeleted: false,
    medals: [] as MedalDto[],
    marks: [] as MarkDto[],
  };
  const str = (n: number | null | undefined) => (n == null ? "" : String(n));
  const last = db.lastQuery;
  let q = $state({
    ...blank,
    ...last,
    yearFrom: str(last.yearFrom),
    yearTo: str(last.yearTo),
    eloMin: str(last.eloMin),
    eloMax: str(last.eloMax),
    movesMin: str(last.movesMin),
    movesMax: str(last.movesMax),
    result: (last.result ?? "") as ResultFilterDto | "",
  });
  let material = $state(materialForm(db.lastMaterial));
  let within = $state(false);
  // Open from the start when the last search was for medals.
  let medalsOpen = $state(!!last.medals?.length);
  let marksOpen = $state(!!last.marks?.length);

  function toggleMedal(id: MedalDto) {
    q.medals = q.medals.includes(id) ? q.medals.filter((m) => m !== id) : [...q.medals, id];
  }

  function toggleMark(id: MarkDto) {
    q.marks = q.marks.includes(id) ? q.marks.filter((m) => m !== id) : [...q.marks, id];
  }
  let error = $state("");

  // Which open databases to search (SRCH-13): this window's, unless others
  // are picked too.
  let chosen = $state<number[]>(db.info ? [db.info.handle] : []);
  let atPosition = $state(false);
  const several = $derived(chosen.length > 1 || (chosen.length === 1 && chosen[0] !== db.info?.handle));
  void cross.loadOpen();

  function toggleDb(handle: number) {
    chosen = chosen.includes(handle) ? chosen.filter((h) => h !== handle) : [...chosen, handle];
  }

  function num(s: string, what: string, max: number): number | null {
    if (!s.trim()) return null;
    const n = Number(s.trim());
    if (!Number.isInteger(n) || n < 0 || n > max) throw new Error(`${what} must be a whole number up to ${max}.`);
    return n;
  }

  function eco(s: string, what: string): string {
    const v = s.trim().toUpperCase();
    if (v && !/^[A-E]\d\d$/.test(v)) throw new Error(`${what} must look like B20 (a letter A–E and two digits).`);
    return v;
  }

  function search() {
    let query: Partial<HeaderQueryDto>;
    try {
      query = {
        white: q.white.trim(),
        black: q.black.trim(),
        ignoreColors: q.ignoreColors,
        event: q.event.trim(),
        site: q.site.trim(),
        annotator: q.annotator.trim(),
        yearFrom: num(q.yearFrom, "The first year", 9999),
        yearTo: num(q.yearTo, "The last year", 9999),
        ecoFrom: eco(q.ecoFrom, "The first ECO code"),
        ecoTo: eco(q.ecoTo, "The last ECO code"),
        result: q.result || null,
        eloMin: num(q.eloMin, "The lowest Elo", 4000),
        eloMax: num(q.eloMax, "The highest Elo", 4000),
        eloMode: q.eloMode,
        movesMin: num(q.movesMin, "The fewest moves", 9999),
        movesMax: num(q.movesMax, "The most moves", 9999),
        annotatedOnly: q.annotatedOnly,
        skipDeleted: q.skipDeleted,
        medals: $state.snapshot(q.medals),
        marks: $state.snapshot(q.marks),
      };
    } catch (e) {
      error = (e as Error).message;
      return;
    }
    if (needsPieces(material)) {
      error = "Say which pieces the material has, or clear when it should come up.";
      return;
    }
    if (chosen.length === 0) {
      error = "Choose at least one database to search.";
      return;
    }
    const handles = $state.snapshot(chosen);
    const session = atPosition ? game.session : null;
    const pieces = materialQuery($state.snapshot(material));
    onClose();
    if (several) {
      db.lastQuery = query;
      db.lastMaterial = pieces;
      void cross.run(handles, query, session, pieces);
      return;
    }
    db.quickText = "";
    db.search(query, within, false, pieces);
  }
</script>

<Modal title="Search games" {onClose} width="640px">
  <form
    onsubmit={(e) => {
      e.preventDefault();
      search();
    }}
  >
    <div class="grid">
      <label>White <input bind:value={q.white} placeholder="Name or part of it" /></label>
      <label>Black <input bind:value={q.black} placeholder="Name or part of it" /></label>
      <label class="check wide"
        ><input type="checkbox" bind:checked={q.ignoreColors} /> Either player may have White</label
      >
      <label>Event <input bind:value={q.event} /></label>
      <label>Site <input bind:value={q.site} /></label>
      <label>Annotator <input bind:value={q.annotator} /></label>
      <label>
        Result
        <select bind:value={q.result}>
          <option value="">Any result</option>
          <option value="whiteWins">White won (1–0)</option>
          <option value="blackWins">Black won (0–1)</option>
          <option value="draw">Draw (½–½)</option>
          <option value="decisive">Decisive (1–0 or 0–1)</option>
        </select>
      </label>
      <div class="range">
        <label>Year from <input bind:value={q.yearFrom} inputmode="numeric" placeholder="1990" /></label>
        <label>to <input bind:value={q.yearTo} inputmode="numeric" placeholder="2024" /></label>
      </div>
      <div class="range">
        <label>ECO from <input bind:value={q.ecoFrom} maxlength="3" placeholder="B20" /></label>
        <label>to <input bind:value={q.ecoTo} maxlength="3" placeholder="B99" /></label>
      </div>
      <div class="range">
        <label>Elo from <input bind:value={q.eloMin} inputmode="numeric" placeholder="2500" /></label>
        <label>to <input bind:value={q.eloMax} inputmode="numeric" /></label>
      </div>
      <label>
        Elo applies to
        <select bind:value={q.eloMode}>
          <option value="both">Both players</option>
          <option value="either">At least one player</option>
          <option value="average">The average of both</option>
        </select>
      </label>
      <div class="range">
        <label>Moves from <input bind:value={q.movesMin} inputmode="numeric" /></label>
        <label>to <input bind:value={q.movesMax} inputmode="numeric" /></label>
      </div>
      <MaterialFields bind:form={material} />
      <label class="check"
        ><input type="checkbox" bind:checked={q.annotatedOnly} /> Only annotated games</label
      >
      <label class="check"><input type="checkbox" bind:checked={q.skipDeleted} /> Leave out deleted games</label>
      <details class="wide medals" bind:open={medalsOpen}>
        <summary>Medals{q.medals.length ? `: any of ${q.medals.length} chosen` : ""}</summary>
        <div class="medal-grid" role="group" aria-label="Games with any of these medals">
          {#each MEDALS as m (m.id)}
            <label class="check">
              <input type="checkbox" checked={q.medals.includes(m.id)} onchange={() => toggleMedal(m.id)} />
              {m.name}
            </label>
          {/each}
          <label class="check">
            <input
              type="checkbox"
              checked={q.medals.length === MEDALS.length}
              onchange={(e) => (q.medals = e.currentTarget.checked ? MEDALS.map((m) => m.id) : [])}
            /> Any medal
          </label>
        </div>
      </details>
      <details class="wide medals marks" bind:open={marksOpen}>
        <summary>Marks{q.marks.length ? `: any of ${q.marks.length} chosen` : ""}</summary>
        <div class="medal-grid" role="group" aria-label="Games with any of these marks">
          {#each MARKS as m (m.id)}
            <label class="check">
              <input type="checkbox" checked={q.marks.includes(m.id)} onchange={() => toggleMark(m.id)} />
              {#if m.color}<span class="swatch" style:background="var(--mark-{m.id})"></span>{/if}
              {#if m.icon}<Icon name={m.icon} size={13} />{/if}
              {m.name}
            </label>
          {/each}
          <label class="check">
            <input
              type="checkbox"
              checked={q.marks.length === MARKS.length}
              onchange={(e) => (q.marks = e.currentTarget.checked ? MARKS.map((m) => m.id) : [])}
            /> Any mark
          </label>
        </div>
      </details>
      <label class="check wide" class:disabled={!db.info?.filter || several}>
        <input type="checkbox" bind:checked={within} disabled={!db.info?.filter || several} /> Search within the current
        results
      </label>
      {#if cross.open.length > 1}
        <fieldset class="wide dbs" aria-describedby="dbs-note">
          <legend>Search in</legend>
          {#each cross.open as d (d.handle)}
            <label class="check">
              <input type="checkbox" checked={chosen.includes(d.handle)} onchange={() => toggleDb(d.handle)} />
              <span class="name">{d.name}</span>
              <span class="soft">{formatCount(d.games)} games{d.reference ? ", reference" : ""}</span>
            </label>
          {/each}
          <label class="check" class:disabled={!several || game.session === null}>
            <input type="checkbox" bind:checked={atPosition} disabled={!several || game.session === null} /> Only games
            reaching the position on the board
          </label>
          <p id="dbs-note" class="soft note">
            With several databases, the results open in their own list, Search results, with a Database column.
          </p>
        </fieldset>
      {/if}
    </div>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <button type="submit" hidden aria-hidden="true"></button>
  </form>
  {#snippet actions()}
    <button onclick={() => ((q = { ...blank }), (material = blankMaterial()))}>Clear fields</button>
    <button onclick={onClose}>Cancel</button>
    <button class="primary" onclick={search}>Search</button>
  {/snippet}
</Modal>

<style>
  .grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px 14px;
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 13px;
    color: var(--ink-soft);
  }

  label input,
  label select {
    color: var(--ink);
    font-size: 14px;
  }

  label.check {
    flex-direction: row;
    align-items: center;
    gap: 6px;
    color: var(--ink);
  }

  label.disabled {
    opacity: 0.5;
  }

  .wide {
    grid-column: 1 / -1;
  }

  .range {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }

  .range input {
    width: 100%;
  }

  .error {
    margin: 12px 0 0;
    color: var(--danger);
  }

  .medals summary {
    font-size: 13px;
    color: var(--ink-soft);
    cursor: pointer;
  }

  .medal-grid {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 4px 12px;
    margin-top: 6px;
  }

  .swatch {
    flex: none;
    width: 12px;
    height: 12px;
    border-radius: 3px;
  }

  .dbs {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 4px 0 0;
    padding: 6px 10px 8px;
    border: 1px solid var(--rule);
    border-radius: 6px;
  }

  .dbs legend {
    padding: 0 4px;
    font-size: 13px;
    color: var(--ink-soft);
  }

  .dbs .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .soft {
    color: var(--ink-soft);
    font-size: 12px;
  }

  .note {
    margin: 2px 0 0;
  }
</style>
