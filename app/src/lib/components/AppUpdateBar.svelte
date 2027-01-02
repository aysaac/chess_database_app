<script lang="ts">
  // The library's offer of a newer version of the app (INF-05): under its
  // header, until it's installed or put off with "Later".
  import { appUpdate } from "../stores/appUpdate.svelte";

  const percent = $derived(appUpdate.progress === null ? null : Math.floor(appUpdate.progress * 100));
</script>

{#if appUpdate.available && appUpdate.available !== appUpdate.dismissed}
  <div class="bar" role="region" aria-label="App update">
    <div class="text" role="status">
      {#if appUpdate.step === "downloading"}
        Downloading version {appUpdate.available}…
      {:else if appUpdate.step === "waiting"}
        Version {appUpdate.available} installs once the other windows are closed.
      {:else if appUpdate.step === "installing"}
        Installing version {appUpdate.available}. The app restarts by itself.
      {:else if appUpdate.needsRestart}
        Version {appUpdate.available} is installed and starts the next time you open the app.
        {#if appUpdate.error}<span class="error">{appUpdate.error}</span>{/if}
      {:else if appUpdate.error}
        <span class="error">{appUpdate.error}</span>
      {:else}
        Version {appUpdate.available} is available. You have {appUpdate.current}.
      {/if}
    </div>
    {#if appUpdate.step === "downloading"}
      <progress aria-label="Download" max="100" value={percent ?? undefined}></progress>
      <span class="percent">{percent === null ? "" : `${percent}%`}</span>
      <button onclick={() => appUpdate.stop()}>Cancel</button>
    {:else if appUpdate.step === "waiting"}
      <button onclick={() => appUpdate.stop()}>Cancel</button>
    {:else if appUpdate.step !== "installing"}
      <button onclick={() => appUpdate.openPage()}>{appUpdate.error ? "Releases page" : "What's new"}</button>
      <button onclick={() => appUpdate.later()}>Later</button>
      <button
        class="primary"
        title={appUpdate.needsRestart
          ? "Close the other windows and restart the app as the new version"
          : "Download it, close the other windows and restart the app as the new version"}
        disabled={appUpdate.busy}
        onclick={() => appUpdate.update()}
        >{appUpdate.needsRestart ? "Restart now" : appUpdate.error ? "Try again" : "Update and restart"}</button
      >
    {/if}
  </div>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    flex: none;
    min-height: 44px;
    padding: 6px 14px;
    background: var(--felt-soft);
    border-bottom: 1px solid var(--rule);
  }

  .text {
    flex: 1;
    min-width: 200px;
  }

  .error {
    color: var(--danger);
  }

  progress {
    width: 180px;
    accent-color: var(--felt);
  }

  .percent {
    min-width: 36px;
    font-variant-numeric: tabular-nums;
  }
</style>
