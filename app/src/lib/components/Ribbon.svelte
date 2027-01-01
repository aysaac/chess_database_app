<script lang="ts">
  // The ribbon (UI-18): the app's commands in labelled groups, on pages like
  // ChessBase's (UI-20), under a row of page tabs that also has Save, Undo
  // and Redo. Ctrl+F1, the arrow or a double click on a tab folds it to that
  // row. A page never wraps: as the window narrows,
  // groups from the right first drop their small buttons' labels (icons
  // stay, with the label as tooltip and accessible name), then collapse into
  // one button that opens the group as a dropdown. Widths come from a hidden
  // copy of the page's groups in each form, so choosing a form never moves the
  // live buttons around (no flicker, no ResizeObserver loop).
  import { onMount, tick, untrack, type Snippet } from "svelte";
  import { api } from "../api";
  import type { IconName } from "../icons/lucide";
  import { MOVE_NAGS, nagSymbol, POSITION_NAGS } from "../format";
  import { pasteGame, pastePosition } from "../paste";
  import { analysis } from "../stores/analysis.svelte";
  import { assist } from "../stores/assist.svelte";
  import { appearance } from "../stores/appearance.svelte";
  import { batch } from "../stores/batch.svelte";
  import { board } from "../stores/board.svelte";
  import { clip } from "../stores/clip.svelte";
  import { db } from "../stores/db.svelte";
  import { dialogs } from "../stores/dialogs.svelte";
  import { dossier } from "../stores/dossier.svelte";
  import { commentBefore, findMove, game } from "../stores/game.svelte";
  import { lichess } from "../stores/lichess.svelte";
  import { online } from "../stores/online.svelte";
  import { notices } from "../stores/notify.svelte";
  import { onboarding } from "../stores/onboarding.svelte";
  import { PANEL_TITLES, panels, type PanelId } from "../stores/panels.svelte";
  import { ribbon, RIBBON_PAGES, type RibbonPageId } from "../stores/ribbon.svelte";
  import { studySync } from "../stores/studySync.svelte";
  import { buttonTitle } from "../studySync";
  import { training } from "../stores/training.svelte";
  import { tree } from "../stores/tree.svelte";
  import BatchDialog from "./BatchDialog.svelte";
  import BlunderCheckDialog from "./BlunderCheckDialog.svelte";
  import BoardBackgroundPicker from "./BoardBackgroundPicker.svelte";
  import BoardImageMenu from "./BoardImageMenu.svelte";
  import BoardThemePicker from "./BoardThemePicker.svelte";
  import BuildBookDialog from "./BuildBookDialog.svelte";
  import CheckDialog from "./CheckDialog.svelte";
  import DownloadGamesDialog from "./DownloadGamesDialog.svelte";
  import SyncDialog from "./SyncDialog.svelte";
  import { syncButton } from "../sync";
  import DuplicatesDialog from "./DuplicatesDialog.svelte";
  import EngineDialog from "./EngineDialog.svelte";
  import FenDialog from "./FenDialog.svelte";
  import Icon from "./Icon.svelte";
  import LibraryView from "./LibraryView.svelte";
  import RecentMenu from "./RecentMenu.svelte";
  import ReferenceMenu from "./ReferenceMenu.svelte";
  import RibbonButton from "./RibbonButton.svelte";
  import RibbonCheck from "./RibbonCheck.svelte";
  import RibbonDropdown from "./RibbonDropdown.svelte";
  import RibbonTip from "./RibbonTip.svelte";
  import SaveGameDialog from "./SaveGameDialog.svelte";
  import SetupEditor from "./SetupEditor.svelte";
  import StudyExportDialog from "./StudyExportDialog.svelte";
  import StudyImportDialog from "./StudyImportDialog.svelte";
  import StudySyncDialog from "./StudySyncDialog.svelte";

  let setup = $state(false);
  let libraryView = $state(false);
  let gotoDialog = $state(false);
  let engineDialog = $state(false);
  let syncDialog = $state(false);
  let blunderDialog = $state(false);
  let duplicatesDialog = $state(false);
  let bookDialog = $state(false);
  /** The folder of the database being checked (DB-12). */
  let checking = $state<string | null>(null);

  type Form = "full" | "compact" | "collapsed";
  type Group = { id: string; label: string; icon: IconName; body: Snippet<[boolean]> };

  const pages: Record<RibbonPageId, Group[]> = {
    home: [
      { id: "clipboard", label: "Clipboard", icon: "clipboard", body: clipboardGroup },
      { id: "game", label: "Game", icon: "chess-knight", body: gameGroup },
      { id: "find", label: "Find position", icon: "crosshair", body: findGroup },
      { id: "engine", label: "Engine", icon: "cpu", body: engineGroup },
      { id: "list", label: "Game list", icon: "list", body: listGroup },
    ],
    insert: [
      { id: "comments", label: "Comments", icon: "message-square", body: commentsGroup },
      { id: "symbols", label: "Symbols", icon: "badge-check", body: symbolsGroup },
      { id: "variations", label: "Variations", icon: "git-branch", body: variationsGroup },
      { id: "moves", label: "Moves", icon: "scissors", body: movesGroup },
    ],
    board: [
      { id: "board", label: "Board", icon: "square", body: boardGroup },
      { id: "appearance", label: "Appearance", icon: "palette", body: appearanceGroup },
      { id: "share", label: "Share", icon: "image", body: shareGroup },
    ],
    report: [
      { id: "openings", label: "Openings", icon: "book-open", body: openingsGroup },
      { id: "players", label: "Players", icon: "users", body: playersGroup },
      { id: "event", label: "Tournament", icon: "trophy", body: eventGroup },
    ],
    analysis: [
      { id: "engine", label: "Engine", icon: "cpu", body: engineGroup },
      { id: "this-game", label: "This game", icon: "badge-alert", body: thisGameGroup },
      { id: "position", label: "This position", icon: "microscope", body: positionGroup },
      { id: "batch", label: "In the background", icon: "layers", body: batchGroup },
      { id: "work", label: "While you work", icon: "eye", body: workGroup },
    ],
    training: [
      { id: "play", label: "Play", icon: "swords", body: playGroup },
      { id: "replay", label: "This game", icon: "graduation-cap", body: replayGroup },
      { id: "hints", label: "Hints", icon: "lightbulb", body: hintsGroup },
    ],
    database: [
      { id: "open", label: "Open", icon: "folder-open", body: openGroup },
      { id: "games", label: "Games", icon: "file-down", body: gamesGroup },
      { id: "sync", label: "Sync", icon: "refresh-cw", body: syncGroup },
      { id: "studies", label: "Lichess studies", icon: "book-down", body: studiesGroup },
      { id: "maintain", label: "Maintain", icon: "shield-check", body: maintainGroup },
      { id: "clip", label: "Clip", icon: "paperclip", body: clipGroup },
    ],
    view: [
      { id: "panels", label: "Panels", icon: "panel-right", body: panelsGroup },
      { id: "layout", label: "Layout", icon: "layout-dashboard", body: layoutGroup },
      { id: "app", label: "App", icon: "settings", body: appGroup },
    ],
  };
  const groups = $derived(pages[ribbon.page]);
  const N = $derived(groups.length);

  /**
   * How narrow the ribbon is: at level L the last min(L, N) groups are
   * compact, and of those the last L - N are collapsed.
   */
  let level = $state(0);

  function formAt(l: number, i: number): Form {
    const fromRight = N - 1 - i;
    if (fromRight < l - N) return "collapsed";
    return fromRight < l ? "compact" : "full";
  }

  let bar = $state<HTMLElement>();
  let measure: HTMLElement;

  /** The roomiest level whose groups fit the ribbon's width. */
  function fit() {
    if (!bar) return;
    const width = (id: string, form: Form) =>
      measure.querySelector(`[data-group="${id}"][data-form="${form}"]`)?.getBoundingClientRect().width ?? 0;
    const widths = groups.map((g) => ({
      full: width(g.id, "full"),
      compact: width(g.id, "compact"),
      collapsed: width(g.id, "collapsed"),
    }));
    const style = getComputedStyle(bar);
    const room = bar.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight) - 1;
    for (let l = 0; l <= 2 * N; l++) {
      const total = widths.reduce((sum, w, i) => sum + w[formAt(l, i)], 0);
      if (total <= room) {
        level = l;
        return;
      }
    }
    level = 2 * N;
  }

  onMount(() => {
    // The window's width, and the groups' own widths (fonts loading, a label
    // changing) both change the fit.
    const observer = new ResizeObserver(fit);
    if (bar) observer.observe(bar);
    observer.observe(measure.firstElementChild as Element);
    return () => observer.disconnect();
  });

  // Another page: fitted before it's painted.
  $effect(() => {
    void groups;
    untrack(fit);
  });

  /** Whether the ribbon was open before the click that may start a double click. */
  let wasOpen = true;
  function choosePage(id: RibbonPageId, clicks: number) {
    if (clicks < 2) wasOpen = ribbon.open;
    ribbon.page = id;
    ribbon.open = true;
  }

  // The open database's study links (NET-13), for the Sync button.
  $effect(() => {
    const handle = db.info?.handle ?? null;
    untrack(() => void studySync.load(handle));
  });

  // What a push would send (NET-16): counted again after anything that may
  // have changed it.
  let counted: number | null = null;
  $effect(() => {
    const handle = db.info?.handle ?? null;
    void [db.listVersion, db.syncInfo, studySync.status, db.syncing];
    untrack(() => {
      db.countOutgoing(handle, handle === counted ? 700 : 100);
      counted = handle;
    });
  });
  const syncBtn = $derived(syncButton(db.syncInfo, studySync.linked, db.outgoing, Date.now()));

  /** Find games in the reference database, or the open one when none is set. */
  const findTarget = $derived(tree.referenceTarget);

  // ---- The Insert page acts on the move the board is at. Not while the game
  // is trained (TRN-03): the board and its moves aren't the game's then.
  const editable = $derived(!!game.view && !training.active);
  const onMove = $derived(editable && !!game.view?.cursorPath.length);
  const inVariation = $derived(onMove && !!game.view?.inVariation);
  const hasVariations = $derived(editable && !!game.notation?.moves.some((m) => m.variations.length));
  const nags = $derived(
    (onMove && game.view && findMove(game.notation?.moves ?? [], game.view.cursor)?.nags) || ([] as number[]),
  );

  /** Opens the comment's editor, which is in the notation. */
  async function comment(where: "before" | "after") {
    const { view, notation } = game;
    if (!view || !notation) return;
    // At the start, "after" is the text before the game (ROOT_NODE).
    const at =
      where === "after"
        ? { node: view.cursor, slot: "after" as const }
        : commentBefore(notation, view.cursor);
    if (!at) return;
    panels.reveal("notation");
    await tick();
    game.editComment(at.node, at.slot);
  }

  /** Opens the medals (GAME-11) or marks (DB-11) picker, under the game's header. */
  async function tag(which: "medals" | "marks") {
    panels.reveal("notation");
    await tick();
    dialogs.tagging = which;
  }

  /** The threat needs the engine (ENG-07), so turning it on starts it. */
  async function toggleThreat() {
    const on = !(analysis.showThreat && analysis.status.running);
    await analysis.setShowThreat(on);
    if (on && !analysis.status.running) await analysis.start();
  }

  const white = $derived(game.view?.headers.white ?? "");
  const black = $derived(game.view?.headers.black ?? "");
  const event = $derived(game.view?.headers.event ?? "");
  const playerTitle = (side: string, name: string) =>
    `${name || side}: results, openings, opponents and best games` +
    (dossier.has(name) ? "" : ". For a game saved in a database");
  function showDossier(name: string) {
    const source = game.view?.source;
    if (source) dossier.show(source.db, name);
  }

  /** The Play zone (PLAY-13), with a session to play on from its board (PLAY-09). */
  async function openPlay(session: number | null) {
    try {
      await api.openPlayWindow(session);
    } catch (e) {
      notices.error(e);
    }
  }

  function switchTheme() {
    const dark =
      appearance.theme === "dark" ||
      (appearance.theme === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
    appearance.theme = dark ? "light" : "dark";
  }

  const PANEL_COLUMNS: [PanelId, string][][] = [
    [
      ["notation", "The game's header, its moves and the evaluation graph"],
      ["tree", "The moves played from this position"],
      ["reference", "The moves, main variations and top games of the reference database"],
    ],
    [
      ["plans", "Where each side's pieces go from this position"],
      ["book", "An opening book's moves for this position"],
      ["tablebase", "The online tablebase's result for this position and each move (7 pieces or fewer)"],
    ],
    [
      ["training", "Guess the moves of the game on the board"],
      ["analysis", "The engine's lines and evaluation"],
      ["games", "The games of the open database, and its players, events and search results"],
    ],
  ];
</script>

{#snippet clipboardGroup(compact: boolean)}
  <RibbonButton
    size="large"
    icon="clipboard-paste"
    label="Paste game"
    title="Open the PGN game on the clipboard as a new game (Ctrl+V outside a text box)"
    onclick={pasteGame}
  />
  <div class="col">
    <RibbonButton
      icon="grid-3x3"
      label="Paste position"
      title="Go to the position of the FEN or Lichess link on the clipboard (Ctrl+V outside a text box)"
      {compact}
      onclick={pastePosition}
    />
    <RibbonButton
      icon="copy"
      label="Copy game"
      title="Copy the game as PGN"
      {compact}
      disabled={!game.view}
      onclick={() => game.copyPgn()}
    />
    <RibbonButton
      icon="clipboard-copy"
      label="Copy position"
      title="Copy the position as FEN"
      {compact}
      disabled={!game.view}
      onclick={() => game.copyFen()}
    />
  </div>
{/snippet}

{#snippet gameGroup(compact: boolean)}
  <RibbonDropdown
    class="new-game"
    icon="file-plus"
    label="More ways to start a game"
    title="New game or set up a position"
    menuLabel="New game"
    mainLabel="New game"
    mainTitle="New game (Ctrl+N)"
    onmain={() => game.newGame()}
  >
    <button role="menuitem" onclick={() => game.newGame()}>New game (Ctrl+N)</button>
    <button role="menuitem" title="Set up a position, or paste a FEN" onclick={() => (setup = true)}
      >Set up position…</button
    >
  </RibbonDropdown>
  <div class="col">
    <RibbonButton
      icon="save"
      label="Save"
      title="Save (Ctrl+S)"
      {compact}
      primary={game.view?.dirty}
      disabled={!game.view}
      onclick={() => game.save()}
    />
    <RibbonButton
      icon="save-plus"
      label="Save as new…"
      title="Save as new in a database you choose (Ctrl+Shift+S)"
      {compact}
      disabled={!game.view}
      onclick={() => game.saveAsNew()}
    />
    <RibbonButton
      icon="square-pen"
      label="Edit details…"
      title="Edit the players, event, date, result and other tags"
      {compact}
      disabled={!game.view}
      onclick={() => (dialogs.details = true)}
    />
  </div>
  <div class="col">
    <RibbonButton
      icon="undo-2"
      label="Undo"
      title="Undo (Ctrl+Z)"
      {compact}
      disabled={!game.view?.canUndo}
      onclick={() => game.undo()}
    />
    <RibbonButton
      icon="redo-2"
      label="Redo"
      title="Redo (Ctrl+Shift+Z)"
      {compact}
      disabled={!game.view?.canRedo}
      onclick={() => game.redo()}
    />
  </div>
{/snippet}

{#snippet findGroup(compact: boolean)}
  <div class="col">
    <ReferenceMenu {compact} />
    <div class="row" class:stack={!compact}>
      <RibbonButton
        icon="database-search"
        label="Find games"
        title={findTarget?.reference && findTarget.handle !== db.info?.handle
          ? `Open ${findTarget.name} in the game list with the games that reach this position`
          : "Show the games that reach this position in the game list"}
        {compact}
        disabled={!findTarget || !game.view || db.searching}
        onclick={() => tree.findGames(false, findTarget)}
      /><RibbonButton
        icon="crosshair"
        label="Go to position…"
        title="Paste a FEN or Lichess link to see its position and opening tree (Ctrl+V outside a text box)"
        {compact}
        onclick={() => (gotoDialog = true)}
      />
    </div>
  </div>
{/snippet}

{#snippet engineGroup(compact: boolean)}
  <RibbonButton
    size="large"
    icon="cpu"
    label={analysis.starting ? "Starting…" : "Analyze"}
    title="Start or stop the engine (Ctrl+Shift+A)"
    aria-pressed={analysis.status.running}
    disabled={!game.view || analysis.starting}
    onclick={() => analysis.toggle()}
  />
  <div class="col">
    <RibbonButton
      icon="swords"
      label="Show threat"
      title="Show what the opponent threatens; starts the engine if it's off"
      {compact}
      aria-pressed={analysis.showThreat && analysis.status.running}
      disabled={!game.view || analysis.starting || training.active}
      onclick={toggleThreat}
    />
    <RibbonButton
      icon="settings-2"
      label="Engines…"
      title="Add engines, choose the default and set its options"
      {compact}
      onclick={() => (engineDialog = true)}
    />
  </div>
{/snippet}

{#snippet workGroup()}
  <div class="col">
    <RibbonCheck
      label="Assisted analysis"
      title="Outline the squares a picked-up piece can go to: green for good moves, yellow and orange for weaker ones, red for blunders"
      checked={assist.on}
      disabled={training.active}
      onchange={(on) => (assist.on = on)}
    />
  </div>
{/snippet}

{#snippet listGroup(compact: boolean)}
  <div class="col">
    <RibbonButton
      icon="chevron-up"
      label="Previous game"
      title="Open the previous game in the list (Ctrl+Up)"
      {compact}
      disabled={game.listIndex === null || game.listIndex === 0}
      onclick={() => game.openAdjacent(-1)}
    />
    <RibbonButton
      icon="chevron-down"
      label="Next game"
      title="Open the next game in the list (Ctrl+Down)"
      {compact}
      disabled={game.listIndex === null || game.listIndex >= db.listTotal - 1}
      onclick={() => game.openAdjacent(1)}
    />
  </div>
{/snippet}

{#snippet commentsGroup()}
  <RibbonButton
    size="large"
    icon="message-square-reply"
    label="Text before move"
    title="Write a comment before the current move"
    disabled={!onMove}
    onclick={() => comment("before")}
  /><RibbonButton
    size="large"
    icon="message-square-text"
    label="Text after move"
    title="Write a comment after the current move, or before the game at its start"
    disabled={!editable}
    onclick={() => comment("after")}
  />
{/snippet}

{#snippet symbolsGroup(compact: boolean)}
  <div class="col">
    <RibbonDropdown
      icon="badge-check"
      {compact}
      label="Move"
      title="Rate the current move"
      menuLabel="Rate the current move"
      disabled={!onMove}
    >
      {#snippet picture()}<span class="symbol" aria-hidden="true">!?</span>{/snippet}
      {#each MOVE_NAGS as n (n.nag)}
        <button
          class="nag"
          role="menuitemcheckbox"
          aria-checked={nags.includes(n.nag)}
          onclick={() => game.view && game.toggleNag(game.view.cursor, n.nag)}
          ><span class="symbol" aria-hidden="true">{nagSymbol(n.nag)}</span>
          {n.label}
          <span class="tick"
            >{#if nags.includes(n.nag)}<Icon name="check" size={14} />{/if}</span
          ></button
        >
      {/each}
    </RibbonDropdown>
    <RibbonDropdown
      icon="badge-check"
      {compact}
      label="Position"
      title="Rate the position after the current move"
      menuLabel="Rate the position after the current move"
      disabled={!onMove}
    >
      {#snippet picture()}<span class="symbol" aria-hidden="true">±</span>{/snippet}
      {#each POSITION_NAGS as n (n.nag)}
        <button
          class="nag"
          role="menuitemcheckbox"
          aria-checked={nags.includes(n.nag)}
          onclick={() => game.view && game.toggleNag(game.view.cursor, n.nag)}
          ><span class="symbol" aria-hidden="true">{nagSymbol(n.nag)}</span>
          {n.label}
          <span class="tick"
            >{#if nags.includes(n.nag)}<Icon name="check" size={14} />{/if}</span
          ></button
        >
      {/each}
    </RibbonDropdown>
  </div>
  <div class="col">
    <RibbonButton
      icon="medal"
      label="Medals…"
      title="Give this game medals (best game, novelty, endgame…)"
      {compact}
      disabled={!game.view?.source || training.active}
      onclick={() => tag("medals")}
    />
    <RibbonButton
      icon="flag"
      label="Marks…"
      title="Mark this game with a colour or a flag of your own"
      {compact}
      disabled={!game.view?.source || training.active}
      onclick={() => tag("marks")}
    />
  </div>
{/snippet}

{#snippet variationsGroup(compact: boolean)}
  <RibbonButton
    size="large"
    icon="arrow-up"
    label="Promote variation"
    title="Move the current variation up a level"
    disabled={!inVariation}
    onclick={() => game.view && game.promoteVariation(game.view.cursor)}
  /><RibbonButton
    size="large"
    icon="trash-2"
    label="Delete variation"
    title="Delete the current variation"
    disabled={!inVariation}
    onclick={() => game.view && game.deleteVariation(game.view.cursor)}
  />
  <div class="col">
    <RibbonButton
      icon="fold-vertical"
      label="Collapse all"
      title="Fold every variation in the notation"
      {compact}
      disabled={!hasVariations}
      onclick={() => game.collapseAll()}
    />
    <RibbonButton
      icon="unfold-vertical"
      label="Expand all"
      title="Unfold every variation in the notation"
      {compact}
      disabled={!game.active?.collapsed.length}
      onclick={() => game.expandAll()}
    />
  </div>
{/snippet}

{#snippet movesGroup(compact: boolean)}
  <RibbonButton
    size="large"
    icon="grid-3x3"
    label="Set up position…"
    title="Set up a position, or paste a FEN"
    onclick={() => (setup = true)}
  />
  <div class="col">
    <RibbonButton
      icon="scissors"
      label="Delete moves after"
      title="Delete the moves after the current one"
      {compact}
      disabled={!onMove}
      onclick={() => game.view && game.deleteRemaining(game.view.cursor)}
    />
  </div>
{/snippet}

{#snippet boardGroup()}
  <RibbonButton
    size="large"
    icon="arrow-up-down"
    label="Flip board"
    title="Flip board (Ctrl+F)"
    onclick={() => game.flip()}
  />
  <div class="col">
    <RibbonCheck
      label="Coordinates"
      title="Show the coordinates around the board"
      checked={board.coordinates}
      onchange={(on) => (board.coordinates = on)}
    />
    <RibbonCheck
      label="Legal moves"
      title="Show where the picked-up piece can move"
      checked={board.legalMoves}
      onchange={(on) => (board.legalMoves = on)}
    />
    <RibbonCheck
      label="Last move"
      title="Highlight the last move"
      checked={board.lastMove}
      onchange={(on) => (board.lastMove = on)}
    />
  </div>
{/snippet}

{#snippet appearanceGroup()}
  <RibbonDropdown
    size="large"
    kind="panel"
    icon="grid-2x2"
    label="Squares"
    title="The colours of the board's squares"
    menuLabel="Board colours"
  >
    {#snippet picture()}<span class="squares" data-board-theme={board.theme} aria-hidden="true"
      ></span>{/snippet}
    <div class="swatches"><BoardThemePicker /></div>
  </RibbonDropdown>
  <RibbonDropdown
    size="large"
    kind="panel"
    icon="palette"
    label="Background"
    title="What's around the board"
    menuLabel="Board background"
  >
    <div class="swatches"><BoardBackgroundPicker /></div>
  </RibbonDropdown>
{/snippet}

{#snippet shareGroup()}
  <BoardImageMenu />
{/snippet}

{#snippet openingsGroup(compact: boolean)}
  <RibbonButton
    size="large"
    icon="library"
    label="Reference"
    title="Show the Reference tab: the moves, main variations and top games of the reference database"
    aria-pressed={panels.isShowing("reference")}
    onclick={() => panels.reveal("reference")}
  /><RibbonButton
    size="large"
    icon="route"
    label="Plan explorer"
    title="Show the Plan explorer tab: where each side's pieces go from this position"
    aria-pressed={panels.isShowing("plans")}
    onclick={() => panels.reveal("plans")}
  />
  <div class="col">
    <RibbonButton
      icon="network"
      label="Opening tree"
      title="Show the Opening tree tab: the moves played from this position"
      {compact}
      aria-pressed={panels.isShowing("tree")}
      onclick={() => panels.reveal("tree")}
    />
  </div>
{/snippet}

{#snippet playersGroup()}
  <RibbonButton
    size="large"
    icon="user"
    label="White’s dossier"
    title={playerTitle("White", white)}
    disabled={!dossier.has(white)}
    onclick={() => showDossier(white)}
  /><RibbonButton
    size="large"
    icon="user-round"
    label="Black’s dossier"
    title={playerTitle("Black", black)}
    disabled={!dossier.has(black)}
    onclick={() => showDossier(black)}
  />
{/snippet}

{#snippet eventGroup()}
  <RibbonButton
    size="large"
    icon="table"
    label="Cross-table"
    title={event ? `Standings and results of ${event}` : "Standings and results of the game's event"}
    disabled={!game.view?.source || !event}
    onclick={() => {
      const source = game.view?.source;
      if (source) dialogs.crossTable = { handle: source.db, game: source.game };
    }}
  />
{/snippet}

{#snippet thisGameGroup()}
  <RibbonButton
    size="large"
    icon="badge-alert"
    label="Blunder check…"
    title="Check every move of the game with the engine"
    disabled={!game.notation?.moves.length}
    onclick={() => (blunderDialog = true)}
  />
{/snippet}

{#snippet positionGroup(compact: boolean)}
  <div class="col">
    <RibbonButton
      icon="database"
      label="Tablebase"
      title="Show the Tablebase tab: the online tablebase's result for this position and each move (7 pieces or fewer)"
      {compact}
      aria-pressed={panels.isShowing("tablebase")}
      onclick={() => panels.reveal("tablebase")}
    />
    <RibbonButton
      icon="book"
      label="Opening book"
      title="Show the Book tab: an opening book's moves for this position"
      {compact}
      aria-pressed={panels.isShowing("book")}
      onclick={() => panels.reveal("book")}
    />
  </div>
{/snippet}

{#snippet batchGroup()}
  <RibbonButton
    size="large"
    icon="cpu"
    label="Analyse games…"
    title="Evaluate the games of the list (filtered or all) with the engine, in the background, and store the evaluations in them"
    disabled={!db.info || db.info.games === 0}
    onclick={() => (batch.dialog = { rows: null })}
  />
{/snippet}

{#snippet playGroup()}
  <RibbonButton
    size="large"
    icon="swords"
    label="Play zone"
    title="Play against the engine, in a window of its own"
    onclick={() => openPlay(null)}
  />
  <RibbonButton
    size="large"
    icon="chess-knight"
    label="Play from here"
    title="Play on from the position on the board against the engine"
    disabled={!game.view || training.active}
    onclick={() => openPlay(game.activeSession)}
  />
{/snippet}

{#snippet replayGroup()}
  <RibbonButton
    size="large"
    icon="graduation-cap"
    label="Replay training"
    title="Show the Replay training tab: guess the moves of the game on the board"
    aria-pressed={panels.isShowing("training")}
    onclick={() => panels.reveal("training")}
  />
{/snippet}

{#snippet hintsGroup(compact: boolean)}
  <!-- Training's own: a threat would help too much (Board.svelte shows none then). -->
  <div class="col">
    <RibbonButton
      icon="life-buoy"
      label="Get a hint"
      title="Get a hint, or a clearer one, for the move to guess (costs no points)"
      {compact}
      disabled={!training.state?.yourTurn || !training.state.moreHints || training.busy || training.hinting}
      onclick={() => {
        panels.reveal("training");
        void training.hint();
      }}
    />
    <RibbonCheck
      label="Always give hints"
      title="Give a hint for every move after the opening"
      checked={training.options.hints}
      disabled={!game.view}
      onchange={(on) => training.setOptions({ hints: on })}
    />
  </div>
{/snippet}

{#snippet openGroup(compact: boolean)}
  <RibbonButton
    size="large"
    icon="folder-open"
    label="Open database"
    title="Open a database (.chessdb folder)"
    onclick={() => db.openDialog()}
  /><RibbonButton
    size="large"
    icon="database"
    label="Database manager"
    title="Browse your databases: folders, favourites and a preview (DB-07)"
    onclick={() => (libraryView = true)}
  />
  <div class="col">
    <RibbonButton
      icon="database-plus"
      label="New database"
      title="Create a database"
      {compact}
      onclick={() => db.createDialog()}
    />
    <RecentMenu {compact} />
  </div>
{/snippet}

{#snippet gamesGroup(compact: boolean)}
  <RibbonButton
    size="large"
    icon="file-down"
    label="Import games"
    title="Add the games of a PGN file or a ChessBase database (.cbh) to the open database"
    disabled={!db.info}
    onclick={() => db.importDialog()}
  /><RibbonButton
    size="large"
    icon="cloud-download"
    label="Download games…"
    title="Download a player's games from Lichess or Chess.com, into a new database or the open one"
    onclick={() => (online.dialog = true)}
  />
  <div class="col">
    <RibbonButton
      icon="file-up"
      label="Export PGN"
      title="Save the games of the list (filtered or all) as a PGN file"
      {compact}
      disabled={!db.info || db.info.games === 0}
      onclick={() => db.exportDialog()}
    />
    <RibbonButton
      icon="cpu"
      label="Analyse games…"
      title="Evaluate the games of the list (filtered or all) with the engine, in the background, and store the evaluations in them"
      {compact}
      disabled={!db.info || db.info.games === 0}
      onclick={() => (batch.dialog = { rows: null })}
    />
    <RibbonButton
      icon="book-plus"
      label="Build book…"
      title="Build a Polyglot opening book (.bin) from this database's games"
      {compact}
      disabled={!db.info || db.info.games === 0}
      onclick={() => (bookDialog = true)}
    />
  </div>
{/snippet}

{#snippet syncGroup(compact: boolean)}
  <!-- NET-16: the same three for every place a database is connected to. -->
  <RibbonButton
    size="large"
    icon="refresh-cw"
    label="Update"
    title={syncBtn.title}
    disabled={!db.info || db.syncing}
    onclick={() => (syncBtn.canPull ? db.sync() : (syncDialog = true))}
  />
  <div class="col">
    <RibbonButton
      icon="arrow-down-left"
      label="Pull"
      title={syncBtn.pullTitle}
      {compact}
      disabled={!db.info || !syncBtn.canPull || db.syncing}
      onclick={() => db.sync("pull")}
    />
    <RibbonButton
      icon="arrow-up-right"
      label={syncBtn.push}
      title={syncBtn.pushTitle}
      {compact}
      primary={syncBtn.waiting > 0}
      disabled={!db.info || !syncBtn.canPush || db.syncing}
      onclick={() => db.sync("push")}
    />
    <RibbonButton
      icon="cloud-download"
      label="Keep up to date…"
      title="Choose what this database is connected to (a player on Lichess or Chess.com, a Lichess study, your server, ChessBase's cloud) and whether it updates when opened"
      {compact}
      disabled={!db.info}
      onclick={() => (syncDialog = true)}
    />
  </div>
{/snippet}

{#snippet studiesGroup(compact: boolean)}
  <!-- Lichess studies (IO-10, NET-12), with the login (NET-11) in their dialogs. -->
  <div class="col">
    <RibbonButton
      icon="book-down"
      label="Import study…"
      title="Import a Lichess study's chapters, into a new database or the open one"
      {compact}
      onclick={() => (lichess.importDialog = true)}
    />
    <RibbonButton
      icon="book-up"
      label="Send to study…"
      title="Send the games of the list (filtered or all) to a Lichess study, each as a chapter, once or kept in sync"
      {compact}
      disabled={!db.info || db.info.games === 0}
      onclick={() => (lichess.exportDialog = { rows: null })}
    />
    <!-- NET-13: the database kept in step with a study. -->
    <RibbonButton
      icon="arrow-left-right"
      label={studySync.linked
        ? studySync.pending > 0
          ? `Sync (${studySync.pending})`
          : "Sync"
        : "Link to a study…"}
      title={buttonTitle(studySync.linked, studySync.pending)}
      {compact}
      primary={studySync.pending > 0}
      disabled={!db.info}
      onclick={() => studySync.open()}
    />
  </div>
{/snippet}

{#snippet maintainGroup(compact: boolean)}
  <div class="col">
    <RibbonButton
      icon="copy-x"
      label="Find duplicates…"
      title="Find copies of the same game in the open database, keep the best of each and delete the others"
      {compact}
      disabled={!db.info || db.info.games === 0}
      onclick={() => (duplicatesDialog = true)}
    />
    <RibbonButton
      icon="shield-check"
      label="Check database…"
      title="Look for damaged games and files in the open database, and repair what can be repaired safely"
      {compact}
      disabled={!db.info}
      onclick={() => (checking = db.info?.path ?? null)}
    />
    <RibbonButton
      icon="shrink"
      label="Compact…"
      title="Remove deleted games for good and reclaim space"
      {compact}
      disabled={!db.info}
      onclick={() => (dialogs.compact = true)}
    />
  </div>
{/snippet}

{#snippet clipGroup(compact: boolean)}
  <RibbonButton
    size="large"
    icon="paperclip"
    label="Add game to clip"
    title="Add the game on the board to the clip database, the scratch database that is always there. To add several games, select them in the list and use the menu"
    disabled={!game.view}
    onclick={() => void clip.addGame()}
  />
  <div class="col">
    <RibbonButton
      icon="folder-open"
      label="Open clip"
      title="Show the clip database in the game list"
      {compact}
      onclick={() => void clip.open()}
    />
    <RibbonButton
      icon="save-plus"
      label="Save clip as…"
      title="Save the games of the clip as a new database; the clip keeps them"
      {compact}
      onclick={() => void clip.saveAs()}
    />
    <RibbonButton
      icon="copy-x"
      label="Empty clip"
      title="Remove every game from the clip for good: games that were copied or moved here may no longer be anywhere else"
      {compact}
      onclick={() => void clip.empty()}
    />
  </div>
{/snippet}

{#snippet panelsGroup()}
  {#each PANEL_COLUMNS as column, i (i)}
    <div class="col">
      {#each column as [id, title] (id)}
        <RibbonCheck
          label={PANEL_TITLES[id]}
          {title}
          checked={panels.isShowing(id)}
          onchange={() => panels.toggle(id)}
        />
      {/each}
    </div>
  {/each}
{/snippet}

{#snippet layoutGroup()}
  <RibbonButton
    size="large"
    icon="layout-dashboard"
    label="Reset layout"
    title="Put the panels back where they start: Notation, Opening tree, Reference, Replay training, Plan explorer and Book on the right, the game list at the bottom"
    onclick={() => panels.reset()}
  />
{/snippet}

{#snippet appGroup(compact: boolean)}
  <RibbonButton
    size="large"
    icon="settings"
    label="Settings…"
    title="The app's theme and colours, the board and the library"
    onclick={() => (dialogs.settings = true)}
  />
  <div class="col">
    <RibbonButton
      icon="sun-moon"
      label="Light or dark"
      title="Switch between the light and the dark theme"
      {compact}
      onclick={switchTheme}
    />
    <RibbonButton
      icon="circle-help"
      label="Getting started"
      title="Getting started: sample games, importing, the engine and tips"
      {compact}
      onclick={() => onboarding.show()}
    />
  </div>
{/snippet}

{#snippet group(g: Group, form: Form)}
  {#if form === "collapsed"}
    <div class="group collapsed" data-group={g.id} data-form={form}>
      <RibbonDropdown size="group" kind="panel" icon={g.icon} label={g.label} title="{g.label} commands">
        <div class="body in-panel">{@render g.body(false)}</div>
      </RibbonDropdown>
    </div>
  {:else}
    <div class="group" role="group" aria-label={g.label} data-group={g.id} data-form={form}>
      <div class="body">{@render g.body(form === "compact")}</div>
      <div class="caption" aria-hidden="true">{g.label}</div>
    </div>
  {/if}
{/snippet}

<section class="ribbon" aria-label="Ribbon" bind:this={bar}>
  <div class="pages">
    <!-- No arrow keys, as in the panel tabs (UI-19): they step through the game. -->
    <div class="tablist" role="tablist" aria-label="Ribbon pages">
      {#each RIBBON_PAGES as page (page.id)}
        <button
          role="tab"
          id="ribbon-tab-{page.id}"
          data-label={page.label}
          aria-selected={ribbon.page === page.id}
          aria-controls={ribbon.open ? "ribbon-page" : undefined}
          onclick={(e) => choosePage(page.id, e.detail)}
          ondblclick={() => (ribbon.open = !wasOpen)}>{page.label}</button
        >
      {/each}
    </div>
    <div class="quick" role="group" aria-label="Quick commands">
      <button
        aria-label="Save"
        title="Save (Ctrl+S)"
        class:dirty={game.view?.dirty}
        disabled={!game.view}
        onclick={() => game.save()}><Icon name="save" /></button
      >
      <button
        aria-label="Undo"
        title="Undo (Ctrl+Z)"
        disabled={!game.view?.canUndo}
        onclick={() => game.undo()}><Icon name="undo-2" /></button
      >
      <button
        aria-label="Redo"
        title="Redo (Ctrl+Shift+Z)"
        disabled={!game.view?.canRedo}
        onclick={() => game.redo()}><Icon name="redo-2" /></button
      >
      <button
        aria-label="{ribbon.open ? 'Hide' : 'Show'} the ribbon"
        title="{ribbon.open ? 'Hide' : 'Show'} the ribbon (Ctrl+F1)"
        aria-expanded={ribbon.open}
        onclick={() => (ribbon.open = !ribbon.open)}
        ><Icon name={ribbon.open ? "chevron-up" : "chevron-down"} /></button
      >
    </div>
  </div>
  {#if ribbon.open}
    <div class="groups" id="ribbon-page" role="tabpanel" aria-labelledby="ribbon-tab-{ribbon.page}">
      {#each groups as g, i (`${ribbon.page} ${g.id}`)}
        {@render group(g, formAt(level, i))}
      {/each}
    </div>
  {/if}
  <!-- Every group of the page in every form, unseen, to measure. -->
  <div class="measure" aria-hidden="true" inert bind:this={measure}>
    <div class="groups">
      {#each groups as g (`${ribbon.page} ${g.id}`)}
        {@render group(g, "full")}
        {@render group(g, "compact")}
        {@render group(g, "collapsed")}
      {/each}
    </div>
  </div>
  {#if bar}<RibbonTip root={bar} />{/if}
</section>

{#if syncDialog}
  <SyncDialog mode="open" onClose={() => (syncDialog = false)} />
{/if}

{#if engineDialog}
  <EngineDialog onClose={() => (engineDialog = false)} />
{/if}

{#if blunderDialog}
  <BlunderCheckDialog onClose={() => (blunderDialog = false)} />
{/if}

{#if game.choosingSave}
  <SaveGameDialog onClose={() => (game.choosingSave = false)} />
{/if}

{#if setup}
  <SetupEditor onClose={() => (setup = false)} />
{/if}

{#if gotoDialog}
  <FenDialog onClose={() => (gotoDialog = false)} />
{/if}

{#if libraryView}
  <LibraryView onClose={() => (libraryView = false)} />
{/if}

{#if duplicatesDialog}
  <DuplicatesDialog onClose={() => (duplicatesDialog = false)} />
{/if}

{#if bookDialog}
  <BuildBookDialog onClose={() => (bookDialog = false)} />
{/if}

{#if checking}
  <CheckDialog path={checking} onClose={() => (checking = null)} />
{/if}

{#if online.dialog}
  <DownloadGamesDialog onClose={() => (online.dialog = false)} />
{/if}

{#if lichess.importDialog}
  <StudyImportDialog onClose={() => (lichess.importDialog = false)} />
{/if}

{#if studySync.dialog}
  <StudySyncDialog onClose={() => (studySync.dialog = false)} />
{/if}

{#if lichess.exportDialog}
  <StudyExportDialog rows={lichess.exportDialog.rows} onClose={() => (lichess.exportDialog = null)} />
{/if}

{#if batch.dialog}
  <BatchDialog rows={batch.dialog.rows} onClose={() => (batch.dialog = null)} />
{/if}

<style>
  .ribbon {
    position: relative;
    /* Never widens the window's grid, whatever the groups need. Not
       clipped: the dropdowns hang out of it. */
    min-width: 0;
    padding: 0 4px;
    border-bottom: 1px solid var(--rule);
    background: var(--panel);
  }

  .groups {
    display: flex;
    height: 96px;
  }

  .group {
    flex: none;
    display: flex;
    flex-direction: column;
    padding: 4px 5px 0;
    border-right: 1px solid var(--rule);
  }

  .group:last-child {
    border-right: 0;
  }

  .group.collapsed {
    padding: 4px 3px;
  }

  .body {
    display: flex;
    gap: 2px;
    height: 76px;
  }

  /* In a collapsed group's dropdown without a large button: as tall as its
     tallest column. */
  .body.in-panel:not(:has(:global(.large))) {
    height: auto;
  }

  .col {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .col .row {
    display: flex;
    gap: 2px;
  }

  .col .row.stack {
    flex-direction: column;
  }

  .caption {
    padding: 1px 0 2px;
    color: var(--ink-soft);
    font-size: 12px;
    line-height: 13px;
    text-align: center;
    white-space: nowrap;
  }

  .measure {
    position: absolute;
    top: 0;
    left: 0;
    width: 0;
    height: 0;
    overflow: hidden;
    visibility: hidden;
    pointer-events: none;
  }

  .measure .groups {
    width: max-content;
  }

  /* Words on the panel's colour, the page showing underlined, so they don't
     look like a second row of game tabs. */
  .pages {
    display: flex;
    justify-content: space-between;
    height: 28px;
    container-type: inline-size;
  }

  .tablist {
    display: flex;
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .tablist button {
    position: relative;
    height: 28px;
    padding: 0 11px;
    border: 0;
    color: var(--ink-soft);
  }

  /* As wide as when it's bold, so the tabs don't move as the page changes. */
  .tablist button::before {
    content: attr(data-label);
    display: block;
    height: 0;
    overflow: hidden;
    font-weight: 600;
    visibility: hidden;
  }

  .tablist button:focus-visible {
    outline-offset: -2px;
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

  .quick button {
    padding: 4px 7px;
  }

  /* Narrow: tighter, so every page's tab still shows. */
  @container (max-width: 640px) {
    .tablist button {
      padding: 0 3px;
      font-size: 12px;
    }

    .tablist [aria-selected="true"]::after {
      right: 4px;
      left: 4px;
    }

    .quick button {
      padding: 4px;
    }
  }

  .quick {
    flex: none;
    display: flex;
    align-items: center;
  }

  .quick .dirty {
    color: var(--felt);
  }

  .symbol {
    flex: none;
    width: 16px;
    font: 600 14px/1 var(--font-figurine);
    text-align: center;
  }

  .nag {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .nag .symbol {
    width: 22px;
  }

  .tick {
    width: 14px;
    margin-left: auto;
    color: var(--felt);
  }

  .squares {
    flex: none;
    width: 24px;
    height: 24px;
    background: conic-gradient(
        var(--board-dark) 25%,
        var(--board-light) 0 50%,
        var(--board-dark) 0 75%,
        var(--board-light) 0
      )
      0 0 / 12px 12px;
    box-shadow: 0 0 0 1px var(--rule);
  }

  .swatches {
    width: min(470px, calc(100vw - 40px));
  }
</style>
