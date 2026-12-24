// Unit tests for the search dialog's Material fields (SRCH-06): `npm test` in app/.
import assert from "node:assert/strict";
import { test } from "node:test";
import { blankMaterial, blankMeans, clamp, type MaterialForm, materialForm, materialQuery, needsPieces, setEnd } from "./material.ts";

const none = { min: 0, max: 0 };
const one = { min: 1, max: 1 };

function form(edit: (f: MaterialForm) => void): MaterialForm {
  const f = blankMaterial();
  edit(f);
  return f;
}

const rookEnding = form((f) => {
  f.white.rooks = { ...one };
  f.white.pawns = { ...one };
  f.black.rooks = { ...one };
});

test("no pieces filled in is no material search", () => {
  assert.equal(materialQuery(blankMaterial()), null);
  assert.equal(materialQuery(form((f) => ((f.atEnd = true), (f.fromMove = 40)))), null);
  assert.equal(needsPieces(blankMaterial()), false);
  assert.equal(needsPieces(form((f) => (f.fromMove = 40))), true);
  assert.equal(needsPieces({ ...rookEnding, atEnd: true }), false);
});

test("blank pieces mean none, or any number", () => {
  const q = materialQuery(rookEnding)!;
  assert.deepEqual(q.white, { queens: none, rooks: one, bishops: none, knights: none, minors: null, pawns: one });
  assert.deepEqual(q.black, { queens: none, rooks: one, bishops: none, knights: none, minors: null, pawns: none });
  const loose = materialQuery({ ...rookEnding, nothingElse: false })!;
  assert.deepEqual(loose.black, { queens: null, rooks: one, bishops: null, knights: null, minors: null, pawns: null });
});

test("bishops and knights together leave open which", () => {
  const q = materialQuery(form((f) => (f.white.minors = { min: 2, max: 2 })))!;
  assert.deepEqual(q.white, {
    queens: none,
    rooks: none,
    bishops: null,
    knights: null,
    minors: { min: 2, max: 2 },
    pawns: none,
  });
  // The blank fields say so.
  const f = form((f) => (f.white.minors = { min: 2, max: 2 }));
  assert.equal(blankMeans(f, "white", "bishops"), "any");
  assert.equal(blankMeans(f, "white", "rooks"), "0");
  assert.equal(blankMeans(f, "black", "bishops"), "0");
  assert.equal(blankMeans({ ...f, nothingElse: false }, "white", "rooks"), "any");
});

test("a query fills the fields it came from", () => {
  const forms = [
    rookEnding,
    { ...rookEnding, nothingElse: false, eitherColor: false, fromMove: 40, minHalfMoves: 6, atEnd: true },
    form((f) => {
      f.white.minors = { min: 2, max: 2 };
      f.white.pawns = { min: 0, max: 8 };
      f.black.rooks = { ...one };
    }),
    form((f) => {
      f.nothingElse = false;
      f.white.queens = { ...none };
      f.black.queens = { ...none };
    }),
  ];
  for (const f of forms) assert.deepEqual(materialForm(materialQuery(f)), f);
  assert.deepEqual(materialForm(null), blankMaterial());
});

test("bare kings come back as the same search", () => {
  const kings = materialQuery(form((f) => ((f.white.pawns = { ...none }), (f.black.pawns = { ...none }))))!;
  assert.deepEqual(materialQuery(materialForm(kings)), kings);
});

test("one number is an exact count, and a range never runs backwards", () => {
  const blank = { min: null, max: null };
  assert.deepEqual(setEnd(blank, "min", 1), { min: 1, max: 1 });
  assert.deepEqual(setEnd(blank, "max", 2), { min: 2, max: 2 });
  assert.deepEqual(setEnd({ min: 1, max: 1 }, "max", 3), { min: 1, max: 3 });
  assert.deepEqual(setEnd({ min: 1, max: 3 }, "min", 4), { min: 4, max: 4 });
  assert.deepEqual(setEnd({ min: 2, max: 3 }, "max", 1), { min: 1, max: 1 });
  assert.deepEqual(setEnd({ min: 2, max: 3 }, "min", null), blank);
});

test("typed numbers are kept in range", () => {
  assert.equal(clamp("3", 0, 8), 3);
  assert.equal(clamp("12", 0, 8), 8);
  assert.equal(clamp("-1", 0, 8), 0);
  assert.equal(clamp("", 0, 8), null);
  assert.equal(clamp("x", 0, 8), null);
});
