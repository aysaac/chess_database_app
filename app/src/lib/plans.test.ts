// Unit tests for the Plan Explorer's helpers (OPEN-16): `npm test` in app/.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { PlanDto } from "./bindings/PlanDto.ts";
import {
  arrows,
  filterPlans,
  findPlan,
  planLabel,
  planRows,
  routes,
  score,
  stepLabel,
  steps,
  wholeNumber,
} from "./plans.ts";

let key = 0;
const plan = (route: string, games: number, next: PlanDto[] = []): PlanDto => ({
  key: ++key,
  piece: route[0],
  squares: route.slice(1).split("-"),
  stats: { games, whiteWins: 0, draws: 0, blackWins: 0 },
  next,
});

test("steps are labelled as moves", () => {
  assert.equal(stepLabel("P", "c2", "c4"), "c2–c4");
  assert.equal(stepLabel("P", "c4", "d5"), "c4×d5");
  assert.equal(stepLabel("N", "b1", "d2"), "b1–d2");
  assert.equal(stepLabel("K", "e1", "g1"), "O-O");
  assert.equal(stepLabel("K", "e8", "c8"), "O-O-O");
  assert.equal(stepLabel("K", "g1", "g1"), "O-O", "a Chess960 king already there");
  assert.equal(stepLabel("K", "e1", "e2"), "e1–e2");
  assert.equal(stepLabel("K", "g1", "h1"), "g1–h1");
  assert.equal(stepLabel("P", "b7", "a8"), "b7×a8");
  assert.equal(stepLabel("P", "a8", "h8"), "a8–h8", "a promoted pawn");
  assert.equal(stepLabel("P", "d1", "b3"), "d1–b3", "Black's too");
  assert.deepEqual(steps(plan("Pc2-c4-d5", 1)), ["c2–c4", "c4×d5"]);
});

test("whole plans", () => {
  assert.equal(planLabel(plan("Nb1-d2-c4", 1)), "Nb1–d2–c4");
  assert.equal(planLabel(plan("Pc2-c4-d5", 1)), "c2–c4×d5");
  assert.equal(planLabel(plan("Ke1-g1", 1)), "O-O");
  assert.equal(planLabel(plan("Ke1-g1-h1", 1)), "O-O, Kg1–h1");
  assert.equal(planLabel(plan("Ke1-e2-d2", 1)), "Ke1–e2–d2");
});

test("the score is the side's own", () => {
  const stats = { games: 5, whiteWins: 2, draws: 1, blackWins: 1 };
  assert.equal(score(stats, true), 0.625);
  assert.equal(score(stats, false), 0.375);
  assert.equal(score({ games: 2, whiteWins: 0, draws: 0, blackWins: 0 }, true), null);
});

test("the threshold is a share of the most played plan", () => {
  const plans = [
    plan("Pc2-c4", 100, [plan("Pc2-c4-d5", 10), plan("Pc2-c4-b5", 9)]),
    plan("Pd2-d4", 20, [plan("Pd2-d4-c5", 4)]),
    plan("Ph2-h3", 9),
  ];
  const shown = filterPlans(plans, 10);
  assert.deepEqual(shown.map(planLabel), ["c2–c4", "d2–d4"]);
  assert.deepEqual(shown[0].next.map(planLabel), ["c2–c4×d5"]);
  assert.equal(shown[1].next.length, 0);
  assert.equal(filterPlans(plans, 1).length, 3);
  assert.equal(filterPlans(plans, 100).length, 1);
  assert.deepEqual(filterPlans([], 10), []);
});

test("rows follow what's open, routes are the ends", () => {
  const deep = plan("Nb1-d2-c4", 30, [plan("Nb1-d2-c4-e5", 12), plan("Nb1-d2-c4-e3", 25)]);
  const plans = [plan("Pc2-c4", 100), plan("Nb1-d2", 50, [deep]), plan("Pd2-d4", 40, [plan("Pd2-d4-c5", 20)])];
  const names = (open: number[]) => planRows(plans, (k) => open.includes(k)).map((r) => `${r.level} ${planLabel(r.plan)}`);
  assert.deepEqual(names([]), ["1 c2–c4", "1 Nb1–d2", "1 d2–d4"]);
  assert.deepEqual(names([plans[1].key]), ["1 c2–c4", "1 Nb1–d2", "2 Nb1–d2–c4", "1 d2–d4"]);
  assert.equal(planRows(plans, () => true)[0].open, false, "nothing goes on from it");
  assert.equal(planRows(plans, () => true)[2].parent, plans[1].key);
  assert.deepEqual(routes(plans).map(planLabel), ["Nb1–d2–c4–e3", "d2–d4×c5", "Nb1–d2–c4–e5"]);
  assert.equal(findPlan(plans, deep.key), deep);
  assert.equal(findPlan(plans, -1), null);
  assert.deepEqual(arrows(deep), [["b1", "d2"], ["d2", "c4"]]);
});

test("numbers typed in are kept in range", () => {
  assert.equal(wholeNumber("15", 40), 15);
  assert.equal(wholeNumber(0, 40), 1);
  assert.equal(wholeNumber("400", 40), 40);
  assert.equal(wholeNumber(7.6, 40), 8);
  assert.equal(wholeNumber("", 40), null);
  assert.equal(wholeNumber("x", 40), null);
  assert.equal(wholeNumber(undefined, 40), null);
});
