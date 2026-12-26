<script lang="ts">
  // Builds a Polyglot opening book (IO-06) from the open database.
  import type { BookWeightsDto } from "../bindings/BookWeightsDto";
  import { formatCount } from "../format";
  import { book } from "../stores/book.svelte";
  import { db } from "../stores/db.svelte";
  import Modal from "./Modal.svelte";

  let { onClose }: { onClose: () => void } = $props();

  const MAX_MOVES = 200;
  let maxMoves = $state<number | null>(20);
  let minGames = $state<number | null>(3);
  let weights = $state<BookWeightsDto>("results");
  let filtered = $state(!!db.info?.filter);

  const whole = (n: number | null, max: number) => n !== null && Number.isInteger(n) && n >= 1 && n <= max;
  const valid = $derived(whole(maxMoves, MAX_MOVES) && whole(minGames, 1_000_000));

  async function build() {
    if (!valid) return;
    const options = {
      maxMoves: maxMoves!,
      minGames: minGames!,
      weights,
      filtered: filtered && !!db.info?.filter,
    };
    if (await book.buildDialog(options)) onClose();
  }
</script>

<Modal title="Build an opening book" {onClose} width="480px">
  <div class="fields">
    <p>
      Makes a Polyglot book (.bin), which chess engines and other programs read too, from the games of
      {db.info?.name ?? "the open database"}. It opens in the Book tab when it's done.
    </p>
    {#if db.info?.filter}
      <label>
        Games
        <select bind:value={filtered}>
          <option value={true}>The {formatCount(db.info.filter.count)} games in the list</option>
          <option value={false}>All games of the database</option>
        </select>
      </label>
    {/if}
    <label>
      Moves of each game to include
      <input name="maxMoves" type="number" min="1" max={MAX_MOVES} bind:value={maxMoves} />
    </label>
    <label>
      Leave out moves played in fewer games than
      <input name="minGames" type="number" min="1" bind:value={minGames} />
    </label>
    <label>
      Play a move more often the more
      <select name="weights" bind:value={weights}>
        <option value="results">it scored (moves that only lost are left out)</option>
        <option value="games">games it was played in</option>
      </select>
    </label>
  </div>
  {#snippet actions()}
    <button onclick={onClose}>Cancel</button>
    <button class="primary" disabled={!valid || !db.info} onclick={build}>Build book…</button>
  {/snippet}
</Modal>

<style>
  .fields {
    display: grid;
    gap: 12px;
  }

  p {
    margin: 0;
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    color: var(--ink-soft);
    font-size: 13px;
  }

  input,
  select {
    font-size: 14px;
  }

  input {
    width: 8em;
  }
</style>
