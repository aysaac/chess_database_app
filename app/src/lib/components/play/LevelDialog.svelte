<script lang="ts">
  // The levels of Fritz's menu: a blitz game, a long one with up to three
  // time controls, or the engine's thinking fixed by time or depth.
  import type { PlayPaceDto } from "../../bindings/PlayPaceDto";
  import type { PlayStageDto } from "../../bindings/PlayStageDto";
  import { BLITZ_DEFAULTS, clockPace } from "../../play";
  import { play } from "../../stores/play.svelte";
  import Modal from "../Modal.svelte";

  let { kind }: { kind: "blitz" | "long" | "time" | "depth" } = $props();
  const TITLES = { blitz: "Blitz game", long: "Long game", time: "Fixed time", depth: "Fixed depth" };

  // The dialog starts from the pace in use.
  const pace = play.pace;
  const one = pace.kind === "clock" && pace.stages.length === 1 ? pace.stages[0] : null;
  let minutes = $state<number | null>(one ? one.timeMs / 60_000 : 5);
  let gain = $state<number | null>(one ? one.incMs / 1000 : 0);
  let bonus = $state<number | null>(0);
  let stages = $state<{ minutes: number | null; moves: number | null; gain: number | null }[]>([
    { minutes: 120, moves: 40, gain: 0 },
    { minutes: 60, moves: 20, gain: 0 },
    { minutes: 30, moves: null, gain: 0 },
  ]);
  let seconds = $state<number | null>(pace.kind === "moveTime" ? pace.ms / 1000 : 5);
  let depth = $state<number | null>(pace.kind === "depth" ? pace.depth : 10);

  /** What's entered; null while it isn't a pace. */
  const chosen = $derived.by((): PlayPaceDto | null => {
    if (kind === "time") return seconds && seconds >= 0.1 && seconds <= 3600 ? { kind: "moveTime", ms: Math.round(seconds * 1000) } : null;
    if (kind === "depth") return depth && depth >= 1 && depth <= 60 ? { kind: "depth", depth: Math.round(depth) } : null;
    const fits = (min: number | null, inc: number | null) => !!min && min >= 0.02 && min <= 1440 && (inc ?? 0) >= 0 && (inc ?? 0) <= 3600;
    if (kind === "blitz") return fits(minutes, gain) ? clockPace(minutes!, gain ?? 0) : null;
    // A control without time ends the list; one without moves lasts to the end.
    const out: PlayStageDto[] = [];
    for (const s of stages) {
      if (!s.minutes) break;
      if (!fits(s.minutes, s.gain)) return null;
      const moves = s.moves && s.moves >= 1 ? Math.round(s.moves) : null;
      out.push({ moves, timeMs: Math.round(s.minutes * 60_000), incMs: Math.round((s.gain ?? 0) * 1000) });
      if (moves === null) break;
    }
    if (!out.length) return null;
    out[out.length - 1].moves = null;
    return { kind: "clock", stages: out };
  });

  function use(start: boolean) {
    if (!chosen) return;
    play.pace = chosen;
    if (!start) {
      play.closeOver();
      if (play.style === "modern") play.setup = true;
      else play.dialog ??= "new";
      return;
    }
    play.dialog = null;
    void play.begin(undefined, kind === "blitz" ? Math.round(Math.min(1440, Math.max(0, bonus ?? 0)) * 60_000) : 0);
  }
</script>

<Modal title={TITLES[kind]} onClose={() => play.closeOver()}>
  {#if kind === "blitz"}
    <div class="fields">
      <label>Time (minutes) <input type="number" min="0.5" step="0.5" bind:value={minutes} /></label>
      <label>Gain per move (seconds) <input type="number" min="0" bind:value={gain} /></label>
      {#if !play.settingRated}<label>Human bonus (minutes) <input type="number" min="0" bind:value={bonus} /></label>{/if}
    </div>
    <fieldset class="defaults">
      <legend>Defaults</legend>
      <div class="presets">
        {#each BLITZ_DEFAULTS as [min, sec] (min + "+" + sec)}
          <button
            aria-pressed={minutes === min && (gain ?? 0) === sec}
            onclick={() => {
              minutes = min;
              gain = sec;
            }}>{min} min{sec ? ` + ${sec} sec` : ""}</button
          >
        {/each}
      </div>
    </fieldset>
  {:else if kind === "long"}
    {#each stages as s, i (i)}
      <fieldset>
        <legend>{["First", "Second", "Third"][i]} time control</legend>
        <div class="fields">
          <label>Time (minutes) <input type="number" min="0" bind:value={s.minutes} /></label>
          {#if i < 2}<label>Moves <input type="number" min="1" placeholder="All" bind:value={s.moves} /></label>{/if}
          <label>Gain per move (seconds) <input type="number" min="0" bind:value={s.gain} /></label>
        </div>
      </fieldset>
    {/each}
  {:else if kind === "time"}
    <div class="fields"><label>Seconds for each engine move <input type="number" min="0.1" step="0.5" bind:value={seconds} /></label></div>
    <p>There are no clocks.</p>
  {:else}
    <div class="fields"><label>Depth of each engine move <input type="number" min="1" max="60" bind:value={depth} /></label></div>
    <p>There are no clocks.</p>
  {/if}
  {#snippet actions()}
    <button onclick={() => play.closeOver()}>Cancel</button>
    <button class="btn" disabled={!chosen} onclick={() => use(false)}>{play.settingTheme || play.settingRated ? "Use this time" : "More settings…"}</button>
    {#if !play.settingTheme && !play.settingRated}
      <button class="primary" disabled={!chosen || !play.canBegin} onclick={() => use(true)}>Start game</button>
    {/if}
  {/snippet}
</Modal>

<style>
  .fields {
    display: grid;
    gap: 7px;
  }

  label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
  }

  input {
    width: 84px;
    text-align: right;
  }

  fieldset {
    margin: 0 0 10px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    padding: 6px 12px 10px;
  }

  legend {
    padding: 0 4px;
    color: var(--ink-soft);
    font-size: 13px;
  }

  .presets {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 6px;
  }

  .defaults {
    margin-top: 12px;
  }

  .presets button {
    padding: 5px 2px;
    background: var(--panel);
  }

  .presets [aria-pressed="true"] {
    border-color: var(--felt);
    background: var(--felt-soft);
  }

  .btn {
    border-color: var(--rule);
  }

  p {
    margin: 10px 0 0;
    color: var(--ink-soft);
  }
</style>
