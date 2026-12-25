// The Plan Explorer (OPEN-16): what the tab shows of the plans Rust
// counted. The threshold and the side only choose among them, so changing
// either asks for nothing. Pure, so `npm test` covers it.
import type { PlanDto } from "./bindings/PlanDto";
import type { PlanStatsDto } from "./bindings/PlanStatsDto";

/** Moves of each side to look ahead, as `chess_db::plans` has them. */
export const DEFAULT_MOVES = 10;
export const MAX_MOVES = 40;
/** Percent of the most played plan's games a plan needs to be listed; Rust counts down to 1%. */
export const DEFAULT_THRESHOLD = 10;
export const MAX_THRESHOLD = 100;
/** Moves of a plan at most (the routes table's columns). */
export const MAX_STEPS = 5;

/** `value` as a whole number from 1 to `max`; null when it isn't a number. */
export function wholeNumber(value: unknown, max: number): number | null {
  const n = typeof value === "number" ? value : typeof value === "string" && value.trim() ? Number(value) : NaN;
  return Number.isFinite(n) ? Math.max(1, Math.min(max, Math.round(n))) : null;
}

/** One step of a plan: "c2–c4", "c4×d5" (a pawn changing files captures), "O-O". */
export function stepLabel(piece: string, from: string, to: string): string {
  const files = Math.abs(from.charCodeAt(0) - to.charCodeAt(0));
  // A king goes two files or more only by castling, or none when a
  // Chess960 king castles where it stands.
  if (piece === "K" && (from === to || (from[1] === to[1] && files > 1))) return to[0] === "g" ? "O-O" : "O-O-O";
  // A pawn's plan goes on once it's promoted; what it does on the last rank
  // is a piece's move.
  const pawn = piece === "P" && !"18".includes(from[1]);
  return pawn && files > 0 ? `${from}×${to}` : `${from}–${to}`;
}

/** The steps of a plan, as labels. */
export function steps(plan: PlanDto): string[] {
  return plan.squares.slice(1).map((to, i) => stepLabel(plan.piece, plan.squares[i], to));
}

/** A whole plan: "Nb1–d2–c4", "c2–c4×d5", "O-O". */
export function planLabel(plan: PlanDto): string {
  const letter = plan.piece === "P" ? "" : plan.piece;
  let out = "";
  steps(plan).forEach((label, i) => {
    if (label.startsWith("O")) out += (i ? ", " : "") + label;
    else if (i && !out.endsWith("O")) out += label.slice(2);
    else out += (i ? ", " : "") + letter + label;
  });
  return out;
}

/** The score of `stats` for a side, 0…1; null when no game was decided. */
export function score(stats: PlanStatsDto, white: boolean): number | null {
  const decided = stats.whiteWins + stats.draws + stats.blackWins;
  return decided ? ((white ? stats.whiteWins : stats.blackWins) + stats.draws / 2) / decided : null;
}

/** The plans played in at least `threshold` percent of the games of the most played one. */
export function filterPlans(plans: PlanDto[], threshold: number): PlanDto[] {
  const most = Math.max(0, ...plans.map((p) => p.stats.games));
  const keep = (list: PlanDto[]): PlanDto[] =>
    list.filter((p) => p.stats.games * 100 >= threshold * most).map((p) => ({ ...p, next: keep(p.next) }));
  return keep(plans);
}

/** A row of the tree. */
export type PlanRow = { plan: PlanDto; level: number; parent: number | null; open: boolean };

/** The tree's rows on screen: a plan, then, while it's open, what goes on from it. */
export function planRows(plans: PlanDto[], isOpen: (key: number) => boolean): PlanRow[] {
  const rows: PlanRow[] = [];
  const add = (list: PlanDto[], level: number, parent: number | null) => {
    for (const plan of list) {
      const open = plan.next.length > 0 && isOpen(plan.key);
      rows.push({ plan, level, parent, open });
      if (open) add(plan.next, level + 1, plan.key);
    }
  };
  add(plans, 1, null);
  return rows;
}

/** The routes of two moves or more that go no further, most games first. */
export function routes(plans: PlanDto[]): PlanDto[] {
  const out: PlanDto[] = [];
  const add = (list: PlanDto[]) => {
    for (const p of list) {
      if (p.next.length) add(p.next);
      else if (p.squares.length > 2) out.push(p);
    }
  };
  add(plans);
  return out.sort((a, b) => b.stats.games - a.stats.games);
}

/** The arrows of a plan, one per step (a Chess960 king castling in place has none). */
export function arrows(plan: PlanDto): [string, string][] {
  return plan.squares
    .slice(1)
    .map((to, i): [string, string] => [plan.squares[i], to])
    .filter(([from, to]) => from !== to);
}

/** Finds a plan by its key. */
export function findPlan(plans: PlanDto[], key: number): PlanDto | null {
  for (const p of plans) {
    const hit = p.key === key ? p : findPlan(p.next, key);
    if (hit) return hit;
  }
  return null;
}
