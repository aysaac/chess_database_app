<script lang="ts">
  // What a new game is like: in the Modern style's panel, or in Classic's dialog.
  import { clockPace, NO_CLOCK, paceLabel, ratingText, SPEED_NAMES, TIMES } from "../../play";
  import { play, type PlayColour } from "../../stores/play.svelte";
  import OpponentPicker from "./OpponentPicker.svelte";
  import StartPicker from "./StartPicker.svelte";

  let { theme = false, board = false }: { /** For Theme blitz. */ theme?: boolean; /** In a dialog, with a board of its own. */ board?: boolean } = $props();

  const STEP = 10;
  const range = $derived(play.eloRange);
  // One step above the strongest rating is full strength.
  const top = $derived(range ? range.max + (play.rated ? 0 : STEP) : 0);
  const mine = $derived(play.myRating);
  const now = $derived(paceLabel(play.pace));
  const listed = $derived(TIMES.some((t) => paceLabel(clockPace(t.min, t.inc)) === now) || now === paceLabel(NO_CLOCK));
  const COLOURS: [PlayColour, string][] = [
    ["white", "White"],
    ["random", "Random"],
    ["black", "Black"],
  ];
</script>

<div class="form" class:wide={board}>
  <StartPicker tree={theme} {board} />

  <div class="rest">
  <section>
    <h3>Opponent <output>{(play.rated ? play.ratedElo : play.elo) ?? "Full strength"}</output></h3>
    {#if play.engine === null}
      <p class="soft">No engine is set up. Add one on the ribbon’s Engine page.</p>
    {:else}
      {#if play.engine}<OpponentPicker bind:value={play.opponent} styles={!play.rated} />{/if}
      {#if range}
      <input
        type="range"
        min={range.min}
        max={top}
        step={STEP}
        value={play.elo ?? top}
        aria-label="Opponent’s rating"
        oninput={(e) => {
          // It stops at the last whole step, which may be short of the top.
          const elo = e.currentTarget.valueAsNumber;
          play.elo = elo + STEP > top ? null : elo;
        }}
      />
    {:else if play.engine}
      <p class="soft">{play.engine.name} can’t play weaker than it is.</p>
      {/if}
    {/if}
  </section>

  <section>
    <h3>Time</h3>
    <div class="times">
      {#each TIMES as t (t.min + "+" + t.inc)}
        <button
          aria-pressed={now === paceLabel(clockPace(t.min, t.inc))}
          onclick={() => (play.pace = clockPace(t.min, t.inc))}
        >
          <b>{t.min}+{t.inc}</b><small>{t.name}</small>
        </button>
      {/each}
    </div>
    <div class="chips">
      <button aria-pressed={now === paceLabel(NO_CLOCK)} onclick={() => (play.pace = NO_CLOCK)}>No clock</button>
      <button aria-pressed={!listed} onclick={() => play.openOver("blitz")}>{listed ? "Custom…" : now}</button>
    </div>
  </section>

  <section>
    <h3>You play</h3>
    <div class="chips">
      {#each COLOURS as [id, label] (id)}
        <button aria-pressed={play.colour === id} onclick={() => play.choose(id)}>
          {id === "random" && play.start ? "Side to move" : label}
        </button>
      {/each}
    </div>
  </section>

  {#if !theme}
    <section>
      <h3>Game</h3>
      <div class="chips">
        <button aria-pressed={!play.rated} onclick={() => (play.rated = false)}>Casual</button>
        <button
          aria-pressed={play.rated}
          disabled={!play.canRate}
          title={play.canRate ? "It counts for your rating" : "The engine can’t be held to a rating"}
          onclick={() => (play.rated = true)}>Rated</button
        >
      </div>
    </section>
  {/if}

  {#if theme}
    <label class="check"><input type="checkbox" bind:checked={play.changeSides} /> Change sides after each game</label>
  {/if}
  {#if play.rated}
    <p class="mine">
      {#if mine}
        <span>Your {SPEED_NAMES[mine.speed].toLowerCase()} rating: <b>{ratingText(mine.rating, mine.provisional)}</b></span>
      {:else if play.ratingsError}
        <span role="alert">{play.ratingsError}</span>
      {/if}
      <button class="link" onclick={() => play.openOver("ratings")}>All ratings</button>
    </p>
    <p class="soft">From the usual position, without hints, takebacks or pauses. Leaving the game loses it.</p>
    <label class="check">
      <input type="checkbox" checked={play.fast} onchange={(e) => (play.fast = e.currentTarget.checked)} />
      The opponent plays fast
    </label>
  {:else}
  <label class="check">
    <input type="checkbox" checked={play.coach} onchange={(e) => void play.setCoach(e.currentTarget.checked)} />
    Coach warns me before a blunder
  </label>
  {/if}
  <label class="name">
    Your name in saved games
    <input type="text" placeholder="You" maxlength="60" value={play.name} oninput={(e) => (play.name = e.currentTarget.value)} />
  </label>
  </div>
</div>

<style>
  .form,
  .rest {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .form.wide {
    display: grid;
    grid-template-columns: 320px minmax(0, 1fr);
    gap: 24px;
  }

  @media (max-width: 760px) {
    .form.wide {
      grid-template-columns: minmax(0, 1fr);
    }
  }

  h3 {
    display: flex;
    justify-content: space-between;
    margin: 0 0 7px;
    font-size: 14px;
    font-weight: 600;
  }

  p {
    margin: 0;
  }

  .soft,
  small {
    color: var(--ink-soft);
  }

  input[type="range"] {
    width: 100%;
    margin: 0;
    padding: 0;
    accent-color: var(--felt);
  }

  .times {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 6px;
    margin-bottom: 6px;
  }

  .times button {
    display: grid;
    justify-items: center;
    padding: 6px 4px;
    line-height: 1.25;
  }

  .times b {
    font-size: 18px;
    font-weight: 500;
  }

  .chips {
    display: flex;
    gap: 6px;
  }

  .chips button {
    flex: 1;
    padding: 6px;
  }

  .times button,
  .chips button {
    background: var(--panel);
  }

  .times button:hover,
  .chips button:hover {
    background: var(--felt-soft);
  }

  [aria-pressed="true"] {
    border-color: var(--felt);
    background: var(--felt-soft);
    font-weight: 600;
  }

  .check {
    display: flex;
    align-items: center;
    gap: 7px;
  }

  .mine {
    display: flex;
    justify-content: space-between;
    gap: 10px;
  }

  .link {
    padding: 0;
    color: var(--felt);
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .name {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }

  .name input {
    width: 150px;
    min-width: 0;
  }
</style>
