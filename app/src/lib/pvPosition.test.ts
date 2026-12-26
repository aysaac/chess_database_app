import assert from "node:assert/strict";
import { test } from "node:test";
import { positionAfter } from "./pvPosition.ts";

const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

test("plays a line from the start position", () => {
  const moves = ["e2e4", "e7e5", "g1f3"];
  assert.equal(positionAfter(START, moves, 0)?.fen, "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR");
  assert.equal(positionAfter(START, moves, 2)?.fen, "rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R");
  assert.deepEqual(positionAfter(START, moves, 2)?.lastMove, ["g1", "f3"]);
});

test("handles captures, castling, en passant and promotion", () => {
  // White castles short, black castles long.
  const castle = "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1";
  assert.equal(positionAfter(castle, ["e1g1"], 0)?.fen, "r3k2r/8/8/8/8/8/8/R4RK1");
  assert.equal(positionAfter(castle, ["e1g1", "e8c8"], 1)?.fen, "2kr3r/8/8/8/8/8/8/R4RK1");
  // En passant removes the pawn that moved two squares.
  const ep = "8/8/8/3pP3/8/8/8/k6K w - d6 0 1";
  assert.equal(positionAfter(ep, ["e5d6"], 0)?.fen, "8/8/3P4/8/8/8/8/k6K");
  // Promotion, with a capture.
  const promo = "1r5k/P7/8/8/8/8/8/K7 w - - 0 1";
  assert.equal(positionAfter(promo, ["a7b8q"], 0)?.fen, "1Q5k/8/8/8/8/8/8/K7");
  assert.equal(positionAfter("7k/8/8/8/8/8/p7/1K6 b - - 0 1", ["a2a1n"], 0)?.fen, "7k/8/8/8/8/8/8/nK6");
});

test("castling written as king takes its own rook (Chess960) draws the castled position", () => {
  const castle = "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1";
  assert.equal(positionAfter(castle, ["e1h1"], 0)?.fen, "r3k2r/8/8/8/8/8/8/R4RK1");
  assert.equal(positionAfter(castle, ["e1a1"], 0)?.fen, "r3k2r/8/8/8/8/8/8/2KR3R");
  assert.equal(positionAfter(castle, ["e1h1", "e8a8"], 1)?.fen, "2kr3r/8/8/8/8/8/8/R4RK1");
});

test("gives null for an index outside the line or a move that doesn't fit", () => {
  assert.equal(positionAfter(START, ["e2e4"], 1), null);
  assert.equal(positionAfter(START, ["e2e4"], -1), null);
  assert.equal(positionAfter(START, ["e4e5"], 0), null);
  assert.equal(positionAfter("garbage", ["e2e4"], 0), null);
});
