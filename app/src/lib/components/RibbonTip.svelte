<script lang="ts">
  // The ribbon's tooltips (UI-20), under the whole ribbon: the system's own
  // open over the buttons next to the one pointed at. While the pointer is
  // on a button its `title` is put aside, so the system shows none.
  import { onMount, tick } from "svelte";

  let { root }: { root: HTMLElement } = $props();

  const DELAY_MS = 500;
  let tip = $state<{ text: string; left: number; top: number } | null>(null);
  let box = $state<HTMLDivElement>();

  onMount(() => {
    let on: { element: HTMLElement; title: string } | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;

    function leave() {
      clearTimeout(timer);
      tip = null;
      // Not over a new one it was given meanwhile.
      if (on && !on.element.hasAttribute("title")) on.element.setAttribute("title", on.title);
      on = null;
    }

    async function show(element: HTMLElement, text: string) {
      // Its page or group went meanwhile.
      if (!element.isConnected) return;
      const at = element.getBoundingClientRect();
      tip = { text, left: at.left, top: Math.max(root.getBoundingClientRect().bottom, at.bottom) + 4 };
      await tick();
      if (tip && box) tip.left = Math.max(4, Math.min(at.left, window.innerWidth - box.offsetWidth - 8));
    }

    function over(e: PointerEvent) {
      const target = e.target as HTMLElement;
      if (on?.element.contains(target)) return;
      leave();
      // An open menu's items keep the system's: they're below the ribbon.
      const element = target.closest<HTMLElement>("[title]");
      if (!element || !root.contains(element) || element.closest("[data-popup]")) return;
      const title = element.title;
      on = { element, title };
      element.removeAttribute("title");
      if (root.querySelector("[data-popup]")) return;
      timer = setTimeout(() => void show(element, title), DELAY_MS);
    }

    // A key too: it may fold the ribbon or change what the button is.
    const press = () => {
      clearTimeout(timer);
      tip = null;
    };
    root.addEventListener("pointerover", over);
    root.addEventListener("pointerleave", leave);
    root.addEventListener("pointerdown", press);
    window.addEventListener("keydown", press);
    return () => {
      leave();
      root.removeEventListener("pointerover", over);
      root.removeEventListener("pointerleave", leave);
      root.removeEventListener("pointerdown", press);
      window.removeEventListener("keydown", press);
    };
  });
</script>

{#if tip}
  <div class="tip" role="tooltip" style:left="{tip.left}px" style:top="{tip.top}px" bind:this={box}>{tip.text}</div>
{/if}

<style>
  .tip {
    position: fixed;
    z-index: 70;
    width: max-content;
    max-width: 340px;
    padding: 5px 9px;
    border: 1px solid var(--rule);
    border-radius: 5px;
    background: var(--paper);
    box-shadow: 0 6px 20px color-mix(in srgb, var(--ink) 18%, transparent);
    font-size: 13px;
    pointer-events: none;
  }
</style>
