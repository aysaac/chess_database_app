<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { api, isAppError } from "../api";
  import type { GameRowDto } from "../bindings/GameRowDto";
  import type { ListSelectionDto } from "../bindings/ListSelectionDto";
  import type { MarkDto } from "../bindings/MarkDto";
  import type { MedalDto } from "../bindings/MedalDto";
  import type { SortKeyDto } from "../bindings/SortKeyDto";
  import type { CopyModeDto } from "../bindings/CopyModeDto";
  import { hasDossier } from "../dossier";
  import { formatCount, resultLabel } from "../format";
  import { MARKS, changeMarks, markColor } from "../marks";
  import { MEDALS } from "../medals";
  import { contains, count, normalize, span, toggle, type Ranges } from "../selection";
  import { batch } from "../stores/batch.svelte";
  import { db } from "../stores/db.svelte";
  import { dossier } from "../stores/dossier.svelte";
  import { drag, type GamesDrag } from "../stores/drag.svelte";
  import { game } from "../stores/game.svelte";
  import { lichess } from "../stores/lichess.svelte";
  import { clip } from "../stores/clip.svelte";
  import { onboarding } from "../stores/onboarding.svelte";
  import { online } from "../stores/online.svelte";
  import CopyGamesDialog from "./CopyGamesDialog.svelte";
  import FilterBar from "./FilterBar.svelte";
  import MarkBadges from "./MarkBadges.svelte";
  import MedalMarks from "./MedalMarks.svelte";
  import TagPicker from "./TagPicker.svelte";

  const ROW = 26;
  const PAGE = 200;
  const MAX_CACHED_PAGES = 40;
  // Browsers cap element heights (~17–33M px); beyond this the scrollbar is
  // scaled and wheel scrolling is handled here.
  const MAX_SPACER = 8_000_000;

  type Column = {
    /** Saved with the column widths (QOL-07); don't rename. */
    id: string;
    key: SortKeyDto | null;
    label: string;
    /** For "Resize the … column" and the header menu. */
    name: string;
    title?: string;
    num?: boolean;
    /** Default width in pixels, or the narrowest a column sharing the free space gets. */
    min: number;
    /** A share of the free space (a grid `fr`); without one the column is `min` wide. */
    fr?: number;
  };

  const columns: Column[] = [
    { id: "id", key: "id", label: "#", name: "number", num: true, min: 64 },
    { id: "white", key: "white", label: "White", name: "White", min: 80, fr: 1.4 },
    { id: "whiteElo", key: "whiteElo", label: "Elo", name: "White Elo", title: "White Elo", num: true, min: 46 },
    { id: "black", key: "black", label: "Black", name: "Black", min: 80, fr: 1.4 },
    { id: "blackElo", key: "blackElo", label: "Elo", name: "Black Elo", title: "Black Elo", num: true, min: 46 },
    { id: "result", key: "result", label: "Result", name: "Result", min: 52 },
    { id: "date", key: "date", label: "Date", name: "Date", num: true, min: 88 },
    { id: "event", key: "event", label: "Event", name: "Event", min: 70, fr: 1.2 },
    { id: "site", key: "site", label: "Site", name: "Site", min: 60, fr: 1 },
    { id: "round", key: "round", label: "Round", name: "Round", num: true, min: 52 },
    { id: "eco", key: "eco", label: "ECO", name: "ECO", min: 42 },
    {
      id: "opening",
      key: null,
      label: "Opening",
      name: "Opening",
      title: "Opening, from the positions in the game",
      min: 80,
      fr: 1.5,
    },
    { id: "plies", key: "plies", label: "Moves", name: "Moves", num: true, min: 50 },
    // Only in a database whose games have some (GAME-11).
    { id: "medals", key: null, label: "Medals", name: "Medals", min: 66 },
    // Likewise (DB-11).
    { id: "marks", key: "marks", label: "Marks", name: "Marks", title: "Sort by your marks: colours, then flags", min: 76 },
    {
      id: "flags",
      key: null,
      label: "",
      name: "flags",
      title: "V: variations, C: comments, A: symbols or arrows, F: starts from a position",
      min: 44,
    },
  ];

  /**
   * The order columns give way in when the list is too narrow for all of
   * them (docked on a side, UI-04): the last ones go first. The Elos go
   * together.
   */
  const PRIORITY: string[][] = [
    ["white"],
    ["black"],
    ["result"],
    ["date"],
    ["whiteElo", "blackElo"],
    ["marks"],
    ["medals"],
    ["event"],
    ["id"],
    ["opening"],
    ["eco"],
    ["plies"],
    ["site"],
    ["round"],
    ["flags"],
  ];

  /** The list's width (0 while it's hidden). */
  let listW = $state(0);
  const widthOf = (id: string) => db.columns[id] ?? columns.find((c) => c.id === id)?.min ?? 0;

  /** The columns that fit, in their usual order: as many as fit, by priority. */
  const shown = $derived.by(() => {
    // The rows' padding and the scrollbar.
    const room = listW - 16 - 14;
    const some = columns.filter((c) => (c.id !== "medals" && c.id !== "marks") || db.info?.[c.id]);
    if (listW <= 0) return some;
    const keep = new Set<string>();
    let used = 0;
    for (const ids of PRIORITY) {
      if (!some.some((c) => ids.includes(c.id))) continue;
      const w = ids.reduce((sum, id) => sum + widthOf(id), 0);
      if (keep.size && used + w > room) break;
      for (const id of ids) keep.add(id);
      used += w;
    }
    return columns.filter((c) => keep.has(c.id));
  });

  // Resized columns get their saved width; the others keep their default.
  const template = $derived(
    shown
      .map((c) => (db.columns[c.id] ? `${db.columns[c.id]}px` : c.fr ? `minmax(${c.min}px, ${c.fr}fr)` : `${c.min}px`))
      .join(" "),
  );

  let viewport: HTMLDivElement;
  let viewH = $state(0);
  let virtualTop = $state(0);
  /** The cursor row (keyboard, Enter, next/previous game). */
  let selected = $state<number | null>(null);
  /** Selected rows, for dragging (QOL-04), copying and deleting (DB-06). */
  let picked = $state<Ranges>([]);
  /** Where Shift+click and Shift+arrows extend the selection from. */
  let anchor: number | null = null;
  let menu = $state<{ x: number; y: number; row: GameRowDto } | null>(null);
  /** The medals of the rows it was opened on (GAME-11); the cursor row's show as on. */
  let medalMenu = $state<{ x: number; y: number; rows: ListSelectionDto; medals: MedalDto[]; label: string } | null>(null);
  /** The same for their marks (DB-11). */
  let markMenu = $state<{ x: number; y: number; rows: ListSelectionDto; marks: MarkDto[]; label: string } | null>(null);
  let headMenu = $state<{ x: number; y: number; column: Column } | null>(null);
  /** Id of the column whose edge is being dragged. */
  let resizing = $state<string | null>(null);

  /** Drags the right edge of a column (QOL-07); saved when it's let go. */
  function startResize(e: PointerEvent, c: Column) {
    if (e.button !== 0) return;
    e.preventDefault();
    const cell = (e.currentTarget as HTMLElement).parentElement!;
    // Where on the edge it was grabbed, so the edge doesn't jump.
    const grab = e.clientX - cell.getBoundingClientRect().right;
    let moved = false;
    // The left edge is measured each time: columns sharing the free space
    // to the left may shrink as this one grows.
    const move = (ev: PointerEvent) => {
      moved = true;
      db.setColumnWidth(c.id, ev.clientX - grab - cell.getBoundingClientRect().left, false);
    };
    const end = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
      resizing = null;
      if (moved) db.saveLayout();
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
    resizing = c.id;
  }

  /** Shift+Left/Right on a column header narrows or widens the column. */
  function resizeKey(e: KeyboardEvent, c: Column) {
    if (!e.shiftKey || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    e.stopPropagation();
    const cell = (e.currentTarget as HTMLElement).parentElement!;
    const width = db.columns[c.id] ?? cell.getBoundingClientRect().width;
    db.setColumnWidth(c.id, width + (e.key === "ArrowRight" ? 10 : -10));
  }

  function openHeadMenu(e: MouseEvent) {
    const id = (e.target as HTMLElement).closest<HTMLElement>("[data-column]")?.dataset.column;
    const column = columns.find((c) => c.id === id);
    if (!column) return;
    e.preventDefault();
    menu = null;
    headMenu = { x: e.clientX, y: e.clientY, column };
  }
  let copyDialog = $state<{ rows: ListSelectionDto; mode: CopyModeDto } | null>(null);
  const pickedCount = $derived(count(picked));

  let cache = new Map<number, GameRowDto[]>();
  let stale = new Map<number, GameRowDto[]>();
  let loading = new Set<number>();
  let cacheKey = "";
  let cacheVersion = $state(0);
  let expectedScrollTop = -1;

  const total = $derived(db.listTotal);
  const fullH = $derived(total * ROW);
  const spacerH = $derived(Math.min(fullH, MAX_SPACER));
  const ratio = $derived(spacerH > viewH ? (fullH - viewH) / (spacerH - viewH) : 1);
  const first = $derived(Math.floor(virtualTop / ROW));
  const offset = $derived(virtualTop - first * ROW);
  const visibleCount = $derived(Math.ceil(viewH / ROW) + 1);

  const visible = $derived.by(() => {
    void cacheVersion;
    const out: { index: number; row: GameRowDto | undefined }[] = [];
    for (let i = first; i < Math.min(total, first + visibleCount); i++) {
      const p = Math.floor(i / PAGE);
      const page = cache.get(p) ?? stale.get(p);
      out.push({ index: i, row: page?.[i - p * PAGE] });
    }
    return out;
  });

  function clampTop(v: number) {
    return Math.max(0, Math.min(v, Math.max(0, fullH - viewH)));
  }

  function setVirtualTop(v: number) {
    virtualTop = clampTop(v);
    expectedScrollTop = virtualTop / ratio;
    viewport.scrollTop = expectedScrollTop;
  }

  function onScroll() {
    const st = viewport.scrollTop;
    if (Math.abs(st - expectedScrollTop) < 2) return;
    expectedScrollTop = -1;
    virtualTop = clampTop(st * ratio);
  }

  function onWheel(e: WheelEvent) {
    if (ratio <= 1.001) return;
    e.preventDefault();
    const delta = e.deltaMode === 1 ? e.deltaY * ROW : e.deltaMode === 2 ? e.deltaY * viewH : e.deltaY;
    setVirtualTop(virtualTop + delta);
  }

  onMount(() => {
    const resize = new ResizeObserver(() => (viewH = viewport.clientHeight));
    resize.observe(viewport);
    viewport.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      resize.disconnect();
      viewport.removeEventListener("wheel", onWheel);
    };
  });

  // Reset the cache when the database, sort or content changes, keeping the
  // old rows on screen until fresh ones arrive.
  $effect(() => {
    const info = db.info;
    const key = `${info?.handle}:${db.sort.key}:${db.sort.descending}:${db.filterVersion}:${db.listVersion}`;
    if (key === cacheKey) return;
    const sameList = cacheKey.split(":").slice(0, 4).join(":") === key.split(":").slice(0, 4).join(":");
    cacheKey = key;
    stale = sameList ? cache : new Map();
    cache = new Map();
    loading = new Set();
    if (!sameList) {
      forgetRows();
      virtualTop = 0;
      if (viewport) viewport.scrollTop = 0;
    }
    cacheVersion++;
  });

  /** Row numbers now mean other games: lets go of the ones it has. */
  function forgetRows() {
    selected = null;
    picked = [];
    anchor = null;
    menu = null;
    medalMenu = null;
    markMenu = null;
    game.forgetRows();
  }

  // Fetch pages for the visible window.
  $effect(() => {
    void cacheVersion;
    const info = db.info;
    if (!info || total === 0) return;
    const lastPage = Math.floor((Math.min(total, first + visibleCount) - 1) / PAGE);
    for (let p = Math.floor(first / PAGE); p <= lastPage; p++) {
      if (!cache.has(p) && !loading.has(p)) load(info.handle, p);
    }
  });

  async function load(handle: number, p: number) {
    const key = cacheKey;
    const sort = { ...db.sort };
    const among = loading;
    among.add(p);
    try {
      const page = await api.listGames(handle, sort, p * PAGE, PAGE);
      if (key !== cacheKey || among !== loading) return;
      if (db.order !== null && page.order !== db.order) {
        // The rows are other games than those on screen: a game was edited,
        // or another window sorted, filtered or compacted the database. This
        // page is the first of the new order; the others are asked for again.
        forgetRows();
        cache = new Map();
        stale = new Map();
        loading = new Set();
        if (page.total !== total) void db.refresh();
      }
      db.order = page.order;
      cache.set(p, page.rows);
      if (cache.size > MAX_CACHED_PAGES) cache.delete(cache.keys().next().value!);
      cacheVersion++;
    } catch (e) {
      if (isAppError(e) && e.code === "notSorted") {
        // A game edit invalidated the sort order; rebuild it.
        db.setSort(sort, true);
      } else {
        db.failed(handle, e);
      }
    } finally {
      among.delete(p);
    }
  }

  function rowAt(index: number): GameRowDto | undefined {
    const p = Math.floor(index / PAGE);
    return (cache.get(p) ?? stale.get(p))?.[index - p * PAGE];
  }

  /** Moves the cursor to `index` and selects that row alone, or with `extend` the rows from the anchor. */
  function select(index: number, extend = false) {
    selected = Math.max(0, Math.min(total - 1, index));
    if (extend && anchor !== null) {
      picked = [span(anchor, selected)];
    } else {
      picked = [[selected, selected + 1]];
      anchor = selected;
    }
    reveal(selected);
  }

  /** Scrolls row `index` into view. */
  function reveal(index: number) {
    const top = index * ROW;
    if (top < virtualTop) setVirtualTop(top);
    else if (top + ROW > virtualTop + viewH) setVirtualTop(top + ROW - viewH);
  }

  /** `Carlsen – Nakamura` for a row. */
  function players(r: GameRowDto): string {
    const last = (n: string) => (n ? n.split(",")[0] : "?");
    return `${last(r.white)} – ${last(r.black)}`;
  }

  function dragged(): GamesDrag | null {
    if (!db.info || !picked.length) return null;
    const n = count(picked);
    const one = n === 1 ? rowAt(picked[0][0]) : undefined;
    return {
      handle: db.info.handle,
      rows: db.selectionOf(picked),
      count: n,
      label: one ? players(one) : n === 1 ? "1 game" : `${formatCount(n)} games`,
    };
  }

  /**
   * Pressing a row selects it (Ctrl adds or removes it, Shift selects the
   * rows from the anchor) and can start dragging the selection (QOL-04).
   * Pressing one of several selected rows keeps them all for the drag; a
   * plain click then selects that row alone.
   */
  function onRowDown(e: PointerEvent, index: number) {
    if (e.button !== 0) return;
    const mod = e.ctrlKey || e.metaKey;
    let collapse = false;
    if (e.shiftKey && anchor !== null) {
      picked = mod ? normalize([...picked, span(anchor, index)]) : [span(anchor, index)];
    } else if (mod) {
      picked = toggle(picked, index);
      anchor = index;
    } else if (contains(picked, index) && count(picked) > 1) {
      anchor = index;
      collapse = true;
    } else {
      picked = [[index, index + 1]];
      anchor = index;
    }
    selected = index;
    if (!contains(picked, index)) return;
    drag.arm(e, dragged, () => {
      if (collapse) picked = [[index, index + 1]];
    });
  }

  /** The rows the menu and Delete act on: the selection if it has `index`, else that row alone. */
  function rowsFor(index: number): ListSelectionDto {
    if (!contains(picked, index)) {
      picked = [[index, index + 1]];
      anchor = index;
    }
    selected = index;
    return db.selectionOf(picked);
  }

  function openMenuAt(index: number, x: number, y: number) {
    const row = rowAt(index);
    rowsFor(index);
    if (row) menu = { x, y, row };
  }

  /** Opens a row's game; `newTab` (Ctrl) opens it next to the current one. */
  async function openRow(row: GameRowDto | undefined, index: number, newTab = false) {
    if (!row || !db.info) return;
    // The number of a row on screen is another game's once another window
    // compacted the database; the list then loads again.
    // `rowAt` says so itself, unless the list is already too short to ask.
    if (index >= db.listTotal) return db.sayListChanged();
    const now = await db.rowAt(index);
    if (now && now.id !== row.id) db.sayListChanged();
    else if (now && db.info) await game.open(db.info.handle, row.id, index, newTab ? "tab" : "auto");
  }

  // Follow next/previous game (opened from the board) in the list. A game
  // among the selected rows (several dropped on the tab strip) keeps them.
  $effect(() => {
    const index = game.listIndex;
    if (index === null) return;
    untrack(() => {
      if (index === selected || !viewport) return;
      if (contains(picked, index)) {
        selected = index;
        reveal(index);
      } else {
        select(index);
      }
    });
  });

  function onKey(e: KeyboardEvent) {
    // Ctrl+Up/Down open the previous/next game (QOL-03), from the list too:
    // focus stays here after opening a game from it.
    if ((e.ctrlKey || e.metaKey) && (e.key === "ArrowUp" || e.key === "ArrowDown")) return;
    const page = Math.max(1, Math.floor(viewH / ROW) - 1);
    const cur = selected ?? first - 1;
    const moves: Record<string, number> = {
      ArrowDown: cur + 1,
      ArrowUp: cur - 1,
      PageDown: cur + page,
      PageUp: cur - page,
      Home: 0,
      End: total - 1,
    };
    if (e.key in moves) {
      e.preventDefault();
      e.stopPropagation();
      select(moves[e.key], e.shiftKey);
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a" && total > 0) {
      e.preventDefault();
      picked = [[0, total]];
      anchor = selected ?? 0;
    } else if (e.key === "Enter" && selected !== null) {
      e.preventDefault();
      openRow(rowAt(selected), selected, e.ctrlKey || e.metaKey);
    } else if (e.key === "Delete" && selected !== null) {
      // The cursor row decides: a deleted one restores the selection.
      const row = rowAt(selected);
      if (row) db.setDeletedRows(rowsFor(selected), !row.deleted);
    } else if ((e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) && selected !== null) {
      e.preventDefault();
      const r = viewport.getBoundingClientRect();
      openMenuAt(selected, r.left + 80, r.top + (selected * ROW - virtualTop) + ROW);
    }
  }

  function flags(r: GameRowDto): string {
    return (r.hasVariations ? "V" : "") + (r.hasComments ? "C" : "") + (r.hasAnnotations ? "A" : "") + (r.hasSetup ? "F" : "");
  }

  const isOpen = (r: GameRowDto) =>
    game.view?.source?.db === db.info?.handle && game.view?.source?.game === r.id;
</script>

{#snippet cell(c: Column, row: GameRowDto)}
  {#if c.id === "id"}
    <span class="cell num">{row.id + 1}</span>
  {:else if c.id === "white"}
    <span class="cell">{row.white}</span>
  {:else if c.id === "whiteElo"}
    <span class="cell num">{row.whiteElo ?? ""}</span>
  {:else if c.id === "black"}
    <span class="cell">{row.black}</span>
  {:else if c.id === "blackElo"}
    <span class="cell num">{row.blackElo ?? ""}</span>
  {:else if c.id === "result"}
    <span class="cell">{resultLabel(row.result)}</span>
  {:else if c.id === "date"}
    <span class="cell num">{row.date}</span>
  {:else if c.id === "event"}
    <span class="cell">{row.event}</span>
  {:else if c.id === "site"}
    <span class="cell">{row.site}</span>
  {:else if c.id === "round"}
    <span class="cell num">{row.round}</span>
  {:else if c.id === "eco"}
    <span class="cell" class:soft={!row.eco} title={row.eco ? undefined : "From the game's positions (no ECO tag)"}
      >{row.eco || row.openingEco}</span
    >
  {:else if c.id === "opening"}
    <span class="cell" title={row.opening}>{row.opening}</span>
  {:else if c.id === "plies"}
    <span class="cell num">{Math.ceil(row.plies / 2)}</span>
  {:else if c.id === "medals"}
    <span class="cell"><MedalMarks medals={row.medals} /></span>
  {:else if c.id === "marks"}
    <span class="cell"><MarkBadges marks={row.marks} /></span>
  {:else if c.id === "flags"}
    <span class="cell flags">{flags(row)}</span>
  {/if}
{/snippet}

<svelte:window
  onmousedown={() => {
    menu = null;
    headMenu = null;
  }}
  onkeydown={(e) => {
    if ((menu || headMenu) && e.key === "Escape") {
      e.preventDefault();
      menu = null;
      headMenu = null;
      viewport?.focus();
    }
  }}
/>

<section
  class="list"
  class:resizing={resizing !== null}
  aria-label="Games"
  style:--columns={template}
  bind:clientWidth={listW}
>
  {#if db.info}<FilterBar />{/if}
  <div class="row head" role="row" tabindex="-1" oncontextmenu={openHeadMenu}>
    {#each shown as c (c.id)}
      <div class="head-cell" data-column={c.id}>
        {#if c.key}
          <button
            class="cell"
            class:num={c.num}
            title={c.title ?? `Sort by ${c.label.toLowerCase()}`}
            aria-keyshortcuts="Shift+ArrowLeft Shift+ArrowRight"
            disabled={!db.info || total === 0}
            onclick={() => db.toggleSort(c.key!)}
            onkeydown={(e) => resizeKey(e, c)}
          >
            {c.label}{#if db.sortingKey === c.key}<span class="sorting"> sorting…</span>{:else if db.sort.key === c.key && c.key !== "id"}<span
                class="arrow">{db.sort.descending ? " ▼" : " ▲"}</span
              >{:else if c.key === "id" && db.sort.key === "id" && db.sort.descending}<span class="arrow"> ▼</span>{/if}
          </button>
        {:else}
          <!-- Focusable so it can be resized from the keyboard too. -->
          <span
            class="cell"
            class:idle={!db.info || total === 0}
            role="columnheader"
            tabindex="0"
            title={c.title}
            aria-label={c.title}
            aria-keyshortcuts="Shift+ArrowLeft Shift+ArrowRight"
            onkeydown={(e) => resizeKey(e, c)}>{c.label}</span
          >
        {/if}
        <span
          class="grip"
          class:active={resizing === c.id}
          role="presentation"
          title="Drag to resize the {c.name} column; double-click for its default width"
          onpointerdown={(e) => startResize(e, c)}
          ondblclick={() => db.setColumnWidth(c.id, null)}
        ></span>
      </div>
    {/each}
  </div>

  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div class="viewport" bind:this={viewport} onscroll={onScroll} onkeydown={onKey} tabindex="0" role="grid" aria-rowcount={total}>
    <!-- The content box has the (scaled) full height; the row window sticks
         to the top of the viewport inside it. -->
    <div class="content" style:height="{spacerH}px">
    <div class="window" style:height="{viewH}px">
      <div style:transform="translateY({-offset}px)">
        {#each visible as { index, row } (index)}
          {@const color = row && markColor(row.marks)}
          <div
            class="row"
            class:selected={contains(picked, index)}
            class:cursor={selected === index && pickedCount > 1}
            class:deleted={row?.deleted}
            class:open={row && isOpen(row)}
            class:marked={color}
            style:--mark={color ? `var(--mark-${color})` : null}
            role="row"
            aria-selected={contains(picked, index)}
            tabindex="-1"
            onpointerdown={(e) => onRowDown(e, index)}
            ondblclick={(e) => openRow(row, index, e.ctrlKey || e.metaKey)}
            oncontextmenu={(e) => {
              e.preventDefault();
              headMenu = null;
              openMenuAt(index, e.clientX, e.clientY);
            }}
          >
            {#if row}
              {#each shown as c (c.id)}{@render cell(c, row)}{/each}
            {:else if shown[0]?.id === "id"}
              <span class="cell num">{index + 1}</span>
            {/if}
          </div>
        {/each}
      </div>
    </div>
    </div>

    {#if !db.info}
      <div class="empty">
        <p>Open or create a database to see its games.</p>
        <div>
          <button class="primary" onclick={() => db.createDialog()}>Create database</button>
          <button onclick={() => db.openDialog()}>Open database</button>
        </div>
        <div>
          <button onclick={() => onboarding.show("import")}>Import PGN files into a new database…</button>
          <button onclick={() => (online.dialog = true)}>Download games from Lichess or Chess.com…</button>
          <button title={onboarding.samplePath || undefined} onclick={() => db.openSample()}>Open the sample games</button>
        </div>
        {#if db.recent.some((r) => r.exists)}
          <p class="recent-title">Recently opened</p>
          <div class="recent">
            {#each db.recent.filter((r) => r.exists).slice(0, 5) as r (r.path)}
              <button title={r.path} onclick={() => db.openAt(r.path)}>{r.name}</button>
            {/each}
          </div>
        {/if}
      </div>
    {:else if total === 0 && db.info.filter}
      <div class="empty">
        <p>No games match {db.info.filter.description}.</p>
        <div><button class="primary" onclick={() => db.clearFilter()}>Show all games</button></div>
      </div>
    {:else if total === 0}
      <div class="empty">
        <p>
          {db.info.name} has no games yet. Import a PGN file or a ChessBase database, or download a
          player's games from Lichess or Chess.com.
        </p>
        <div>
          <button class="primary" onclick={() => db.importDialog()}>Import games</button>
          <button onclick={() => (online.dialog = true)}>Download games…</button>
        </div>
      </div>
    {/if}
  </div>
</section>

{#if menu}
  <!-- `row` is read from `menu` each time: an item closes the menu last. -->
  {@const row = menu.row}
  {@const what = pickedCount > 1 ? `${formatCount(pickedCount)} games` : "game"}
  <div
    class="menu"
    role="menu"
    tabindex="-1"
    style:left="{menu.x}px"
    style:top="{Math.min(menu.y, window.innerHeight - 360)}px"
    onmousedown={(e) => e.stopPropagation()}
    onkeydown={(e) => {
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      e.preventDefault();
      const items = [...e.currentTarget.querySelectorAll<HTMLElement>("[role='menuitem']")];
      const i = items.indexOf(document.activeElement as HTMLElement);
      items[(i + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length]?.focus();
    }}
    {@attach (el) => el.querySelector<HTMLElement>("[role='menuitem']")?.focus()}
  >
    <button role="menuitem" onclick={() => { openRow(row, selected ?? 0); menu = null; }}>Open game</button>
    <button role="menuitem" onclick={() => { openRow(row, selected ?? 0, true); menu = null; }}>Open in a new tab</button>
    <hr />
    <button role="menuitem" onclick={() => { menu = null; copyDialog = { rows: db.selectionOf(picked), mode: "copy" }; }}>
      Copy {pickedCount > 1 ? what : "game"} to database…
    </button>
    <button role="menuitem" onclick={() => { menu = null; copyDialog = { rows: db.selectionOf(picked), mode: "move" }; }}>
      Move {pickedCount > 1 ? what : "game"} to database…
    </button>
    <button role="menuitem" onclick={() => { menu = null; void clip.addRows(db.selectionOf(picked)); }}>
      Add {pickedCount > 1 ? what : "game"} to the clip
    </button>
    <button role="menuitem" onclick={() => { menu = null; lichess.exportDialog = { rows: db.selectionOf(picked) }; }}>
      Send {pickedCount > 1 ? what : "game"} to a Lichess study…
    </button>
    <button role="menuitem" onclick={() => { menu = null; batch.dialog = { rows: db.selectionOf(picked) }; }}>
      Analyse {pickedCount > 1 ? what : "game"}…
    </button>
    <hr />
    <!-- The dossiers of the row's players (REF-01), however many games are selected. -->
    {#each [...new Set([row.white, row.black])].filter(hasDossier) as name (name)}
      <button
        role="menuitem"
        class="dossier"
        title="Results, openings, opponents and best games of {name}"
        onclick={() => { if (db.info) dossier.show(db.info.handle, name); menu = null; }}
      >
        Dossier of {name}
      </button>
    {/each}
    <button
      role="menuitem"
      onclick={() => {
        const { x, y } = menu!;
        const label = pickedCount > 1 ? `Medals of ${what}` : `Medals of ${players(row)}`;
        medalMenu = { x, y, rows: db.selectionOf(picked), medals: row.medals, label };
        menu = null;
      }}
    >
      Medals{pickedCount > 1 ? ` of ${what}` : ""}…
    </button>
    <button
      role="menuitem"
      onclick={() => {
        const { x, y } = menu!;
        const label = pickedCount > 1 ? `Marks of ${what}` : `Marks of ${players(row)}`;
        markMenu = { x, y, rows: db.selectionOf(picked), marks: row.marks, label };
        menu = null;
      }}
    >
      Marks{pickedCount > 1 ? ` of ${what}` : ""}…
    </button>
    <button role="menuitem" onclick={() => { db.setDeletedRows(db.selectionOf(picked), !row.deleted); menu = null; }}>
      {row.deleted ? `Restore ${what}` : `Mark ${what} as deleted`}
    </button>
  </div>
{/if}

{#if medalMenu}
  {@const at = medalMenu}
  <TagPicker
    items={MEDALS}
    given={at.medals}
    rows={8}
    removeAll="Remove all medals"
    label={at.label}
    opener={() => viewport}
    place={(box) => ({
      left: Math.max(8, Math.min(at.x, window.innerWidth - box.offsetWidth - 8)),
      top: Math.max(8, Math.min(at.y, window.innerHeight - box.offsetHeight - 8)),
    })}
    onChange={async (change, on) => {
      if (!(await db.setMedalsRows($state.snapshot(at.rows), change, on))) return false;
      const rest = at.medals.filter((m) => !change.includes(m));
      if (medalMenu) medalMenu.medals = on ? [...rest, ...change] : rest;
      return true;
    }}
    onClose={() => (medalMenu = null)}
  />
{/if}

{#if markMenu}
  {@const at = markMenu}
  <TagPicker
    items={MARKS}
    given={at.marks}
    rows={6}
    removeAll="Remove all marks"
    label={at.label}
    opener={() => viewport}
    place={(box) => ({
      left: Math.max(8, Math.min(at.x, window.innerWidth - box.offsetWidth - 8)),
      top: Math.max(8, Math.min(at.y, window.innerHeight - box.offsetHeight - 8)),
    })}
    onChange={async (change, on) => {
      if (!(await db.setMarksRows($state.snapshot(at.rows), change, on))) return false;
      if (markMenu) markMenu.marks = changeMarks(at.marks, change, on);
      return true;
    }}
    onClose={() => (markMenu = null)}
  />
{/if}

{#if headMenu}
  {@const column = headMenu.column}
  <div
    class="menu"
    role="menu"
    tabindex="-1"
    style:left="{Math.min(headMenu.x, window.innerWidth - 240)}px"
    style:top="{headMenu.y}px"
    onmousedown={(e) => e.stopPropagation()}
  >
    <button
      role="menuitem"
      disabled={!db.columns[column.id]}
      onclick={() => { headMenu = null; db.setColumnWidth(column.id, null); }}
    >
      Default width for the {column.name} column
    </button>
    <button
      role="menuitem"
      disabled={Object.keys(db.columns).length === 0}
      onclick={() => { headMenu = null; db.resetColumns(); }}
    >
      Default widths for all columns
    </button>
  </div>
{/if}

{#if copyDialog}
  <CopyGamesDialog
    rows={copyDialog.rows}
    mode={copyDialog.mode}
    onClose={() => {
      copyDialog = null;
      viewport?.focus();
    }}
  />
{/if}

{#if db.info && total > 0}
  <span class="sr-only" aria-live="polite">{formatCount(total)} games</span>
{/if}

<style>
  .list {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    font-size: 13px;
  }

  .row {
    display: grid;
    /* From the column list in the script: defaults plus resized widths. */
    grid-template-columns: var(--columns);
    align-items: center;
    height: 26px;
    padding: 0 8px;
  }

  .head {
    flex: none;
    border-bottom: 1px solid var(--rule);
    background: var(--panel);
    font-weight: 600;
  }

  .head-cell {
    position: relative;
    display: flex;
    min-width: 0;
    height: 100%;
  }

  .head .cell {
    flex: 1;
    min-width: 0;
    padding: 0 6px;
    height: 100%;
    border: 0;
    border-radius: 0;
    text-align: left;
    font-weight: 600;
    line-height: 26px;
  }

  /* Like the disabled sort buttons next to it. */
  .head span.cell.idle {
    opacity: 0.4;
  }

  .head span.cell:focus-visible {
    outline: 2px solid var(--felt);
    outline-offset: -2px;
  }

  /* The column's right edge, dragged to resize it (QOL-07). */
  .grip {
    position: absolute;
    z-index: 1;
    top: 0;
    right: -4px;
    width: 8px;
    height: 100%;
    cursor: col-resize;
    touch-action: none;
  }

  .grip::after {
    content: "";
    position: absolute;
    top: 5px;
    bottom: 5px;
    left: 3px;
    width: 2px;
    border-radius: 1px;
  }

  .grip:hover::after,
  .grip.active::after {
    background: var(--felt);
  }

  .resizing,
  .resizing * {
    cursor: col-resize;
    user-select: none;
  }

  .head .cell.num {
    text-align: right;
  }

  .sorting {
    font-weight: 400;
    color: var(--brass);
  }

  .arrow {
    font-size: 10px;
    color: var(--felt);
  }

  .viewport {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    outline-offset: -2px;
  }

  .content {
    position: relative;
  }

  .window {
    position: sticky;
    top: 0;
    overflow: hidden;
  }

  .cell {
    padding: 0 6px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  /* In the colour the user marked it with (DB-11). */
  .row.marked {
    background: color-mix(in srgb, var(--mark) 20%, transparent);
  }

  .row:not(.head):hover {
    background: color-mix(in srgb, var(--felt-soft) 50%, transparent);
  }

  .row.selected {
    background: var(--felt-soft);
  }

  /* The cursor row among several selected ones. */
  .row.cursor {
    outline: 1px dotted var(--felt);
    outline-offset: -2px;
  }

  .row.open {
    box-shadow: inset 3px 0 0 var(--felt);
  }

  .row.deleted .cell {
    text-decoration: line-through;
    color: var(--ink-soft);
  }

  .soft {
    color: var(--ink-soft);
  }

  .flags {
    color: var(--brass);
    font-weight: 600;
    letter-spacing: 1px;
  }

  /* Centred by auto margins, so in a short list it scrolls instead of
     being cut off at the top. */
  .empty {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    overflow-y: auto;
    color: var(--ink-soft);
    font-size: 14px;
    text-align: center;
  }

  .empty > :first-child {
    margin-top: auto;
  }

  .empty > :last-child {
    margin-bottom: auto;
  }

  .empty p {
    margin: 0;
  }

  /* They wrap in a narrow list (docked on a side, UI-04), long labels too. */
  .empty div {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 8px;
  }

  .empty button {
    max-width: 100%;
    white-space: normal;
  }

  .empty .recent-title {
    margin-top: 8px;
    font-size: 13px;
  }

  .empty .recent button {
    border-color: var(--rule);
  }

  .menu {
    position: fixed;
    z-index: 50;
    display: flex;
    flex-direction: column;
    min-width: 170px;
    padding: 5px;
    background: var(--paper);
    border: 1px solid var(--rule);
    border-radius: 6px;
    box-shadow: 0 6px 20px color-mix(in srgb, var(--ink) 18%, transparent);
  }

  .menu button {
    text-align: left;
  }

  /* A long name is cut off (the tooltip has it). */
  .menu .dossier {
    max-width: 320px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .menu hr {
    width: 100%;
    margin: 4px 0;
    border: 0;
    border-top: 1px solid var(--rule);
  }

  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
