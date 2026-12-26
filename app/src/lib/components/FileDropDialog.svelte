<script lang="ts">
  // What to do with dropped files (IO-09): import the games into the open
  // database or a new one, as the import wizard (QOL-08) does, and why any
  // of the files can't be opened.
  import { untrack } from "svelte";
  import type { DroppedFileDto } from "../bindings/DroppedFileDto";
  import { fileCount } from "../fileDrop";
  import { db } from "../stores/db.svelte";
  import { fileDrop } from "../stores/fileDrop.svelte";
  import Modal from "./Modal.svelte";

  let { imports, problems }: { imports: DroppedFileDto[]; problems: DroppedFileDto[] } = $props();

  let into = $state<"open" | "new">(untrack(() => (db.info ? "open" : "new")));
  const title = $derived(
    imports.length ? `Import ${fileCount(imports)}` : problems.length === 1 ? "Can't open this file" : "Can't open these files",
  );
  const needsTarget = $derived(into === "new" && !fileDrop.target);
</script>

<Modal {title} onClose={() => fileDrop.close()} width="520px">
  {#if imports.length > 1}
    <ul class="files">
      {#each imports as f (f.path)}<li title={f.path}>{f.name}</li>{/each}
    </ul>
  {/if}

  {#if imports.length}
    <div class="choices">
      {#if db.info}
        <label>
          <input type="radio" name="drop-into" value="open" bind:group={into} />
          <span>Into the open database, <strong>{db.info.name}</strong></span>
        </label>
        <label>
          <input type="radio" name="drop-into" value="new" bind:group={into} />
          <span>Into a new database, in a window of its own</span>
        </label>
      {:else}
        <p>The games go into a new database.</p>
      {/if}
      {#if into === "new"}
        <div class="target">
          <span class="path" title={fileDrop.target}>{fileDrop.target || "No folder chosen"}</span>
          <button disabled={fileDrop.busy} onclick={() => fileDrop.chooseTarget()}>Change…</button>
        </div>
      {/if}
    </div>
    {#if fileDrop.error && into === "new"}<p class="error" role="alert">{fileDrop.error}</p>{/if}
  {/if}

  {#if problems.length}
    {#if imports.length}<p class="also">Can't open:</p>{/if}
    <ul class="problems">
      {#each problems as f (f.path)}
        <li title={f.path}><strong>{f.name}</strong> <span>{f.problem}</span></li>
      {/each}
    </ul>
  {/if}

  {#snippet actions()}
    {#if imports.length}
      <button disabled={fileDrop.busy} onclick={() => fileDrop.close()}>Cancel</button>
      <button class="primary" disabled={fileDrop.busy || needsTarget} onclick={() => fileDrop.confirm(into)}>Import</button>
    {:else}
      <button class="primary" onclick={() => fileDrop.close()}>Close</button>
    {/if}
  {/snippet}
</Modal>

<style>
  ul {
    max-height: 30vh;
    margin: 0 0 12px;
    padding: 0;
    overflow-y: auto;
    list-style: none;
    overflow-wrap: anywhere;
  }

  .files {
    padding: 6px 10px;
    border: 1px solid var(--rule);
    border-radius: 4px;
  }

  .choices {
    display: grid;
    /* Not as wide as a long path. */
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
  }

  label {
    display: flex;
    flex-direction: row;
    align-items: baseline;
    gap: 8px;
  }

  p {
    margin: 0;
  }

  .target {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .path {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink-soft);
    font-size: 13px;
  }

  .error {
    margin-top: 8px;
    color: var(--danger);
  }

  .also {
    margin: 14px 0 4px;
    font-weight: 600;
  }

  .problems {
    display: grid;
    gap: 8px;
    margin: 0;
  }

  .problems span {
    display: block;
    color: var(--ink-soft);
    font-size: 13px;
  }
</style>
