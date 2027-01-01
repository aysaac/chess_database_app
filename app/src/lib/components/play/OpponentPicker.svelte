<script lang="ts">
  // The eight opponents (PLAY-05): a face for each playing style, and the plain engine.
  import type { PlayOpponentDto } from "../../bindings/PlayOpponentDto";
  import { OPPONENTS, opponentOf } from "../../play";
  import { play } from "../../stores/play.svelte";
  import PlayerFace from "./PlayerFace.svelte";

  let {
    value = $bindable(),
    large = false,
    styles = true,
  }: { value: PlayOpponentDto | null; large?: boolean; /** Not for a rated game (PLAY-06), only the engine. */ styles?: boolean } = $props();
  const group = $props.id();
  /** The engine without a style: "Stockfish", "Lc0". */
  const plain = $derived(play.engine?.name.split(" ")[0] || opponentOf(null).name);
</script>

{#if styles}
  <div class="grid" class:large role="radiogroup" aria-label="Opponent">
    {#each OPPONENTS as o (o.id)}
      <label title={o.id && !play.hasStyles ? `${play.engine?.name ?? "The engine"} can’t show the lines a style chooses from` : o.says}>
        <input type="radio" name={group} checked={value === o.id} disabled={!!o.id && !play.hasStyles} onchange={() => (value = o.id)} />
        <PlayerFace opponent={o.id} size={large ? 60 : 34} />
        <span>{o.id ? o.name : plain}</span>
      </label>
    {/each}
  </div>
  <p class:large>{opponentOf(value).says}</p>
{:else}
  <p>A rated game is against the engine itself: a playing style would change its strength.</p>
{/if}
<div class="engine">
  <label for="{group}-engine">Engine</label>
  <select
    id="{group}-engine"
    value={play.engine?.id}
    onchange={(e) => {
      const id = e.currentTarget.value;
      // The default one stays the default one, whichever that is later.
      play.chooseEngine(play.engines?.find((x) => x.id === id)?.isDefault ? null : id);
    }}
  >
    {#each play.engines ?? [] as e (e.id)}<option value={e.id}>{e.name}</option>{/each}
  </select>
  <button type="button" title="Add an engine of yours, such as Leela Chess Zero: any program that speaks UCI" onclick={() => play.openOver("add-engine")}>Add…</button>
</div>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 6px;
  }

  .grid label {
    position: relative;
    display: grid;
    justify-items: center;
    gap: 3px;
    padding: 7px 0 5px;
    border: 1px solid transparent;
    border-radius: 6px;
    background: var(--panel);
    font-size: 13px;
    cursor: pointer;
  }

  .large label {
    gap: 5px;
    padding: 10px 6px 8px;
    font-size: 14px;
  }

  .grid label:hover:not(:has(:disabled)) {
    background: var(--felt-soft);
  }

  .grid label:has(:checked) {
    border-color: var(--felt);
    background: var(--felt-soft);
    box-shadow: inset 0 0 0 1px var(--felt);
  }

  .grid label:has(:focus-visible) {
    outline: 2px solid var(--felt);
    outline-offset: 2px;
  }

  .grid label:has(:disabled) {
    opacity: 0.5;
    cursor: default;
  }

  input {
    position: absolute;
    opacity: 0;
  }

  span {
    overflow: hidden;
    max-width: 100%;
    text-overflow: ellipsis;
  }

  .engine {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
  }

  select {
    flex: 1;
    min-width: 0;
  }

  p {
    margin: 7px 0 6px;
    font-size: 14px;
  }

  p.large {
    text-align: center;
  }
</style>
