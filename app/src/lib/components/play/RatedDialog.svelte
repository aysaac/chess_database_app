<script lang="ts">
  // Fritz's Rated game (PLAY-06): the player's record at the time set, and how strong the opponent is.
  import { paceLabel, ratingText, SPEED_NAMES } from "../../play";
  import { play } from "../../stores/play.svelte";
  import Modal from "../Modal.svelte";
  import OpponentPicker from "./OpponentPicker.svelte";

  const range = $derived(play.eloRange);
  const mine = $derived(play.myRating);
  const score = $derived(mine?.games ? `${Math.round(((mine.won + mine.drawn / 2) / mine.games) * 100)}%` : "–");
</script>

<Modal title="Rated game" onClose={() => play.closeOver()}>
  {#if play.engine}<OpponentPicker value={null} styles={false} />{/if}
  {#if play.engine && !range}
    <p>{play.engine.name} can’t be held to a rating, so its games can’t be rated. Choose another engine.</p>
  {:else}
    <dl>
      <dt>Time</dt>
      <dd>
        {paceLabel(play.pace)}{mine ? `, ${SPEED_NAMES[mine.speed].toLowerCase()}` : ""}
        <button class="btn" onclick={() => play.openOver("blitz")}>Change…</button>
      </dd>
      {#if mine}
        <dt>Your rating</dt>
        <dd><b>{ratingText(mine.rating, mine.provisional)}</b></dd>
        <dt>Games</dt>
        <dd>{mine.games}</dd>
        <dt>Score</dt>
        <dd>{score}</dd>
      {/if}
    </dl>
    {#if range}
      <label class="strength">
        <span>Opponent’s rating <output>{play.ratedElo}</output></span>
        <input
          type="range"
          min={range.min}
          max={range.max}
          step="10"
          value={play.ratedElo}
          aria-label="Opponent’s rating"
          oninput={(e) => (play.elo = e.currentTarget.valueAsNumber + 10 > range.max ? null : e.currentTarget.valueAsNumber)}
        />
      </label>
    {/if}
    <label class="check"><input type="checkbox" checked={play.fast} onchange={(e) => (play.fast = e.currentTarget.checked)} /> The opponent plays fast</label>
    <p>You get a colour by chance. No hints, takebacks or pauses, and leaving the game loses it.</p>
  {/if}
  {#snippet actions()}
    <button onclick={() => play.closeOver()}>Cancel</button>
    <button class="primary" disabled={!play.canRate || play.pace.kind !== "clock" || play.starting} onclick={() => play.beginRated("random")}>Start game</button>
  {/snippet}
</Modal>

<style>
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    align-items: center;
    gap: 7px 24px;
    margin: 0 0 14px;
  }

  dt {
    color: var(--ink-soft);
  }

  dd {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 10px;
    margin: 0;
    font-variant-numeric: tabular-nums;
  }

  .strength {
    display: grid;
    gap: 5px;
    margin-bottom: 12px;
  }

  .strength span {
    display: flex;
    justify-content: space-between;
  }

  input[type="range"] {
    width: 100%;
    margin: 0;
    padding: 0;
    accent-color: var(--felt);
  }

  .check {
    display: flex;
    align-items: center;
    gap: 7px;
  }

  .btn {
    border-color: var(--rule);
  }

  p {
    margin: 12px 0 0;
    color: var(--ink-soft);
  }
</style>
