<script lang="ts">
  // The header cells of a moves table's statistics, shared by the opening
  // tree (OPEN-01) and the Reference tab (OPEN-14). Styled by `.stats-table`
  // in app.css. `perf` adds the performance column; without `year` there's
  // none (an online tree doesn't say). `player`: the table is of one
  // player's games (REF-01), so the score is theirs and the Elo their
  // opponents'.
  let { perf = false, year = true, player = false }: { perf?: boolean; year?: boolean; player?: boolean } = $props();
</script>

<th scope="col" class="num">Games</th>
<th scope="col" class="num" title={player ? "The player's score" : "Score for the side to move"}>Score</th>
<th scope="col" class="bar-col">White · draw · Black</th>
<th scope="col" class="num" title={player ? "Average Elo of the opponents who have one, without unfinished games and forfeits" : "Average Elo of the players who chose the move"}
  >{player ? "Opp. Elo" : "Elo"}</th>
{#if perf}<th scope="col" class="num" title="Performance rating with the move">Perf</th>{/if}
{#if year}<th scope="col" class="num year" title="Last played">Year</th>{/if}
