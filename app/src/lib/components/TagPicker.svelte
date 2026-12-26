<script lang="ts" generics="T extends string">
  // The menu that gives games medals (GAME-11) or marks (DB-11) and takes
  // them, for the rows selected in the game list and for the open game. It
  // stays open, so several can be given; each click is saved at once.
  import { onMount, tick } from "svelte";

  let {
    items,
    given,
    rows,
    removeAll,
    label,
    opener,
    place,
    onChange,
    onClose,
  }: {
    items: { id: T; name: string; color?: boolean }[];
    /** The ones shown as given. */
    given: T[];
    /** Items in a column; they fill two, downwards. */
    rows: number;
    /** What the last item says: takes them all. */
    removeAll: string;
    label: string;
    /** Gets the focus back; a press on it is its own to handle. */
    opener: () => HTMLElement | undefined;
    place: (box: HTMLElement) => { left: number; top: number };
    /** Gives (`on`) or takes some; resolves with whether it worked. */
    onChange: (which: T[], on: boolean) => Promise<boolean>;
    onClose: () => void;
  } = $props();

  let box: HTMLDivElement;
  let pos = $state<{ left: number; top: number } | null>(null);
  let busy = $state(false);

  async function change(which: T[], on: boolean) {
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

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      const back = opener();
      onClose();
      back?.focus();
      return;
    }
    const steps: Record<string, number> = { ArrowDown: 1, ArrowUp: -1, ArrowRight: rows, ArrowLeft: -rows };
    const step = steps[e.key];
    if (!step) return;
    const aside = Math.abs(step) !== 1;
    e.preventDefault();
    e.stopPropagation();
    const buttons = [...box.querySelectorAll<HTMLElement>("button")];
    const i = buttons.indexOf(document.activeElement as HTMLElement);
    // Sideways only to an item next to it; up and down through all of them.
    if (aside && (i >= items.length || i + step < 0 || i + step >= items.length)) return;
    buttons[(i + step + buttons.length) % buttons.length]?.focus();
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
  <div class="grid" role="none" style:grid-template-rows="repeat({rows}, auto)">
    {#each items as m (m.id)}
      {@const on = given.includes(m.id)}
      <button role="menuitemcheckbox" aria-checked={on} onclick={() => change([m.id], !on)}>
        <span class="tick" aria-hidden="true">{on ? "✓" : ""}</span>{#if m.color}<span
            class="swatch"
            style:background="var(--mark-{m.id})"
            aria-hidden="true"
          ></span>{/if}{m.name}
      </button>
    {/each}
  </div>
  <hr />
  <button role="menuitem" onclick={() => change(items.map((m) => m.id), false)}>
    <span class="tick"></span>{removeAll}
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

  .swatch {
    align-self: center;
    width: 12px;
    height: 12px;
    margin-right: 7px;
    border-radius: 3px;
  }

  hr {
    margin: 4px 0;
    border: 0;
    border-top: 1px solid var(--rule);
  }
</style>
