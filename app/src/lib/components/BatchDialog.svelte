<script lang="ts">
  // Analyse many games in the background (ANL-03): the selected ones, those
  // of the list's filter, or all. The evaluations are stored in the games.
  import { onMount, untrack } from "svelte";
  import { batchEstimate } from "../batch";
  import type { BatchGamesDto } from "../bindings/BatchGamesDto";
  import type { ListSelectionDto } from "../bindings/ListSelectionDto";
  import { formatCount } from "../format";
  import { count } from "../selection";
  import { analysis } from "../stores/analysis.svelte";
  import { batch } from "../stores/batch.svelte";
  import { db } from "../stores/db.svelte";
  import { prefs } from "../stores/prefs.svelte";
  import Modal from "./Modal.svelte";

  /** The rows selected in the list; null when opened from the ribbon. */
  let { rows, onClose }: { rows: ListSelectionDto | null; onClose: () => void } = $props();

  // Copied once: the props are live, and the list's selection can change.
  const selection = untrack(() => $state.snapshot(rows));
  const selected = selection ? count(selection.ranges) : 0;

  const n = (games: number) => `${formatCount(games)} ${games === 1 ? "game" : "games"}`;
  type Scope = BatchGamesDto["kind"];
  const scopes = $derived.by(() => {
    const out: { kind: Scope; label: string; games: number }[] = [];
    if (selection)
      out.push({ kind: "selection", label: `The ${selected === 1 ? "selected game" : `${formatCount(selected)} selected games`}`, games: selected });
    const filter = db.info?.filter;
    if (filter) out.push({ kind: "filter", label: `The ${n(filter.count)} of the list's filter`, games: filter.count });
    if (db.info) out.push({ kind: "all", label: `All ${n(db.info.games)} of ${db.info.name}`, games: db.info.games });
    return out;
  });
  let scope = $state<Scope>(untrack(() => scopes[0]?.kind ?? "all"));
  const games = $derived(scopes.find((s) => s.kind === scope)?.games ?? 0);

  // How far each position is searched, as one choice: "t300" or "d16".
  const TIMES = [
    { ms: 100, label: "0.1 s per move" },
    { ms: 300, label: "0.3 s per move" },
    { ms: 1000, label: "1 s per move" },
    { ms: 3000, label: "3 s per move" },
    { ms: 10000, label: "10 s per move" },
  ];
  const DEPTHS = [10, 12, 14, 16, 18, 20, 22, 24];
  const LIMITS = [...TIMES.map((t) => `t${t.ms}`), ...DEPTHS.map((d) => `d${d}`)];
  const lastLimit = prefs.get("batchLimit", "t300");
  let limit = $state(LIMITS.includes(lastLimit) ? lastLimit : "t300");
  const movetimeMs = $derived(limit.startsWith("t") ? Number(limit.slice(1)) : null);
  const depth = $derived(limit.startsWith("d") ? Number(limit.slice(1)) : null);

  const cores = Math.max(1, navigator.hardwareConcurrency || 1);
  let threads = $state(Math.min(cores, prefs.get("batchThreads", 1)));
  let skip = $state(prefs.get("batchSkipEvaluated", true));
  let mark = $state(prefs.get("batchMarkMistakes", false));
  let engine = $state(untrack(() => analysis.defaultEngine?.id ?? ""));
  let starting = $state(false);

  onMount(async () => {
    if (!analysis.engines.length) await analysis.loadEngines();
    engine ||= analysis.defaultEngine?.id ?? "";
  });

  const threadsOk = $derived(Number.isInteger(threads) && threads >= 1 && threads <= cores);
  const estimate = $derived(batchEstimate(games, movetimeMs));

  async function start() {
    prefs.set("batchLimit", limit);
    prefs.set("batchThreads", threads);
    prefs.set("batchSkipEvaluated", skip);
    prefs.set("batchMarkMistakes", mark);
    const which: BatchGamesDto =
      scope === "selection" && selection ? { kind: "selection", selection } : { kind: scope === "filter" ? "filter" : "all" };
    starting = true;
    const started = await batch.start(which, {
      engine: engine || null,
      movetimeMs,
      depth,
      threads,
      skipEvaluated: skip,
      markMistakes: mark,
    });
    starting = false;
    if (started) onClose();
  }
</script>

<Modal title="Analyse games" {onClose} width="520px">
  <p>
    The engine evaluates every move of each game's main line and stores the evaluations in the games. It
    runs in the background; when you cancel it, the games done keep theirs.
  </p>
  <fieldset>
    <legend>Games</legend>
    {#each scopes as s (s.kind)}
      <label class="check"><input type="radio" name="batch-games" value={s.kind} bind:group={scope} />{s.label}</label>
    {/each}
  </fieldset>
  <div class="fields">
    <label class="field">
      Engine
      <select bind:value={engine} disabled={!analysis.engines.length}>
        {#each analysis.engines as e (e.id)}<option value={e.id}>{e.name}</option>{/each}
      </select>
    </label>
    <label class="field">
      Search
      <select bind:value={limit}>
        <optgroup label="Time">
          {#each TIMES as t (t.ms)}<option value="t{t.ms}">{t.label}</option>{/each}
        </optgroup>
        <optgroup label="Depth">
          {#each DEPTHS as d (d)}<option value="d{d}">To depth {d}</option>{/each}
        </optgroup>
      </select>
    </label>
    <label class="field">
      Threads
      <input
        type="number"
        min="1"
        max={cores}
        bind:value={threads}
        title="Processor threads the engine uses, of {cores}. With one or two the computer stays free for other work"
      />
    </label>
  </div>
  <label class="check"><input type="checkbox" bind:checked={skip} />Skip games that have an evaluation on every move</label>
  <label class="check">
    <input type="checkbox" bind:checked={mark} />
    Mark inaccuracies (?!), mistakes (?) and blunders (??), and add the better line
  </label>
  {#if mark}
    <p class="soft indent">Moves that have a mark such as ! or ? keep it.</p>
  {/if}
  <p class="soft">
    {#if !analysis.engines.length && !analysis.loadingEngines}
      No engine is set up yet: add one under Engines.
    {:else}
      {#if estimate}
        {n(games)} of ordinary length {games === 1 ? "takes" : "take"} {estimate}{skip ? ", less those skipped" : ""}.
      {/if}
      The engine pane's analysis stops when this starts. Start it again at any time: this waits meanwhile.
    {/if}
  </p>
  {#snippet actions()}
    <button onclick={onClose}>Cancel</button>
    <button
      class="primary"
      disabled={starting || !games || !threadsOk || !analysis.engines.length}
      onclick={start}>Start analysis</button
    >
  {/snippet}
</Modal>

<style>
  p {
    margin: 0 0 12px;
  }

  fieldset {
    margin: 0 0 12px;
    padding: 0;
    border: 0;
  }

  legend {
    padding: 0;
    color: var(--ink-soft);
    font-size: 13px;
  }

  .fields {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) 80px;
    gap: 12px;
    margin-bottom: 12px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    color: var(--ink-soft);
    font-size: 13px;
  }

  .field select,
  .field input {
    min-width: 0;
    font-size: 14px;
  }

  .check {
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin: 4px 0;
  }

  .soft {
    margin: 10px 0 0;
    color: var(--ink-soft);
    font-size: 13px;
  }

  .indent {
    margin: 0 0 0 24px;
  }
</style>
