// Unit tests for the online trees' choices (OPEN-02): `npm test` in app/.
import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULT_FILTERS, filtersLabel, parseFilters, parseSource, RATINGS, SPEEDS, toggled } from "./explorer.ts";

test("nothing saved, or something else, reads a database: positions go online only when picked", () => {
  assert.equal(parseSource(undefined), "database");
  assert.equal(parseSource("chessbase"), "database");
  assert.equal(parseSource("masters"), "masters");
});

test("saved filters keep what's known", () => {
  assert.deepEqual(parseFilters(undefined), DEFAULT_FILTERS);
  assert.deepEqual(parseFilters("x"), DEFAULT_FILTERS);
  assert.deepEqual(parseFilters({ speeds: ["rapid", "hyper", "bullet"], ratings: [] }), {
    speeds: ["bullet", "rapid"],
    ratings: DEFAULT_FILTERS.ratings,
  });
});

test("the last choice stays", () => {
  assert.deepEqual(toggled(RATINGS, [2000], 1600), [1600, 2000]);
  assert.deepEqual(toggled(RATINGS, [1600, 2000], 1600), [2000]);
  assert.deepEqual(toggled(RATINGS, [2000], 2000), [2000]);
});

test("the filters in a line", () => {
  assert.equal(filtersLabel(DEFAULT_FILTERS), "Blitz, Rapid, Classical · ratings 1600+");
  assert.equal(filtersLabel({ speeds: SPEEDS, ratings: RATINGS }), "All time controls · all ratings");
  assert.equal(filtersLabel({ speeds: ["blitz"], ratings: [0, 2500] }), "Blitz · ratings under 1000, 2500+");
  assert.equal(filtersLabel({ speeds: ["blitz"], ratings: [2500] }), "Blitz · ratings 2500+");
});
