import assert from "node:assert/strict";
import { test } from "node:test";
import { LEVELS, NO_CLOCK, OPPONENTS, calcLines, captured, clockDifference, clockPace, clockText, lineText, moveRows, nearestLevel, opponentOf, paceLabel, pgnDate, promotes, ratingText, readPace, signed, speedOf, spentText, stepMark, stepNote, toggleNag, tryPuzzle } from "./play.ts";

const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

test("clocks show tenths when they get short", () => {
  assert.equal(clockText(300_000), "5:00");
  assert.equal(clockText(3_909_000), "1:05:09");
  assert.equal(clockText(10_000), "0:10");
  assert.equal(clockText(9_990), "0:09.9");
  assert.equal(clockText(40), "0:00.0");
  assert.equal(clockText(-5), "0:00");
  assert.equal(spentText(7_900), "0:07");
});

test("there are eight opponents, and a level for every rating", () => {
  assert.equal(OPPONENTS.length, 8);
  assert.equal(new Set(OPPONENTS.map((o) => o.id)).size, 8);
  assert.equal(opponentOf("timid").name, "Timid");
  for (const unknown of ["", "dragon", null, undefined]) assert.equal(opponentOf(unknown).id, null);
  assert.equal(LEVELS[nearestLevel(1600)].name, "Club player");
  assert.equal(LEVELS[nearestLevel(3000)].name, "Grandmaster");
  assert.equal(LEVELS[nearestLevel(null)].elo, null);
});

test("times are named shortly", () => {
  assert.equal(paceLabel(clockPace(5, 3)), "5+3");
  assert.equal(paceLabel(clockPace(0.5, 0)), "0.5+0");
  assert.equal(paceLabel(NO_CLOCK), "No clock");
  assert.equal(paceLabel({ kind: "depth", depth: 8 }), "No clock, depth 8");
  const stages = [{ moves: 40, timeMs: 7_200_000, incMs: 0 }, { moves: null, timeMs: 1_800_000, incMs: 30_000 }];
  assert.equal(paceLabel({ kind: "clock", stages }), "120 min/40 + 30 min (+30 s)");
});

test("a saved pace that isn't one is left out", () => {
  const long = { kind: "clock", stages: [{ moves: 40, timeMs: 7_200_000, incMs: 0 }, { moves: null, timeMs: 1_800_000, incMs: 0 }] };
  for (const pace of [clockPace(3, 2), NO_CLOCK, { kind: "depth", depth: 9 }, long]) {
    assert.deepEqual(readPace(JSON.stringify(pace)), pace);
  }
  const bad = ["", "5", "null", "{}", '{"kind":"clock"}', '{"kind":"clock","stages":[]}', '{"kind":"clock","stages":[{}]}', '{"kind":"depth"}'];
  for (const text of bad) assert.equal(readPace(text), null, text);
});

test("counts what each side took, but not pawns that promoted", () => {
  assert.deepEqual(captured(START, START, "white"), { pieces: [], lead: 0 });
  const up = "rnb1kbnr/ppp1pppp/8/8/8/8/PPPPPPPP/RNBQKB1R b KQkq - 0 1";
  assert.deepEqual(captured(START, up, "white"), { pieces: ["pawn", "queen"], lead: 7 });
  assert.deepEqual(captured(START, up, "black"), { pieces: ["knight"], lead: 0 });
  const promoted = captured("4k3/P7/8/8/8/8/8/4K3 w - - 0 1", "Q3k3/8/8/8/8/8/8/4K3 b - - 0 1", "black");
  assert.deepEqual(promoted.pieces, []);
});

test("a score sheet can start with Black's move", () => {
  const moves = ["e5", "Nf3", "Nc6"].map((san) => ({ san, uci: "", fen: "", check: false }));
  assert.deepEqual(moveRows(moves, false, 4), [
    { number: 4, white: null, black: { ply: 1, san: "e5" } },
    { number: 5, white: { ply: 2, san: "Nf3" }, black: { ply: 3, san: "Nc6" } },
  ]);
  assert.equal(moveRows(moves, true, 1).length, 2);
});

test("the date is the user's", () => assert.equal(pgnDate(new Date(2026, 0, 5)), "2026.01.05"));

test("the difference between the clocks", () => {
  assert.equal(clockDifference(72_000, 60_000), "White is 0:12 ahead");
  assert.equal(clockDifference(60_000, 60_400), "Level on time");
});

test("a line of moves", () => {
  const m = (san: string, moveNumber: number, white: boolean) => ({ san, moveNumber, white });
  assert.equal(lineText([m("Nf6", 12, false), m("Bg5", 13, true), m("h6", 13, false)]), "12…Nf6 13.Bg5 h6");
});

test("a puzzle takes the listed move or another mate", () => {
  const step = { uci: "e7e8q", mates: ["d1d8"] };
  assert.equal(tryPuzzle(step, "e7e8"), "promotion");
  assert.equal(tryPuzzle(step, "e7e8q"), "right");
  assert.equal(tryPuzzle(step, "d1d8"), "right");
  assert.equal(tryPuzzle(step, "e7e8n"), "wrong");
});

test("a pawn on the last rank promotes", () => {
  const fen = "3r3k/2P5/8/8/8/8/p5R1/7K w - - 0 1";
  assert.equal(promotes(fen, "c7", "c8"), true);
  assert.equal(promotes(fen, "c7", "d8"), true);
  assert.equal(promotes(fen, "a2", "a1"), true);
  assert.equal(promotes(fen, "g2", "g1"), false);
  assert.equal(promotes(fen, "h1", "g1"), false);
  assert.equal(promotes(START, "e2", "e4"), false);
});

test("the lines of a calculation", () => {
  const step = (id: number, parent: number) =>
    ({ id, parent, uci: "e2e4", san: `m${id}`, number: 1, white: true, legal: true, grade: null, points: null, punishes: false, better: null }) as const;
  // 1 2 3, with 4 instead of 3, 5 after it, 6 instead of 2, and 7 instead of 1.
  const lines = calcLines([step(1, 0), step(2, 1), step(3, 2), step(4, 2), step(5, 4), step(6, 1), step(7, 0)]);
  assert.deepEqual(lines.map((l) => [l.depth, ...l.steps.map((s) => s.id)]), [[0, 1, 2, 3], [1, 6], [1, 4, 5], [0, 7]]);
  const bad = { ...step(1, 0), grade: "blunder", better: "Nf3" } as const;
  assert.equal(stepMark(bad), "?");
  assert.equal(stepNote(bad, true), "Blunder. Nf3 was better");
  assert.match(stepNote({ ...step(1, 0), legal: false }, true), /legal/);
  assert.equal(stepNote({ ...step(1, 0), legal: null }, false), "");
});

test("one mark and one evaluation a move", () => {
  assert.deepEqual(toggleNag([1, 14], 2), [2, 14]);
  assert.deepEqual(toggleNag([2, 14], 14), [2]);
  assert.deepEqual(toggleNag([], 18), [18]);
});

test("a game counts for the time control Rust says (PLAY-06)", () => {
  const of = (min: number, inc: number) => speedOf(clockPace(min, inc));
  assert.deepEqual([of(1, 0), of(2, 1), of(3, 0), of(5, 3)], ["bullet", "bullet", "blitz", "blitz"]);
  assert.deepEqual([of(10, 0), of(15, 10), of(25, 0), of(15, 15)], ["rapid", "rapid", "classical", "classical"]);
  assert.equal(speedOf(NO_CLOCK), null);
  const stage = (moves: number | null, min: number) => ({ moves, timeMs: min * 60_000, incMs: 0 });
  assert.equal(speedOf({ kind: "clock", stages: [stage(20, 2), stage(null, 2)] }), "blitz");
  assert.equal(speedOf({ kind: "clock", stages: [stage(40, 5), stage(null, 60)] }), "blitz");
});

test("ratings and what a game did to them", () => {
  assert.deepEqual([ratingText(1480, false), ratingText(1500, true)], ["1480", "1500?"]);
  assert.deepEqual([signed(12), signed(-7), signed(0)], ["+12", "−7", "0"]);
});
