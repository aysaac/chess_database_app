import assert from "node:assert/strict";
import { test } from "node:test";
import { deepest, gradeMoves, squareClasses, type ScoredMove } from "./assist.ts";

const cp = (uci: string, cp: number): ScoredMove => ({ uci, eval: { cp, mate: null } });
const mate = (uci: string, mate: number): ScoredMove => ({ uci, eval: { cp: null, mate } });
const grades = (m: ReturnType<typeof gradeMoves>) => Object.fromEntries([...m].map(([k, v]) => [k, v.grade]));

test("moves are graded by what they lose against the best", () => {
  const g = gradeMoves([cp("a", 30), cp("b", 20), cp("c", 0), cp("d", -50), cp("e", -100), cp("f", -400)], [], true);
  assert.deepEqual(grades(g), { a: "great", b: "great", c: "good", d: "inaccuracy", e: "mistake", f: "blunder" });
  assert.deepEqual([...g].filter(([, v]) => v.best).map(([k]) => k), ["a"]);
});

test("for Black the lowest evaluation is the best", () => {
  assert.deepEqual(grades(gradeMoves([cp("a", 300), cp("b", -30)], [], false)), { a: "blunder", b: "great" });
});

test("in a lost position the least bad move is still green", () => {
  assert.deepEqual(grades(gradeMoves([cp("a", -500), mate("b", -2)], [], true)), { a: "great", b: "mistake" });
});

test("mating moves have a grade of their own, for either side", () => {
  assert.equal(gradeMoves([mate("a", 2), cp("b", 0)], [], true).get("a")?.grade, "mate");
  assert.equal(gradeMoves([mate("a", -2), cp("b", 0)], [], false).get("a")?.grade, "mate");
  assert.notEqual(gradeMoves([mate("a", -2), cp("b", 0)], [], true).get("a")?.grade, "mate");
});

test("the running engine's lines win over the scan", () => {
  // The scan likes b best; the engine, deeper, says it loses a piece.
  const g = gradeMoves([cp("a", 0), cp("b", 90)], [cp("a", 10), cp("b", -300)], true);
  assert.deepEqual(grades(g), { a: "great", b: "blunder" });
  assert.equal(g.get("a")?.best, true);
});

test("a move the engine leaves out is never better than its last line", () => {
  const g = gradeMoves([cp("a", 0), cp("b", 250), mate("c", 3)], [cp("a", 0), cp("d", -60)], true);
  assert.deepEqual(grades(g), { a: "great", d: "inaccuracy", b: "inaccuracy", c: "inaccuracy" });
  assert.equal(g.get("a")?.best, true);
});

test("a move in two of the engine's lines counts as the first says", () => {
  const g = gradeMoves([], [cp("a", 50), cp("a", -300), cp("b", 40)], true);
  assert.deepEqual(grades(g), { a: "great", b: "great" });
});

test("one move is the best, also among equals", () => {
  const bests = (g: ReturnType<typeof gradeMoves>) => [...g].filter(([, v]) => v.best).map(([k]) => k);
  // A drawn ending: every move is green, one is marked.
  assert.deepEqual(bests(gradeMoves([cp("a", 0), cp("b", 0), cp("c", 0)], [], true)), ["a"]);
  // Scanned moves brought down to the engine's line aren't the best too.
  assert.deepEqual(bests(gradeMoves([cp("a", 50), cp("b", 90), cp("c", 0)], [cp("c", 0)], true)), ["c"]);
  // The quickest mate, and the longest way to be mated.
  assert.deepEqual(bests(gradeMoves([mate("a", 5), mate("b", 2), cp("c", 900)], [], true)), ["b"]);
  assert.deepEqual(bests(gradeMoves([mate("a", 2), mate("b", 6)], [], false)), ["b"]);
});

test("nothing scored, nothing graded", () => {
  assert.equal(gradeMoves([], [], true).size, 0);
});

test("only the piece's squares that are scored get a class", () => {
  const g = gradeMoves([cp("g1f3", 30), cp("g1h3", -400), cp("e2e4", 30)], [], true);
  assert.deepEqual(
    [...squareClasses(g, "g1", ["f3", "h3", "e2"], false)],
    [["f3", "assist assist-great assist-best"], ["h3", "assist assist-blunder"]],
  );
});

test("a promotion counts as its best piece", () => {
  const g = gradeMoves([cp("a7a8n", -300), cp("a7a8q", 900), cp("a7a8r", 400)], [], true);
  assert.equal(squareClasses(g, "a7", ["a8"], false).get("a8"), "assist assist-great assist-best");
});

test("castling colours the rook's square too, for a king only", () => {
  const g = gradeMoves([cp("e1g1", 30)], [], true);
  assert.deepEqual([...squareClasses(g, "e1", ["g1", "h1"], true).keys()], ["g1", "h1"]);
  assert.deepEqual([...squareClasses(g, "e1", ["g1", "h1"], false).keys()], ["g1"]);
});

test("a scan of the same position keeps the deeper scores until it has better", () => {
  const old = [
    { uci: "e2e4", depth: 12, n: 1 },
    { uci: "e2e3", depth: 12, n: 1 },
  ];
  assert.deepEqual(deepest(old, [{ uci: "e2e4", depth: 1, n: 2 }]), old);
  assert.deepEqual(deepest(old, [{ uci: "e2e4", depth: 12, n: 2 }]), [{ uci: "e2e4", depth: 12, n: 2 }, old[1]]);
  assert.deepEqual(deepest([], old), old);
});
