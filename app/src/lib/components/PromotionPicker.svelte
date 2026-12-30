<script lang="ts">
  import { onMount } from "svelte";

  let { color, onPick }: { color: "white" | "black"; onPick: (role: string | null) => void } =
    $props();

  const roles = [
    { role: "q", name: "queen", label: "Queen" },
    { role: "r", name: "rook", label: "Rook" },
    { role: "b", name: "bishop", label: "Bishop" },
    { role: "n", name: "knight", label: "Knight" },
  ];

  let picker: HTMLDivElement;
  onMount(() => (picker.querySelector("button") as HTMLButtonElement | null)?.focus());

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") onPick(null);
    // Ctrl+N is a command, not a knight.
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const hit = roles.find((r) => r.role === e.key.toLowerCase());
    if (hit) onPick(hit.role);
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="scrim" role="presentation" onclick={() => onPick(null)}>
  <!-- cg-wrap: chessground's piece images are scoped to it. -->
  <div class="picker cg-wrap" role="dialog" aria-label="Promote to" bind:this={picker}>
    {#each roles as r (r.role)}
      <button
        title={`${r.label} (${r.role.toUpperCase()})`}
        onclick={(e) => {
          e.stopPropagation();
          onPick(r.role);
        }}
      >
        <piece class={`${color} ${r.name}`}></piece>
      </button>
    {/each}
  </div>
</div>

<style>
  .scrim {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--paper) 55%, transparent);
    z-index: 10;
    /* The picker is sized from the board, so it fits small boards too. */
    container-type: size;
  }

  .picker {
    /* Four buttons plus gaps and padding fill at most ~90% of the board. */
    --button: min(72px, calc((90cqmin - 34px) / 4));
    display: grid;
    grid-template-columns: repeat(4, var(--button));
    gap: 6px;
    padding: 8px;
    background: var(--paper);
    border: 1px solid var(--rule);
    border-radius: 6px;
  }

  button {
    width: var(--button);
    height: var(--button);
    padding: calc(var(--button) / 12);
    border-color: var(--rule);
  }

  .picker piece {
    position: static;
    display: block;
    width: 100%;
    height: 100%;
    transform: none;
  }
</style>
