<script lang="ts">
  // The search dialog's Material section (SRCH-06): how many of each piece
  // both sides have, and when in the game.
  import { clamp, hasMaterial, type MaterialForm, PIECES, setEnd } from "../material";

  let { form = $bindable() }: { form: MaterialForm } = $props();

  // Open from the start when the last search was for material.
  // svelte-ignore state_referenced_locally
  let open = $state(hasMaterial(form));

  const SIDES = [
    { id: "white", name: "White" },
    { id: "black", name: "Black" },
  ] as const;

  /** Takes a changed number; the field shows what was made of it. */
  function numberFrom(e: Event, low: number, high: number): number | null {
    const input = e.currentTarget as HTMLInputElement;
    const n = clamp(input.value, low, high);
    input.value = n === null ? "" : String(n);
    return n;
  }
</script>

<details class="wide material" bind:open>
  <summary>Material{hasMaterial(form) ? ": pieces chosen" : ""}</summary>
  <div class="counts" role="group" aria-label="Pieces on the board">
    <span></span>
    {#each SIDES as side (side.id)}<span class="side">{side.name}</span>{/each}
    {#each PIECES as piece (piece.id)}
      <span class="piece">{piece.name}</span>
      {#each SIDES as side (side.id)}
        {@const cell = form[side.id][piece.id]}
        {@const what = `${side.name}: ${piece.name.toLowerCase()}`}
        <span class="ends">
          {#each ["min", "max"] as const as end (end)}
            {#if end === "max"}<span aria-hidden="true">to</span>{/if}
            <input
              type="number"
              min="0"
              max={piece.most}
              aria-label="{what}, {end === 'min' ? 'at least' : 'at most'}"
              placeholder={form.nothingElse && !(piece.id === "minors") ? "0" : "any"}
              value={cell[end]}
              onchange={(e) =>
                (form[side.id][piece.id] = setEnd(cell, end, numberFrom(e, 0, piece.most)))}
            />
          {/each}
        </span>
      {/each}
    {/each}
  </div>
  <label class="check"><input type="checkbox" bind:checked={form.nothingElse} /> No pieces other than these</label>
  <label class="check"><input type="checkbox" bind:checked={form.eitherColor} /> Either side may be White</label>
  <label class="check"><input type="checkbox" bind:checked={form.atEnd} /> Only when the game ends with it</label>
  <div class="when">
    <label
      >From move <input
        type="number"
        min="1"
        max="999"
        value={form.fromMove}
        onchange={(e) => (form.fromMove = numberFrom(e, 1, 999))}
      /></label
    >
    <label title="2 or more leaves out material that's there only until the recapture"
      >For at least <input
        type="number"
        min="1"
        max="999"
        value={form.minHalfMoves}
        onchange={(e) => (form.minHalfMoves = numberFrom(e, 1, 999))}
      /> half-moves in a row</label
    >
  </div>
</details>

<style>
  .material {
    grid-column: 1 / -1;
  }

  summary {
    font-size: 13px;
    color: var(--ink-soft);
    cursor: pointer;
  }

  .counts {
    display: grid;
    grid-template-columns: 1fr auto auto;
    align-items: center;
    gap: 3px 22px;
    margin: 6px 0 8px;
    font-size: 13px;
  }

  .side {
    color: var(--ink-soft);
  }

  .ends {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--ink-soft);
  }

  input[type="number"] {
    width: 62px;
    color: var(--ink);
    font-size: 13px;
  }

  label {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }

  .check {
    margin-top: 3px;
  }

  .when {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 22px;
    margin-top: 6px;
  }
</style>
