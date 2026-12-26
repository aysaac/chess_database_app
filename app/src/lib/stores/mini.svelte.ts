import { api } from "../api";
import type { LinePositionDto } from "../bindings/LinePositionDto";
import type { ReferenceLineDto } from "../bindings/ReferenceLineDto";
import type { TopGameDto } from "../bindings/TopGameDto";
import { formatCount } from "../format";
import { game } from "./game.svelte";
import { notices } from "./notify.svelte";
import type { TreeTarget } from "./tree.svelte";

/**
 * What the mini board (OPEN-14 3d) steps through: a game from the top games
 * or a line from the main variations. It never changes the main board.
 */
export type MiniLine = {
  kind: "game" | "line";
  /** Which game or line: `game:<id>`, `main` or `line:<n>`. */
  key: string;
  positions: LinePositionDto[];
  /** The board's position in it (where it was loaded). */
  start: number;
  /** The position shown. */
  index: number;
  /** "Kramnik – Mamedyarov, 2018", or "Main line" / "Line 3". */
  title: string;
  /** The game, for a game. */
  game: TopGameDto | null;
  /** The position it was loaded at (its `home`); it goes back when that changes. */
  fen: string;
};

/** Where a mini board is with nothing loaded: the position it follows. */
export type MiniHome = {
  fen: string;
  lastMove: string[] | null;
  orientation: "white" | "black";
  /** Its caption there, and for a loaded line that starts there. */
  caption: string;
  start: string;
  /** The button that goes back there: its label and tooltip. */
  back: string;
  backTitle: string;
};

/** What a mini board shows (`MiniBoard.svelte`): a `MiniStore`, or a player's dossier (REF-01). */
export interface MiniSource {
  readonly mini: MiniLine | null;
  readonly home: MiniHome;
  step(dir: "start" | "back" | "forward" | "end"): void;
  reset(): void;
}

/** What a table of games (`TopGames.svelte`) shows and opens games with. */
export interface GamesSource {
  readonly selected: number | null;
  selectGame(g: TopGameDto): Promise<void>;
  step(dir: "start" | "back" | "forward" | "end"): void;
  openGame(g: TopGameDto, newTab?: boolean): Promise<void>;
}

export const START_FEN = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/** "6.d4", "6…dxc4": a move of a line with its number. */
export function moveLabel(p: LinePositionDto): string {
  return p.san ? `${p.moveNumber}${p.white ? "." : "…"}${p.san}` : "";
}

/** A line's moves as text, "6.b3 c5 7.Bb2", numbering Black's first move "6…c5". */
export function lineText(positions: LinePositionDto[]): string {
  return positions
    .filter((p) => p.san)
    .map((p, i) => (p.white || i === 0 ? moveLabel(p) : p.san))
    .join(" ");
}

/** "Kramnik – Mamedyarov, 2018". */
export function gameTitle(g: { white: string; black: string; year: number | null }): string {
  const name = (n: string) => n.split(",")[0].trim() || "Unknown player";
  return `${name(g.white)} – ${name(g.black)}${g.year ? `, ${g.year}` : ""}`;
}

/**
 * A list of games with a mini board beside it (`TopGames.svelte`,
 * `MiniBoard.svelte`): the Reference tab (OPEN-14) and the Plan Explorer
 * (OPEN-16) each have their own, which follow the main board. A player's
 * dossier (REF-01) follows its own tree instead.
 */
export abstract class MiniStore implements MiniSource, GamesSource {
  /** The top game selected (its id). */
  selected = $state<number | null>(null);
  /** What the mini board steps through; null: the main board's position. */
  mini = $state.raw<MiniLine | null>(null);
  #miniSeq = 0;

  /** The database the games are in. */
  abstract get target(): TreeTarget | null;

  /** The main board's position, which the mini board starts from. */
  get home(): MiniHome {
    return {
      fen: game.view?.fen ?? START_FEN,
      lastMove: game.view?.lastMove ?? null,
      orientation: game.orientation,
      caption: "The position on the board",
      start: "The board's position",
      back: "Back to the board's position",
      backTitle: "Back to the main board's position",
    };
  }

  /** Shows a top game on the mini board, at the board's position. */
  async selectGame(g: TopGameDto) {
    const view = game.view;
    const target = this.target;
    if (!view || !target) return;
    this.selected = g.id;
    const seq = ++this.#miniSeq;
    try {
      const line = await api.gameLine(target.handle, g.id, view.session);
      if (seq !== this.#miniSeq || game.view?.fen !== view.fen) return;
      this.mini = {
        kind: "game",
        key: `game:${g.id}`,
        positions: line.positions,
        start: line.start,
        index: line.start,
        title: gameTitle(line),
        game: g,
        fen: view.fen,
      };
    } catch (e) {
      if (seq === this.#miniSeq) notices.error(e);
    }
  }

  /**
   * Shows a line on the mini board, at the board's position (its start).
   * `key` names it: `main`, or `line:<n>` for the n-th line.
   */
  selectLine(line: ReferenceLineDto, key: string, title: string) {
    const view = game.view;
    if (!view) return;
    this.#miniSeq++;
    this.selected = null;
    this.mini = {
      kind: "line",
      key,
      positions: line.positions,
      start: 0,
      index: 0,
      title: `${title} (${formatCount(line.games)} ${line.games === 1 ? "game" : "games"})`,
      game: null,
      fen: view.fen,
    };
  }

  /** Steps the mini board through its game or line; nothing moves on the main board. */
  step(dir: "start" | "back" | "forward" | "end") {
    const mini = this.mini;
    if (!mini) return;
    const last = mini.positions.length - 1;
    const to = { start: 0, back: mini.index - 1, forward: mini.index + 1, end: last }[dir];
    this.mini = { ...mini, index: Math.max(0, Math.min(last, to)) };
  }

  /** Back to the main board's position (⟲, and whenever the main board moves). */
  reset() {
    this.#miniSeq++;
    this.mini = null;
    this.selected = null;
  }

  /**
   * Opens a top game on the main board, as opening from the list does. If
   * it's on the mini board at the board's position, opens at the position
   * shown there; otherwise where it first reaches the board's position.
   */
  async openGame(g: TopGameDto, newTab = false) {
    const target = this.target;
    if (!target) return;
    const mini = this.mini;
    const onMini = mini?.kind === "game" && mini.game?.id === g.id && mini.fen === game.view?.fen;
    const ply = onMini ? mini.positions[mini.index].ply : g.ply;
    await game.open(target.handle, g.id, null, newTab ? "tab" : "auto", ply);
  }
}
