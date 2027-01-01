<script lang="ts">
  // The player's rating at each time control, and the games it's from (PLAY-06).
  import { ratingText, signed, SPEED_NAMES } from "../../play";
  import { play } from "../../stores/play.svelte";
  import Modal from "../Modal.svelte";

  const r = $derived(play.ratings);
  const SCORES = { won: "Won", drawn: "Drawn", lost: "Lost" } as const;
</script>

<Modal title="Your ratings" onClose={() => play.closeOver()} width="640px">
  {#if r}
    <table>
      <thead><tr><th>Time control</th><th class="n">Rating</th><th class="n">Games</th><th class="n">Won</th><th class="n">Drawn</th><th class="n">Lost</th></tr></thead>
      <tbody>
        {#each r.speeds as s (s.speed)}
          <tr>
            <td>{SPEED_NAMES[s.speed]}</td>
            <td class="n">{#if s.games}<b>{ratingText(s.rating, s.provisional)}</b>{:else}–{/if}</td>
            <td class="n">{s.games}</td>
            <td class="n">{s.won}</td>
            <td class="n">{s.drawn}</td>
            <td class="n">{s.lost}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    <p>A rating with a question mark is from fewer than ten games.</p>
    {#if r.games.length}
      <h3>Last games</h3>
      <div class="games">
        <table>
          <thead><tr><th>Date</th><th>Time control</th><th>Opponent</th><th>Result</th><th class="n">Rating</th></tr></thead>
          <tbody>
            {#each r.games as g, i (i)}
              <tr>
                <td>{g.date.replaceAll(".", "-")}</td>
                <td>{SPEED_NAMES[g.speed]}</td>
                <td>{g.opponent} ({g.elo})</td>
                <td>{SCORES[g.score]} {g.how}</td>
                <td class="n">{g.after} ({signed(g.after - g.before)})</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  {:else}
    <p role="status">{play.ratingsError || "Reading your ratings…"}</p>
  {/if}
  {#snippet actions()}<button class="primary" onclick={() => play.closeOver()}>Close</button>{/snippet}
</Modal>

<style>
  table {
    width: 100%;
    border-collapse: collapse;
  }

  th {
    color: var(--ink-soft);
    font-size: 13px;
    font-weight: 400;
    text-align: left;
  }

  th,
  td {
    padding: 4px 8px;
    border-bottom: 1px solid var(--rule);
  }

  .n {
    font-variant-numeric: tabular-nums;
    text-align: right;
  }

  .games {
    max-height: 260px;
    overflow-y: auto;
  }

  h3 {
    margin: 16px 0 6px;
    font-size: 14px;
  }

  p {
    margin: 10px 0 0;
    color: var(--ink-soft);
  }
</style>
