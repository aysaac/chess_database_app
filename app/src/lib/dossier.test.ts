import assert from "node:assert/strict";
import { test } from "node:test";
import type { DossierDto } from "./bindings/DossierDto";
import type { DossierScoreDto } from "./bindings/DossierScoreDto";
import { barTitle, barWidths, bestGamesTitle, dossierSummary, hasDossier, opponentsTitle, percent } from "./dossier.ts";

const score = (wins: number, draws: number, losses: number, unfinished = 0): DossierScoreDto => ({
  games: wins + draws + losses + unfinished,
  wins,
  draws,
  losses,
  unfinished,
  score: null,
  avgOpponent: null,
  performance: null,
  ratedGames: 0,
});

const dossier = (over: Partial<DossierDto>): DossierDto => ({
  name: "Tal, Mikhail",
  all: score(1, 0, 0),
  white: score(1, 0, 0),
  black: score(0, 0, 0),
  years: [],
  opponents: [],
  opponentCount: 0,
  bestGames: [],
  winCount: 0,
  elo: null,
  peakElo: null,
  ...over,
});

test("names without a player have no dossier", () => {
  assert.deepEqual(["Tal, Mikhail", "Ян", "?", "", " - ", "BYE", "Byers"].map(hasDossier), [
    true, true, false, false, false, false, true,
  ]);
});

test("the summary", () => {
  assert.equal(dossierSummary(dossier({})), "1 game");
  const year = (y: number | null) => ({ year: y, score: score(1, 0, 0), elo: null });
  const d = dossier({
    all: score(1000, 200, 34),
    years: [year(1991), year(1960), year(null)],
    elo: { elo: 2500, year: 1991 },
    peakElo: { elo: 2705, year: null },
  });
  assert.equal(dossierSummary(d), "1,234 games · 1960–1991 · Elo 2500 (1991) · highest 2705");
  assert.equal(dossierSummary({ ...d, years: [year(1991)], peakElo: d.elo }), "1,234 games · 1991 · Elo 2500 (1991)");
});

test("the bar leaves out games without a result", () => {
  assert.deepEqual(barWidths(score(2, 1, 1, 6)), [50, 25, 25]);
  assert.deepEqual(barWidths(score(0, 0, 0, 1)), [0, 0, 0]);
  assert.equal(barTitle(score(2, 1, 1, 6)), "Won 2, drew 1, lost 1; 6 without a result");
  assert.deepEqual([percent(null), percent(0.625)], ["", "63%"]);
});

test("titles say when a list is cut", () => {
  assert.equal(opponentsTitle(dossier({})), "Opponents");
  assert.equal(opponentsTitle(dossier({ opponentCount: 1500 })), "Opponents met most (0 of 1,500)");
  assert.equal(bestGamesTitle(dossier({ winCount: 7 })), "Best wins, strongest opponents first (0 of 7)");
});
