<script lang="ts">
  // The Play zone's ribbon, the same in both styles (PLAY-13): Fritz's pages
  // and File menu, from commands.ts. Modern folds it to its tabs, over which
  // a page opens; Classic keeps it open.
  import { BOARD_BACKGROUNDS, BOARD_THEME_GROUPS } from "../../boardThemes";
  import { play } from "../../stores/play.svelte";
  import Icon from "../Icon.svelte";
  import RibbonButton from "../RibbonButton.svelte";
  import RibbonCheck from "../RibbonCheck.svelte";
  import RibbonDropdown from "../RibbonDropdown.svelte";
  import SwatchPicker from "../SwatchPicker.svelte";
  import ResignButton from "./ResignButton.svelte";
  import { fileMenu, pages, type Command, type MenuItem } from "./commands";

  let page = $state("home");
  /** The folded ribbon's page is open over the window. */
  let dropped = $state(false);
  let root: HTMLElement;

  const all = $derived(pages());
  const shown = $derived(all.find((p) => p.id === page) ?? all[0]);
  const open = $derived(play.ribbonOpen || dropped);

  function choose(id: string) {
    dropped = !play.ribbonOpen && !(dropped && page === id);
    page = id;
  }
  /** A command was chosen: the page opened over the window goes. */
  function onClick(e: MouseEvent) {
    const button = (e.target as HTMLElement).closest("button");
    if (!button || button.hasAttribute("aria-expanded") || button.getAttribute("role") === "checkbox") return;
    dropped = false;
  }
</script>

<svelte:window
  onmousedown={(e) => {
    if (dropped && !root.contains(e.target as Node)) dropped = false;
  }}
  onkeydown={(e) => {
    if (e.key === "Escape") dropped = false;
  }}
/>

{#snippet items(list: MenuItem[])}
  {#each list as m (m.label)}
    <button
      role={m.on === undefined ? "menuitem" : "menuitemcheckbox"}
      aria-checked={m.on === undefined ? undefined : m.on}
      disabled={m.off}
      onclick={() => m.run()}
    >
      <span class="item">
        {#if m.icon}<Icon name={m.icon} size={16} />{/if}
        {#if m.on !== undefined}<span class="symbol">{#if m.on}<Icon name="check" size={14} />{/if}</span>{/if}
        {m.label}
      </span>
    </button>
  {/each}
{/snippet}

{#snippet command(c: Command, size: "large" | "small")}
  {#if c.kind === "check"}
    <RibbonCheck label={c.label} title={c.title} checked={c.on} disabled={c.off} onchange={c.run} />
  {:else if c.kind === "menu"}
    <RibbonDropdown {size} icon={c.icon} label={c.label} title={c.title} disabled={c.off}>{@render items(c.items)}</RibbonDropdown>
  {:else if c.kind === "gallery"}
    <RibbonDropdown {size} kind="panel" icon={c.icon} label={c.label} title={c.title}>
      <div class="swatches">
        {#if c.what === "squares"}
          <SwatchPicker label="Squares" groups={BOARD_THEME_GROUPS} value={play.squares} onpick={(id) => (play.squares = id)} scrolls>
            {#snippet swatch(id)}<span class="squares" data-board-theme={id} aria-hidden="true"></span>{/snippet}
          </SwatchPicker>
        {:else}
          <SwatchPicker label="Table" groups={[{ swatches: BOARD_BACKGROUNDS }]} value={play.table} onpick={(id) => (play.table = id)}>
            {#snippet swatch(id)}<span class="table board-background" data-board-background={id} aria-hidden="true"></span>{/snippet}
          </SwatchPicker>
        {/if}
      </div>
    </RibbonDropdown>
  {:else if c.kind === "resign"}
    <ResignButton ribbon>
      {#snippet children(on, ask)}
        <RibbonButton
          {size}
          icon="flag"
          label={c.label}
          title="Give up this game"
          disabled={!on}
          onclick={(e) => {
            // The page stays open for the answer.
            e.stopPropagation();
            ask();
          }}
        />
      {/snippet}
    </ResignButton>
  {:else}
    <RibbonButton {size} icon={c.icon} label={c.label} title={c.title} disabled={c.off} aria-pressed={c.on} onclick={() => c.run()} />
  {/if}
{/snippet}

<div class="ribbon" bind:this={root}>
  <div class="pages">
    <div class="file">
      <RibbonDropdown icon="folder-open" label="File" title="Open and save games">{@render items(fileMenu())}</RibbonDropdown>
    </div>
    <div class="tablist" role="tablist" aria-label="Ribbon pages">
      {#each all as p (p.id)}
        <button role="tab" aria-selected={open && page === p.id} aria-controls="play-ribbon" onclick={() => choose(p.id)}>{p.label}</button>
      {/each}
    </div>
    <button
      class="fold"
      aria-label="{play.ribbonOpen ? 'Fold' : 'Keep open'} the ribbon"
      title="{play.ribbonOpen ? 'Fold' : 'Keep open'} the ribbon (Ctrl+F1)"
      onclick={() => {
        dropped = false;
        play.ribbonOpen = !play.ribbonOpen;
      }}><Icon name={play.ribbonOpen ? "chevron-up" : "chevron-down"} size={16} /></button
    >
  </div>
  {#if open}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="groups" class:over={!play.ribbonOpen} id="play-ribbon" role="tabpanel" tabindex="-1" onclick={onClick}>
      {#each shown.groups as group (group.label)}
        <div class="group" role="group" aria-label={group.label}>
          <div class="commands">
            {#each group.commands as c, i (i)}
              {#if Array.isArray(c)}
                <div class="col">{#each c as small (small.label)}{@render command(small, "small")}{/each}</div>
              {:else}{@render command(c, "large")}{/if}
            {/each}
          </div>
          <div class="caption">{group.label}</div>
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .ribbon {
    position: relative;
    z-index: 10;
    min-width: 0;
    border-bottom: 1px solid var(--rule);
    background: var(--panel);
  }

  .pages {
    display: flex;
    justify-content: space-between;
    height: 28px;
    padding: 0 6px;
  }

  .tablist {
    display: flex;
    flex: 1;
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .fold {
    flex: none;
  }

  .file :global(.rb) {
    flex-direction: row;
    height: 28px;
    padding: 0 14px;
    border-radius: 0;
    background: var(--felt);
    color: var(--paper);
    font-weight: 600;
  }

  .tablist button {
    position: relative;
    height: 28px;
    padding: 0 11px;
    border: 0;
    color: var(--ink-soft);
  }

  .tablist [aria-selected="true"] {
    color: var(--ink);
    font-weight: 600;
  }

  .tablist [aria-selected="true"]::after {
    content: "";
    position: absolute;
    right: 9px;
    bottom: 1px;
    left: 9px;
    height: 2px;
    background: var(--felt);
  }

  /* Wraps rather than scrolls in a narrow window: a scrolling box would clip
     the dropdowns. */
  .groups {
    display: flex;
    flex-wrap: wrap;
    padding: 0 4px;
    background: var(--panel);
  }

  .groups.over {
    position: absolute;
    top: 100%;
    right: 0;
    left: 0;
    border-bottom: 1px solid var(--rule);
    box-shadow: 0 8px 18px color-mix(in srgb, var(--ink) 18%, transparent);
  }

  .group {
    height: 96px;
    padding: 4px 6px 0;
    border-right: 1px solid var(--rule);
  }

  .group:last-child {
    border-right: 0;
  }

  .commands {
    display: flex;
    gap: 2px;
    height: 74px;
  }

  .col {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .caption {
    padding: 1px 0 2px;
    color: var(--ink-soft);
    font-size: 12px;
    line-height: 13px;
    text-align: center;
  }

  .swatches {
    width: 340px;
    padding: 4px 6px;
  }

  .squares,
  .table {
    display: block;
    width: 48px;
    height: 48px;
    border-radius: 3px;
    box-shadow: 0 0 0 1px var(--rule);
  }

  .squares {
    background: conic-gradient(var(--board-dark) 0 90deg, var(--board-light) 0 180deg, var(--board-dark) 0 270deg, var(--board-light) 0)
      0 0 / 50% 50%;
  }

  .table {
    height: 36px;
  }

  .item {
    display: flex;
    align-items: center;
    gap: 9px;
  }

  .symbol {
    display: inline-block;
    width: 16px;
  }

  /* Very narrow: Home's Levels fits beside Clipboard. In the written order it
     takes a fifth row, and the board no longer has room. */
  @container (max-width: 480px) {
    .group {
      padding-inline: 3px;
    }

    .group[aria-label="Clipboard"] {
      order: -2;
    }

    .group[aria-label="Levels"] {
      order: -1;
    }
  }
</style>
