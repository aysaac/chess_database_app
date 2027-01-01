<script lang="ts">
  // Resign, confirmed where it was pressed, as on Lichess: the flag turns red
  // with a cross beside it, and goes back by itself after a moment.
  import type { Snippet } from "svelte";
  import { play } from "../../stores/play.svelte";
  import Icon from "../Icon.svelte";

  /** `children` draws the button as it is at first; it calls `ask`. */
  let { ribbon = false, children }: { ribbon?: boolean; children: Snippet<[on: boolean, ask: () => void]> } = $props();

  const WAIT_MS = 3000;
  const on = $derived(play.against && !!play.game?.started && !play.game.outcome);
  /** The game it was asked about. */
  let asked = $state<number | null>(null);
  const asking = $derived(on && asked !== null && asked === play.game?.game);

  $effect(() => {
    if (asked === null) return;
    const timer = setTimeout(() => (asked = null), WAIT_MS);
    return () => clearTimeout(timer);
  });
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && (asked = null)} />

{#if asking}
  <div class="ask" class:ribbon role="group" aria-label="Give up this game?">
    <button
      class="yes"
      aria-label="Yes, resign"
      title="Yes, resign"
      onkeydown={(e) => {
        // Enter still held from Resign isn't an answer.
        if (e.repeat) e.preventDefault();
      }}
      {@attach (b) => b.focus({ preventScroll: true })}
      onclick={() => {
        asked = null;
        void play.resign();
      }}><Icon name="flag" size={ribbon ? 16 : 20} />{#if ribbon}Resign{/if}</button
    >
    <button
      class="no"
      aria-label="Keep playing"
      title="Keep playing"
      onclick={(e) => {
        e.stopPropagation();
        asked = null;
      }}><Icon name="x" size={16} /></button
    >
  </div>
{:else}
  {@render children(on, () => (asked = play.game?.game ?? null))}
{/if}

<style>
  .ask {
    display: flex;
    align-items: stretch;
    min-width: 0;
    padding: 4px 0 4px 4px;
  }

  .ask.ribbon {
    height: 24px;
    padding: 0;
  }

  .yes {
    display: flex;
    flex: 1;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-width: 0;
    padding: 0 6px;
    border-radius: 5px;
    background: var(--danger);
    color: var(--paper);
  }

  .yes:hover:not(:disabled) {
    background: color-mix(in srgb, var(--danger) 86%, var(--ink));
  }

  .no {
    display: grid;
    flex: none;
    place-items: center;
    width: 22px;
    padding: 0;
    color: var(--ink-soft);
  }
</style>
