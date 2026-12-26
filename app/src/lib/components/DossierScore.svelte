<script lang="ts">
  // The cells of a score in the player dossier's tables (REF-01): games, the
  // won/drawn/lost bar and the percentage. The bar's numbers are its tooltip.
  import type { DossierScoreDto } from "../bindings/DossierScoreDto";
  import { barTitle, barWidths, percent } from "../dossier";
  import { formatCount } from "../format";

  let { score }: { score: DossierScoreDto } = $props();

  const widths = $derived(barWidths(score));
  const title = $derived(barTitle(score));
</script>

<td class="num">{formatCount(score.games)}</td>
<td class="bar-col">
  <span class="score-bar" role="img" aria-label={title} {title}>
    <span class="won" style:width="{widths[0]}%"></span><span class="drawn" style:width="{widths[1]}%"
    ></span><span class="lost" style:width="{widths[2]}%"></span>
  </span>
</td>
<td class="num">{percent(score.score)}</td>

<style>
  .score-bar {
    display: flex;
    height: 10px;
    border: 1px solid var(--rule);
    border-radius: 2px;
    overflow: hidden;
    background: var(--panel);
  }

  .won {
    background: var(--felt);
  }

  .drawn {
    background: color-mix(in srgb, var(--ink-soft) 45%, var(--paper));
  }

  .lost {
    background: var(--danger);
  }
</style>
