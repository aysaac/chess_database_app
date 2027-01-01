<script lang="ts">
  import { onMount } from "svelte";
  import { Chessground } from "@lichess-org/chessground";
  import type { Api } from "@lichess-org/chessground/api";
  import type { DrawBrush, DrawBrushes, DrawShape } from "@lichess-org/chessground/draw";
  import type { Key } from "@lichess-org/chessground/types";
  import type { NotationMoveDto } from "../bindings/NotationMoveDto";
  import type { ShapeDto } from "../bindings/ShapeDto";
  import { squareClasses } from "../assist";
  import { analysis } from "../stores/analysis.svelte";
  import { assist } from "../stores/assist.svelte";
  import { board as boardPrefs } from "../stores/board.svelte";
  import { game } from "../stores/game.svelte";
  import { training } from "../stores/training.svelte";
  import { plans } from "../stores/plans.svelte";
  import PromotionPicker from "./PromotionPicker.svelte";

  // The colour here only fills a label; the CSS gives the arrow its own.
  const THREAT_BRUSH: DrawBrush = { key: "threat", color: "#a23a2c", opacity: 0.9, lineWidth: 13 };

  let el: HTMLDivElement;
  // Raw: a deep $state keeps its own copy of what's read from `cg.state`, which
  // chessground changes underneath.
  let cg: Api | undefined = $state.raw();

  function toDests(dests: { [key in string]?: string[] }): Map<Key, Key[]> {
    const map = new Map<Key, Key[]>();
    for (const [from, tos] of Object.entries(dests)) map.set(from as Key, (tos ?? []) as Key[]);
    return map;
  }

  function toShapes(shapes: ShapeDto[]): DrawShape[] {
    return shapes.map((s) => ({ orig: s.orig as Key, dest: s.dest as Key | undefined, brush: s.brush }));
  }

  onMount(() => {
    cg = Chessground(el, {
      coordinates: true,
      animation: { enabled: true, duration: 160 },
      highlight: { lastMove: true, check: true },
      premovable: { enabled: false },
      movable: {
        free: false,
        showDests: true,
        events: { after: (orig, dest) => game.play(orig, dest) },
      },
      // Calculating (TRN-03), the pieces stay put: moves are entered by
      // their two squares.
      events: { select: (key) => training.clickSquare(key) },
      drawable: {
        enabled: true,
        // Added to chessground's own brushes (its config merges). The
        // threat arrow (ENG-07) is dashed, in --danger, by the CSS below.
        brushes: { threat: THREAT_BRUSH } as Partial<DrawBrushes> as DrawBrushes,
        onChange: (shapes) =>
          game.setShapes(
            shapes
              .filter((s) => s.brush)
              .map((s) => ({ orig: s.orig, dest: s.dest, brush: s.brush! })),
          ),
      },
    });
    // For smoke drivers, which can't pick up a piece otherwise (scripts/smoke/README.md).
    if (import.meta.env.DEV) Object.assign(window, { __board: cg });
    const resize = new ResizeObserver(() => cg?.redrawAll());
    resize.observe(el);
    return () => {
      resize.disconnect();
      cg?.destroy();
    };
  });

  /** The session whose position is on the board. */
  let drawn: number | null = null;

  // Sync the board with the current view.
  $effect(() => {
    const view = game.view;
    void game.boardVersion;
    if (!cg || !view) return;
    if (training.active) return syncTraining(cg);
    drawn = view.session;
    cg.set({ drawable: { enabled: true } });
    const turn = view.turn === "black" ? "black" : "white";
    cg.set({
      fen: view.fen,
      orientation: game.orientation,
      turnColor: turn,
      lastMove: (view.lastMove ?? undefined) as Key[] | undefined,
      check: view.check,
      movable: { color: turn, dests: toDests(view.dests) },
    });
    cg.setShapes(toShapes(view.shapes));
  });

  /**
   * The board while a game is trained (TRN-03): the position to guess in,
   * or the analysis's. Without the game's drawings, which can give the next
   * move away.
   */
  function syncTraining(cg: Api) {
    const view = game.view!;
    const free = training.board;
    // The piece stays where it was put while the guess is compared (not
    // after a look at another game).
    const still = training.busy && drawn === view.session;
    drawn = view.session;
    if (still) return cg.set({ movable: { color: undefined, dests: new Map() } });
    const at = free ?? view;
    const turn = at.turn === "black" ? "black" : "white";
    const canMove = training.canMove && !free?.frozen;
    cg.set({
      fen: free?.frozen && training.peek ? free.realFen : at.fen,
      orientation: game.orientation,
      turnColor: turn,
      lastMove: (at.lastMove ?? undefined) as Key[] | undefined,
      check: at.check,
      movable: { color: canMove ? turn : undefined, dests: canMove ? toDests(at.dests) : new Map() },
      drawable: { enabled: !free?.frozen },
    });
    cg.setShapes(training.state?.mode === "read" ? toShapes(view.shapes) : []);
  }

  // Calculating, holding the right button shows where the moves lead.
  function peek(e: PointerEvent) {
    if (e.button === 2 && training.board?.frozen && el.contains(e.target as Node)) training.peek = true;
  }

  // Display options (UI-01). Coordinates are drawn once, so they need a redraw.
  $effect(() => {
    const coordinates = boardPrefs.coordinates;
    const showDests = boardPrefs.legalMoves;
    const lastMove = boardPrefs.lastMove;
    if (!cg) return;
    cg.set({ coordinates, movable: { showDests }, highlight: { lastMove, check: true } });
    cg.redrawAll();
  });

  /** The picked-up or clicked piece's square. */
  let held: Key | undefined = $state();

  // chessground says when a square is clicked, not when a piece is let go or
  // put down, so its state is read after each press and release (its own
  // listeners are on the board and the document, before the window's).
  const readHeld = () => (held = cg?.state.selected);
  const pickUp = () => {
    if (readHeld()) assist.pickedUp();
  };
  let coloured = false;

  // Assisted analysis (ENG-10): the squares the piece in hand can go to,
  // coloured by how good the move is, and updated while it's held.
  $effect(() => {
    const moves = assist.moves;
    const view = game.view;
    void game.boardVersion;
    if (!cg) return;
    // A new position can put the piece down.
    void held;
    const from = cg.state.selected;
    const dests = (from && view?.dests[from]) || [];
    const king = !!from && cg.state.pieces.get(from)?.role === "king";
    const custom = from && moves.size ? squareClasses(moves, from, dests, king) : new Map();
    // The running engine's updates come ten times a second.
    if (!custom.size && !coloured) return;
    coloured = custom.size > 0;
    cg.set({ highlight: { custom: custom as Map<Key, string> } });
  });

  // While the next-move picker is open, its moves show as arrows (the
  // highlighted one on top), over the opponent's threat (ENG-07) while the
  // engine shows it. The route of the plan chosen in the Plan explorer
  // (OPEN-16) is under both. Auto shapes aren't part of the game's drawings.
  $effect(() => {
    const branch = game.branch;
    const selected = game.branchSelected;
    const threat = analysis.threat?.line?.moves[0];
    const route = plans.arrows;
    if (!cg) return;
    const arrow = (m: { uci: string }, brush: string): DrawShape => ({
      orig: m.uci.slice(0, 2) as Key,
      dest: m.uci.slice(2, 4) as Key,
      brush,
    });
    if (training.active) {
      // The hints' squares, the mistake to replace, or the first square of
      // a calculated move; no threats, which help too much.
      const s = training.state;
      const marks: DrawShape[] = (s?.hintSquares ?? []).map((k) => ({ orig: k as Key, brush: "green" }));
      if (s?.retry && s.feedback?.yours && !training.busy) {
        marks.push(arrow(s.feedback.yours, s.feedback.verdict === "offRepertoire" ? "yellow" : "red"));
      }
      if (training.board) marks.length = 0;
      if (training.selected) marks.push({ orig: training.selected as Key, brush: "blue" });
      cg.setAutoShapes(marks);
      return;
    }
    const others = (branch ?? []).filter((_, i) => i !== selected);
    const arrows = route.map(([orig, dest]) => ({ orig: orig as Key, dest: dest as Key, brush: "blue" }) as DrawShape);
    if (threat) arrows.push(arrow(threat, "threat"));
    arrows.push(...others.map((m: NotationMoveDto) => arrow(m, "paleGrey")));
    if (branch?.[selected]) arrows.push(arrow(branch[selected], "blue"));
    cg.setAutoShapes(arrows);
  });
</script>

<svelte:window
  onmousedown={pickUp}
  onmouseup={readHeld}
  ontouchstart={pickUp}
  ontouchend={readHeld}
  onpointerdown={peek}
  onpointerup={(e) => {
    if (e.button === 2) training.peek = false;
  }}
/>
<div class="board chessboard" bind:this={el}></div>
{#if game.pendingPromotion}
  <PromotionPicker
    color={game.pendingPromotion.color}
    onPick={(role) => game.choosePromotion(role)}
  />
{/if}

<style>
  .board {
    width: 100%;
    height: 100%;
  }

  /* The threat arrow (ENG-07): dashed and in --danger, unlike the solid
     arrows the user draws and the next-move picker's. CSS overrides the
     colours chessground writes as attributes. */
  .board :global(svg.cg-shapes line[marker-end="url(#arrowhead-threat)"]) {
    stroke: var(--danger);
    stroke-linecap: butt;
    stroke-dasharray: 0.24 0.12;
  }

  .board :global(svg.cg-shapes marker#arrowhead-threat path) {
    fill: var(--danger);
  }
</style>
