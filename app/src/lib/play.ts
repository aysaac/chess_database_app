// The Play zone's texts and sums (PLAY-*), apart from its state (stores/play.svelte.ts).
import type { PlayOpponentDto } from "./bindings/PlayOpponentDto";
import type { PlayMoveDto } from "./bindings/PlayMoveDto";
import type { PlayStepDto } from "./bindings/PlayStepDto";
import type { PlayPaceDto } from "./bindings/PlayPaceDto";
import type { PlaySpeedDto } from "./bindings/PlaySpeedDto";

export type Side = "white" | "black";
export const other = (side: Side): Side => (side === "white" ? "black" : "white");

/** The opponents (PLAY-05), as in the mockup; null is the engine as it is. */
export const OPPONENTS: { id: PlayOpponentDto | null; name: string; says: string }[] = [
  { id: "allrounder", name: "Allrounder", says: "Plays a bit of everything." },
  { id: "attacker", name: "Attacker", says: "Goes for your king, and gives up material to get there." },
  { id: "swindler", name: "Swindler", says: "Wild gambits and traps, sound or not." },
  { id: "positional", name: "Positional", says: "Good pawns, a safe king and patience." },
  { id: "hypermodern", name: "Hypermodern", says: "Lets you take the centre, then attacks it from the sides." },
  { id: "timid", name: "Timid", says: "Stays safe and avoids complications." },
  { id: "endgame", name: "Endgame", says: "Swaps pieces and beats you in the endgame." },
  { id: null, name: "Stockfish", says: "The plain engine, with no style of its own." },
];
export const opponentOf = (id: unknown) => OPPONENTS.find((o) => o.id === id) ?? OPPONENTS[OPPONENTS.length - 1];

/** Classic's playing levels; null: full strength. Stockfish plays no weaker than the first. */
export const LEVELS: { name: string; elo: number | null }[] = [
  { name: "Hobby player", elo: 1320 },
  { name: "Club player", elo: 1500 },
  { name: "Strong club player", elo: 1800 },
  { name: "Master candidate", elo: 2100 },
  { name: "Grandmaster", elo: 2500 },
  { name: "Full strength", elo: null },
];
/** The level closest to a rating. */
export function nearestLevel(elo: number | null): number {
  if (elo === null) return LEVELS.length - 1;
  const off = LEVELS.map((l) => (l.elo === null ? Infinity : Math.abs(l.elo - elo)));
  return off.indexOf(Math.min(...off));
}

/** The times offered, as minutes and seconds per move. */
export const TIMES: { min: number; inc: number; name: string }[] = [
  { min: 1, inc: 0, name: "Bullet" },
  { min: 2, inc: 1, name: "Bullet" },
  { min: 3, inc: 0, name: "Blitz" },
  { min: 3, inc: 2, name: "Blitz" },
  { min: 5, inc: 0, name: "Blitz" },
  { min: 5, inc: 3, name: "Blitz" },
  { min: 10, inc: 0, name: "Rapid" },
  { min: 10, inc: 5, name: "Rapid" },
  { min: 15, inc: 10, name: "Rapid" },
];

/** One clock for the whole game. */
export function clockPace(minutes: number, seconds: number): PlayPaceDto {
  return { kind: "clock", stages: [{ moves: null, timeMs: Math.round(minutes * 60_000), incMs: Math.round(seconds * 1000) }] };
}

const within = (n: unknown, min: number, max: number) => typeof n === "number" && n >= min && n <= max;

/** The pace saved as text; null if there's none, or it isn't one this version can play. */
export function readPace(text: string): PlayPaceDto | null {
  try {
    const p = JSON.parse(text) as PlayPaceDto | null;
    if (p?.kind === "moveTime" && within(p.ms, 100, 3_600_000)) return p;
    if (p?.kind === "depth" && within(p.depth, 1, 60)) return p;
    if (p?.kind !== "clock" || !Array.isArray(p.stages) || !within(p.stages[0]?.timeMs, 1000, 86_400_000)) return null;
    const ok = p.stages.every(
      (s) => within(s?.timeMs, 0, 86_400_000) && within(s.incMs, 0, 3_600_000) && (s.moves === null || within(s.moves, 1, 1000)),
    );
    return ok ? p : null;
  } catch {
    return null;
  }
}

/** Without clocks the engine takes a second for a move. */
export const NO_CLOCK: PlayPaceDto = { kind: "moveTime", ms: 1000 };

const round = (n: number) => String(Math.round(n * 100) / 100);

/** "5+3", "120 min/40 + 30 min", "No clock"… */
export function paceLabel(pace: PlayPaceDto): string {
  if (pace.kind === "depth") return `No clock, depth ${pace.depth}`;
  if (pace.kind === "moveTime") return pace.ms === NO_CLOCK_MS ? "No clock" : `No clock, ${round(pace.ms / 1000)} s a move`;
  const [first, ...more] = pace.stages;
  if (!more.length && first) return `${round(first.timeMs / 60_000)}+${round(first.incMs / 1000)}`;
  return pace.stages
    .map((s) => `${round(s.timeMs / 60_000)} min${s.moves ? `/${s.moves}` : ""}${s.incMs ? ` (+${round(s.incMs / 1000)} s)` : ""}`)
    .join(" + ");
}
const NO_CLOCK_MS = 1000;

export const SPEED_NAMES: Record<PlaySpeedDto, string> = { bullet: "Bullet", blitz: "Blitz", rapid: "Rapid", classical: "Classical" };

/** The time control a game counts for (PLAY-06), by the time for 40 moves; `Speed::of` in Rust decides. */
export function speedOf(pace: PlayPaceDto): PlaySpeedDto | null {
  if (pace.kind !== "clock") return null;
  let [ms, left] = [0, 40];
  for (const s of pace.stages) {
    const moves = Math.min(s.moves ?? left, left);
    ms += s.timeMs + moves * s.incMs;
    left -= moves;
    if (!left) break;
  }
  const seconds = Math.floor(ms / 1000);
  return seconds < 180 ? "bullet" : seconds < 480 ? "blitz" : seconds < 1500 ? "rapid" : "classical";
}

/** "1480", or "1480?" from few games. */
export const ratingText = (rating: number, provisional: boolean) => `${rating}${provisional ? "?" : ""}`;
/** "+12", "−7" or "0". */
export const signed = (n: number) => (n > 0 ? `+${n}` : n < 0 ? `−${-n}` : "0");

/** What a clock shows: "1:05:09", "4:59", and tenths under ten seconds. */
export function clockText(ms: number): string {
  if (ms <= 0) return "0:00";
  if (ms < 10_000) {
    // Rounded down, as it runs out at 0.
    const tenths = Math.floor(ms / 100);
    return `0:0${Math.floor(tenths / 10)}.${tenths % 10}`;
  }
  return spentText(ms);
}

/** The same without tenths: "0:07". */
export function spentText(ms: number): string {
  const s = Math.floor(ms / 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  const h = Math.floor(s / 3600);
  const m = Math.floor(s / 60) % 60;
  return h ? `${h}:${two(m)}:${two(s % 60)}` : `${m}:${two(s % 60)}`;
}

const ROLES = { p: "pawn", n: "knight", b: "bishop", r: "rook", q: "queen" } as const;
type Letter = keyof typeof ROLES;
export type Role = (typeof ROLES)[Letter];
const VALUES: Record<Letter, number> = { p: 1, n: 3, b: 3, r: 5, q: 9 };
const LETTERS = Object.keys(ROLES) as Letter[];

function count(fen: string, side: Side): Record<Letter, number> {
  const n = { p: 0, n: 0, b: 0, r: 0, q: 0 };
  for (const c of fen.split(" ")[0] ?? "") {
    const letter = c.toLowerCase() as Letter;
    if (letter in n && (c === letter) === (side === "black")) n[letter]++;
  }
  return n;
}

/** The pieces `side` has taken since `start`, and how far ahead it is in pawns (0 if it isn't). */
export function captured(start: string, now: string, side: Side): { pieces: Role[]; lead: number } {
  const [had, has, own] = [count(start, other(side)), count(now, other(side)), count(now, side)];
  // A pawn that promoted wasn't taken.
  const promoted = LETTERS.filter((l) => l !== "p").reduce((n, l) => n + Math.max(0, has[l] - had[l]), 0);
  const pieces = LETTERS.flatMap((l) =>
    Array<Role>(Math.max(0, had[l] - has[l] - (l === "p" ? promoted : 0))).fill(ROLES[l]),
  );
  const lead = LETTERS.reduce((n, l) => n + VALUES[l] * (own[l] - has[l]), 0);
  return { pieces, lead: Math.max(0, lead) };
}

export type MoveCell = { ply: number; san: string };
export type MoveRow = { number: number; white: MoveCell | null; black: MoveCell | null };

/** The moves as a score sheet; `ply` is 1 for the first one. */
export function moveRows(moves: PlayMoveDto[], whiteFirst: boolean, firstNumber: number): MoveRow[] {
  const rows: MoveRow[] = [];
  moves.forEach((m, i) => {
    const cell = { ply: i + 1, san: m.san };
    const at = i + (whiteFirst ? 0 : 1);
    if (at % 2 === 0) rows.push({ number: firstNumber + at / 2, white: cell, black: null });
    else if (rows.length) rows[rows.length - 1].black = cell;
    else rows.push({ number: firstNumber, white: null, black: cell });
  });
  return rows;
}

/** Today for a game's Date tag, by the user's calendar. */
export function pgnDate(now: Date): string {
  const two = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}.${two(now.getMonth() + 1)}.${two(now.getDate())}`;
}

/** Fritz's times for a blitz game, as minutes and seconds per move. */
export const BLITZ_DEFAULTS: [number, number][] = [[5, 0], [25, 0], [4, 2], [15, 10], [10, 0], [60, 0], [2, 12], [90, 30]];

export const START_FEN = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
/** White's moves there, for making one before a game has started. */
export const START_DESTS: Record<string, string[]> = {
  ...Object.fromEntries([..."abcdefgh"].map((f) => [`${f}2`, [`${f}3`, `${f}4`]])),
  b1: ["a3", "c3"],
  g1: ["f3", "h3"],
};

/** Whether a pawn gets to the last rank with this move. */
export function promotes(fen: string, orig: string, dest: string): boolean {
  if (!/[18]$/.test(dest)) return false;
  let file = 0;
  for (const c of fen.split("/")[8 - Number(orig[1])] ?? "") {
    if (c === " ") break;
    if (file === orig.charCodeAt(0) - 97) return c.toLowerCase() === "p";
    file += Number(c) || 1;
    if (file > orig.charCodeAt(0) - 97) return false;
  }
  return false;
}

export const turnOf = (fen: string): Side => (fen.split(" ")[1] === "b" ? "black" : "white");

/** "White is 0:12 ahead". */
export function clockDifference(white: number, black: number): string {
  const ahead = Math.floor(Math.abs(white - black) / 1000);
  if (!ahead) return "Level on time";
  return `${white > black ? "White" : "Black"} is ${spentText(ahead * 1000)} ahead`;
}

/** A line of moves with their numbers: "12…Nf6 13.Bg5". */
export function lineText(moves: { san: string; moveNumber: number; white: boolean }[]): string {
  return moves.map((m, i) => (m.white ? `${m.moveNumber}.` : i ? "" : `${m.moveNumber}…`) + m.san).join(" ");
}

/** The lines of a calculation (TRN-08): each follows its first moves to the end, then what branches off it. */
export function calcLines(steps: PlayStepDto[]): { depth: number; steps: PlayStepDto[] }[] {
  const lines: { depth: number; steps: PlayStepDto[] }[] = [];
  const after = (id: number) => steps.filter((s) => s.parent === id);
  const follow = (first: PlayStepDto, depth: number) => {
    const line = [first];
    for (let next = after(first.id)[0]; next; next = after(next.id)[0]) line.push(next);
    lines.push({ depth, steps: line });
    for (const s of line) for (const other of after(s.id).slice(1)) follow(other, depth + 1);
  };
  for (const s of after(0)) follow(s, 0);
  return lines;
}

const GRADES = {
  best: ["", "Best"],
  correct: ["", "Correct"],
  imprecise: ["?!", "Imprecise"],
  blunder: ["?", "Blunder"],
  bigBlunder: ["??", "Big blunder"],
} as const;
/** "?" after a calculated move. */
export const stepMark = (s: PlayStepDto) => (s.punishes ? "!" : s.grade ? GRADES[s.grade][0] : "");
/** What to say about it. */
export function stepNote(s: PlayStepDto, scored: boolean): string {
  if (!scored) return "";
  if (s.legal === false) return "This move isn’t legal here";
  if (s.legal === null || !s.grade) return "Not judged: it comes after an illegal move";
  return GRADES[s.grade][1] + (s.punishes ? ", and it punishes a blunder" : "") + (s.better ? `. ${s.better} was better` : "");
}

/** What a move does to a puzzle (TRN-01): the listed one, or another that mates, is right. */
export function tryPuzzle(
  step: { uci: string; mates: string[] },
  uci: string,
): "right" | "wrong" | "promotion" {
  if (uci === step.uci || step.mates.includes(uci)) return "right";
  if (uci.length === 4 && [step.uci, ...step.mates].some((m) => m.length === 5 && m.startsWith(uci))) return "promotion";
  return "wrong";
}

/** `nag` on or off among `nags`; a move has one mark and one evaluation at most. */
export function toggleNag(nags: number[], nag: number): number[] {
  const kind = (n: number) => (n <= 6 ? "move" : n >= 10 && n <= 19 ? "position" : n);
  const rest = nags.filter((n) => kind(n) !== kind(nag));
  return nags.includes(nag) ? rest : [...rest, nag].sort((a, b) => a - b);
}
