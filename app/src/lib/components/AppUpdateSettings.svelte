<script lang="ts">
  // The settings' App updates section (INF-05), in the library's window.
  import { appUpdate } from "../stores/appUpdate.svelte";

  /** A check asked for here has answered: without one, "up to date" says nothing. */
  let checked = $state(false);

  async function check() {
    checked = false;
    await appUpdate.check();
    checked = appUpdate.error === null;
  }
</script>

<section>
  <h3>App updates</h3>
  {#if appUpdate.supported === false}
    <p>
      This copy (version {appUpdate.current}) can't update itself: it wasn't installed from a release that can.
    </p>
    <button onclick={() => appUpdate.openPage()}>Releases page</button>
  {:else}
    <label>
      <input type="checkbox" bind:checked={appUpdate.automatic} />
      Look for a new version when the app starts
    </label>
    <div class="row">
      <button disabled={appUpdate.busy} onclick={check}>
        {appUpdate.step === "checking" ? "Checking…" : "Check now"}
      </button>
      <span role="status">
        {#if appUpdate.error}
          {appUpdate.error}
        {:else if appUpdate.needsRestart}
          Version {appUpdate.available} is installed and starts the next time you open the app.
        {:else if appUpdate.available}
          Version {appUpdate.available} is available. Close Settings to update.
        {:else if checked}
          Version {appUpdate.current} is the latest.
        {:else if appUpdate.current}
          You have version {appUpdate.current}.
        {/if}
      </span>
    </div>
  {/if}
</section>

<style>
  section {
    margin-top: 18px;
  }

  h3 {
    margin: 0 0 8px;
    font-size: 13px;
    font-weight: 600;
    color: var(--ink-soft);
  }

  p {
    margin: 0 0 8px;
  }

  label,
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
  }

  label {
    cursor: pointer;
  }
</style>
