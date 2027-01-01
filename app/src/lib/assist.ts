// The colours of assisted analysis (ENG-10), kept free of Svelte and Tauri
// so `npm test` can run it (assist.test.ts).
import type { EvalDto } from "./bindings/EvalDto";

/** How good a move is, by what it loses against the best one. */
export type Grade = "mate" | "great" | "good" | "inaccuracy" | "mistake" | "blunder";

export interface GradedMove {
  grade: Grade;
  /** The best move in the position: one, also among equals. */
  best: boolean;
}

/** A move and its evaluation, from White's point of view. */
export interface ScoredMove {
  uci: string;
  eval: EvalDto;
}

// Losses in winning chances, which go from -1 (lost) to 1 (won). From
// `inaccuracy` on they're the blunder check's (crates/chess-engine/src/review.rs).
const GOOD = 0.04;
const INACCURACY = 0.1;
const MISTAKE = 0.2;
const BLUNDER = 0.3;

/** Winning chances of the side to move, -1…1 (Lichess's model, as `Score::win_chance`). */
function chances(e: EvalDto, white: boolean): number {
  const sign = white ? 1 : -1;
  if (e.mate !== null) return sign * Math.sign(e.mate);
  return sign * (2 / (1 + Math.exp(-0.00368208 * (e.cp ?? 0))) - 1);
}

/** The best of `moves`: among mates the quickest, among equals the first. */
function bestOf(moves: readonly ScoredMove[], white: boolean): string | undefined {
  const sign = white ? 1 : -1;
  const rank = (e: EvalDto) => {
    if (e.mate === null) return sign * (e.cp ?? 0);
    // Being mated late is better than soon.
    return sign * e.mate > 0 ? 1e6 - Math.abs(e.mate) : -1e6 + Math.abs(e.mate);
  };
  let best: ScoredMove | undefined;
  for (const m of moves) if (!best || rank(m.eval) > rank(best.eval)) best = m;
  return best?.uci;
}

/**
 * The deeper score of each move, the newer among equals. A position scanned
 * again starts with a few shallow scores, which would blink the colours off.
 */
export function deepest<T extends { uci: string; depth: number }>(old: readonly T[], scan: readonly T[]): T[] {
  const moves = new Map(old.map((m) => [m.uci, m]));
  for (const m of scan) if (m.depth >= (moves.get(m.uci)?.depth ?? 0)) moves.set(m.uci, m);
  return [...moves.values()];
}

/**
 * Grades the moves of a position by UCI notation. `lines` are the running
 * engine's (the first move of each), and count as they are whatever their
 * depth; `scan` has every move, from a short search, and fills in the rest.
 * The engine puts its lines above every other move, so a scanned move is
 * never better than the last of them, whatever the scan thought.
 */
export function gradeMoves(
  scan: readonly ScoredMove[],
  lines: readonly ScoredMove[],
  white: boolean,
): Map<string, GradedMove> {
  const values = new Map<string, number>();
  for (const m of lines) {
    // While the engine works on a depth the same move can be in two lines:
    // the first is the newer.
    if (!values.has(m.uci)) values.set(m.uci, chances(m.eval, white));
  }
  const worstLine = Math.min(...values.values());
  for (const m of scan) {
    if (!values.has(m.uci)) values.set(m.uci, Math.min(chances(m.eval, white), worstLine));
  }
  const best = Math.max(...values.values());
  const first = lines[0]?.uci ?? bestOf(scan, white);
  const mates = new Set([...lines, ...scan].filter((m) => (m.eval.mate ?? 0) * (white ? 1 : -1) > 0).map((m) => m.uci));
  const graded = new Map<string, GradedMove>();
  for (const [uci, value] of values) {
    const loss = best - value;
    // Capped below a line that doesn't mate, a mate the scan saw isn't one.
    const grade: Grade =
      mates.has(uci) && value === 1
        ? "mate"
        : loss < GOOD
          ? "great"
          : loss < INACCURACY
            ? "good"
            : loss < MISTAKE
              ? "inaccuracy"
              : loss < BLUNDER
                ? "mistake"
                : "blunder";
    graded.set(uci, { grade, best: uci === first });
  }
  return graded;
}

const CASTLING_ROOKS: { readonly [move: string]: string } = { e1g1: "h1", e1c1: "a1", e8g8: "h8", e8c8: "a8" };

/**
 * The classes of the squares the piece on `from` can go to (`dests`), for
 * chessground's `highlight.custom`. A promotion counts as its best piece;
 * castling also colours the rook's square, where the king can be dropped too.
 */
export function squareClasses(
  graded: ReadonlyMap<string, GradedMove>,
  from: string,
  dests: readonly string[],
  king: boolean,
): Map<string, string> {
  const classes = new Map<string, string>();
  const order: Grade[] = ["mate", "great", "good", "inaccuracy", "mistake", "blunder"];
  for (const dest of dests) {
    let move = graded.get(from + dest);
    for (const piece of "qrbn") {
      const promoted = graded.get(from + dest + piece);
      if (promoted && (!move || order.indexOf(promoted.grade) < order.indexOf(move.grade) || promoted.best)) move = promoted;
    }
    if (!move && king) {
      const castling = Object.keys(CASTLING_ROOKS).find((m) => m.startsWith(from) && CASTLING_ROOKS[m] === dest);
      if (castling) move = graded.get(castling);
    }
    if (move) classes.set(dest, `assist assist-${move.grade}${move.best ? " assist-best" : ""}`);
  }
  return classes;
}
