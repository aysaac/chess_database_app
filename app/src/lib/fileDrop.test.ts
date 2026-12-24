// Unit tests for files dropped on a window (IO-09): `npm test` in app/.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { DroppedFileDto } from "./bindings/DroppedFileDto.ts";
import { dropLabel, filePaths, importSummary, newDbName, planDrop } from "./fileDrop.ts";

const file = (name: string, kind: DroppedFileDto["kind"]): DroppedFileDto => ({
  path: `/x/${name}`,
  name,
  kind,
  problem: kind === "unsupported" ? "No." : null,
});

test("dropped files are sorted by what to do with them, in order", () => {
  const plan = planDrop([
    file("b.pgn", "pgn"),
    file("x.pdf", "unsupported"),
    file("D.chessdb", "database"),
    file("a.cbh", "cbh"),
  ]);
  assert.deepEqual(plan.imports.map((f) => f.name), ["b.pgn", "a.cbh"]);
  assert.deepEqual(plan.databases.map((f) => f.name), ["D.chessdb"]);
  assert.deepEqual(plan.problems.map((f) => f.name), ["x.pdf"]);
});

test("only file paths count as files", () => {
  const paths = ["/a/b.pgn", "C:\\Games\\b.pgn", "\\\\server\\b.pgn", "/a/odd: name.pgn"];
  assert.deepEqual(filePaths([...paths, "https://lichess.org/x", "data:image/png;base64,x", ""]), paths);
});

test("the overlay says what a drop does", () => {
  const label = (...files: DroppedFileDto[]) => dropLabel(planDrop(files));
  assert.deepEqual(label(file("a.pgn", "pgn")), { title: "Drop to import", detail: "a.pgn" });
  assert.deepEqual(label(file("a.pgn", "pgn"), file("x", "unsupported")), { title: "Drop to import", detail: "2 files" });
  assert.deepEqual(label(file("D.chessdb", "database")), { title: "Drop to open", detail: "D.chessdb" });
  assert.equal(label(file("x", "unsupported")).title, "Can't open this file");
});

test("a new database is named after the first file", () => {
  assert.equal(newDbName([{ name: "Mega 2019.v2.cbh" }, { name: "b.pgn" }]), "Mega 2019.v2");
  assert.equal(newDbName([{ name: "games" }]), "games");
  assert.equal(newDbName([{ name: ".pgn" }]), ".pgn");
});

test("the summary of several files", () => {
  const base = { total: 3, done: 3, games: 1200, warnings: 0, failed: [], stopped: false };
  assert.deepEqual(importSummary(base), { text: "Imported 1,200 games from 3 files", error: false });
  assert.deepEqual(
    importSummary({ ...base, done: 2, games: 1, warnings: 1, failed: [{ name: "b.cbh", error: "no b.cbg" }] }),
    { text: "Imported 1 game from 2 of 3 files (1 warning). Couldn't import b.cbh: no b.cbg", error: true },
  );
  assert.match(importSummary({ ...base, done: 1, stopped: true }).text, /1 of 3 files\. Stopped before the end$/);
});
