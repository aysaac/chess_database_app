<script lang="ts">
  import { analysis } from "../stores/analysis.svelte";
  import { game } from "../stores/game.svelte";
  import type { PanelId } from "../stores/panels.svelte";
  import { training } from "../stores/training.svelte";
  import AnalysisPane from "./AnalysisPane.svelte";
  import BookPanel from "./BookPanel.svelte";
  import ListPane from "./ListPane.svelte";
  import NotationPanel from "./NotationPanel.svelte";
  import OpeningTree from "./OpeningTree.svelte";
  import PlanExplorer from "./PlanExplorer.svelte";
  import ReferencePanel from "./ReferencePanel.svelte";
  import TablebasePanel from "./TablebasePanel.svelte";
  import TrainingPanel from "./TrainingPanel.svelte";

  // What a panel (UI-19) shows.
  let { id }: { id: PanelId } = $props();
</script>

{#if training.covers(id)}
  <!-- It would give the moves to guess away (TRN-03). -->
  <p class="engine-off covered">
    Hidden while you guess the moves.
  </p>
{:else if id === "notation"}
  <NotationPanel />
{:else if id === "tree"}
  <OpeningTree />
{:else if id === "reference"}
  <!-- The Reference tab (OPEN-14). -->
  <ReferencePanel />
{:else if id === "training"}
  <!-- Replay training (TRN-03). -->
  <TrainingPanel />
{:else if id === "plans"}
  <!-- The Plan Explorer (OPEN-16). -->
  <PlanExplorer />
{:else if id === "book"}
  <!-- An opening book's moves (IO-06). -->
  <BookPanel />
{:else if id === "tablebase"}
  <!-- The online tablebase (NET-07). -->
  <TablebasePanel />
{:else if id === "analysis"}
  <!-- The engine's lines (ENG-02), while it runs. Its tab stays (UI-04: it
       can be dragged), with a line saying the engine is off. -->
  {#if analysis.status.running || analysis.starting}
    <AnalysisPane />
  {:else}
    <p class="engine-off">
      <span>The engine is off.</span>
      <button title="Start the engine (Ctrl+Shift+A)" disabled={!game.view} onclick={() => analysis.toggle()}
        >Analyze</button
      >
    </p>
  {/if}
{:else if id === "games"}
  <ListPane />
{/if}

<style>
  .engine-off {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px 10px;
    margin: 0;
    padding: 4px 10px 4px 14px;
    color: var(--ink-soft);
    font-size: 13px;
  }

  .engine-off button {
    padding: 1px 9px;
    border-color: var(--rule);
    color: var(--ink);
  }
</style>
