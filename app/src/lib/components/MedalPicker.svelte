<script lang="ts">
  // The menu that gives games medals and takes them (GAME-11), for the
  // rows selected in the game list and for the open game. It stays open, so
  // several can be given; each click is saved at once.
  import { onMount, tick } from "svelte";
  import type { MedalDto } from "../bindings/MedalDto";
  import { MEDALS } from "../medals";

  let {
    medals,
    label,
    opener,
    place,
    onChange,
    onClose,
  }: {
    /** The ones shown as given. */
    medals: MedalDto[];
    label: string;
    /** Gets the focus back; a press on it is its own to handle. */
    opener: () => HTMLElement | undefined;
    place: (box: HTMLElement) => { left: number; top: number };
    /** Gives (`on`) or takes medals; resolves with whether it worked. */
    onChange: (medals: MedalDto[], on: boolean) => Promise<boolean>;
    onClose: () => void;
  } = $props();

  let box: HTMLDivElement;
  let pos = $state<{ left: number; top: number } | null>(null);
  let busy = $state(false);

  async function change(which: MedalDto[], on: boolean) {
    // One at a time: the next one acts on what this one left.
    if (busy) return;
    busy = true;
    try {
      await onChange(which, on);
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    pos = place(box);
    tick().then(() => box?.querySelector("button")?.focus());
    const outside = (e: MouseEvent) => {
      const at = e.target as Node;
      const by = opener();
      if (!box.contains(at) && !(by instanceof HTMLButtonElement && by.contains(at))) onClose();
    };
    window.addEventListener("mousedown", outside, true);
    return () => window.removeEventListener("mousedown", outside, true);
  });

  // Two columns, filled downwards.
  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      const back = opener();
      onClose();
      back?.focus();
      return;
    }
    const steps: Record<string, number> = { ArrowDown: 1, ArrowUp: -1, ArrowRight: 8, ArrowLeft: -8 };
    const step = steps[e.key];
    if (!step) return;
    e.preventDefault();
    e.stopPropagation();
    const items = [...box.querySelectorAll<HTMLElement>("button")];
    const i = items.indexOf(document.activeElement as HTMLElement);
    items[(i + step + items.length) % items.length]?.focus();
  }
</script>

<div
  class="picker"
  role="menu"
  tabindex="-1"
  aria-label={label}
  style:left="{pos?.left ?? 0}px"
  style:top="{pos?.top ?? 0}px"
  style:visibility={pos ? null : "hidden"}
  onkeydown={onKey}
  bind:this={box}
>
  <p>{label}</p>
  <div class="grid" role="none">
    {#each MEDALS as m (m.id)}
      {@const on = medals.includes(m.id)}
      <button role="menuitemcheckbox" aria-checked={on} onclick={() => change([m.id], !on)}>
        <span class="tick" aria-hidden="true">{on ? "✓" : ""}</span>{m.name}
      </button>
    {/each}
  </div>
  <hr />
  <button role="menuitem" onclick={() => change(MEDALS.map((m) => m.id), false)}>
    <span class="tick"></span>Remove all medals
  </button>
</div>

<style>
  .picker {
    position: fixed;
    z-index: 100;
    max-width: calc(100vw - 16px);
    padding: 5px;
    background: var(--paper);
    border: 1px solid var(--rule);
    border-radius: 6px;
    box-shadow: 0 6px 20px color-mix(in srgb, var(--ink) 18%, transparent);
    font-size: 14px;
  }

  p {
    max-width: 340px;
    margin: 2px 8px 4px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    color: var(--ink-soft);
  }

  .grid {
    display: grid;
    grid-template-rows: repeat(8, auto);
    grid-auto-flow: column;
  }

  button {
    display: flex;
    text-align: left;
  }

  .picker > button {
    width: 100%;
  }

  .tick {
    width: 18px;
    color: var(--felt);
    font-weight: 700;
  }

  hr {
    margin: 4px 0;
    border: 0;
    border-top: 1px solid var(--rule);
  }
</style>
