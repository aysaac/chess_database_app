import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { MEDALS, medalInfos, medalMarks } from "./medals.ts";

test("the medals are the database's, in its order and with its names", () => {
  const rust = readFileSync(new URL("../../../crates/chess-db/src/medals.rs", import.meta.url), "utf8");
  const names = [...rust.matchAll(/Medal::(\w+) => "([^"]+)"/g)].map(([, id, name]) => [
    id[0].toLowerCase() + id.slice(1),
    name,
  ]);
  assert.deepEqual(MEDALS.map((m) => [m.id, m.name]), names);
  assert.equal(new Set(MEDALS.map((m) => m.short)).size, 16);
});

test("marks past the last that fits are counted", () => {
  assert.deepEqual(medalInfos(["endgame", "bestGame"]).map((m) => m.short), ["Be", "En"]);
  assert.equal(medalMarks([]).shown.length, 0);
  const three = medalMarks(["endgame", "bestGame", "novelty"]);
  assert.deepEqual([three.shown.length, three.more], [3, 0]);
  const four = medalMarks(["endgame", "bestGame", "novelty", "tactics"]);
  assert.deepEqual([four.shown.map((m) => m.short), four.more], [["Be", "No"], 2]);
});
