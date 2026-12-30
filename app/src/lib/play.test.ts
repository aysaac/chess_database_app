import assert from "node:assert/strict";
import { test } from "node:test";
import { captured, clockPace, clockText, moveRows, NO_CLOCK, paceLabel, pgnDate, readPace, spentText } from "./play.ts";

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
