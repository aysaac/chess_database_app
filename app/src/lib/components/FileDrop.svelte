<script lang="ts">
  // Dropping files on the window (IO-09): the overlay while they're over it,
  // and the dialog after the drop. In both shells (App, LibraryHome).
  import { onMount } from "svelte";
  import { fileDrop } from "../stores/fileDrop.svelte";
  import FileDropDialog from "./FileDropDialog.svelte";

  let { library = false }: { library?: boolean } = $props();

  onMount(() => {
    const watching = fileDrop.watch(library);
    watching.catch((e) => console.error("couldn't watch for dropped files", e));
    return () => void watching.then((stop) => stop()).catch(() => {});
  });
</script>

{#if fileDrop.over}
  <div class="overlay" role="status">
    <div class="card">
      <strong>{fileDrop.over.title}</strong>
      {#if fileDrop.over.detail}<span>{fileDrop.over.detail}</span>{/if}
    </div>
  </div>
{/if}

{#if fileDrop.dialog}
  <FileDropDialog imports={fileDrop.dialog.imports} problems={fileDrop.dialog.problems} />
{/if}

<style>
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 400;
    display: grid;
    place-items: center;
    pointer-events: none;
    background: color-mix(in srgb, var(--felt) 22%, transparent);
    outline: 3px dashed var(--felt);
    outline-offset: -10px;
  }

  .card {
    display: grid;
    gap: 4px;
    max-width: min(480px, 90vw);
    padding: 18px 28px;
    text-align: center;
    background: var(--paper);
    border: 1px solid var(--rule);
    border-radius: 6px;
  }

  strong {
    font-family: var(--font-book);
    font-size: 19px;
  }

  span {
    overflow-wrap: anywhere;
    color: var(--ink-soft);
  }
</style>
