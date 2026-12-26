import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { MARKS, changeMarks, markColor } from "./marks.ts";

test("the marks are the database's, in its order and with its names", () => {
  const rust = readFileSync(new URL("../../../crates/chess-db/src/marks.rs", import.meta.url), "utf8");
  const names = [...rust.matchAll(/Mark::(\w+) => "([^"]+)"/g)].map(([, id, name]) => [
    id[0].toLowerCase() + id.slice(1),
    name,
  ]);
  assert.deepEqual(MARKS.map((m) => [m.id, m.name]), names);
  assert.ok(MARKS.every((m) => !!m.color !== !!m.icon));
});

test("every colour has a light and a dark value", () => {
  const css = readFileSync(new URL("../app.css", import.meta.url), "utf8");
  for (const m of MARKS.filter((m) => m.color)) {
    // Light, dark from the OS, dark from the setting.
    assert.equal(css.match(new RegExp(`--mark-${m.id}: #`, "g"))?.length, 3, m.id);
  }
});

test("a game has one colour", () => {
  assert.equal(markColor(["favourite"]), undefined);
  assert.deepEqual(changeMarks(["red", "toDo"], ["blue"], true), ["blue", "toDo"]);
  assert.deepEqual(changeMarks(["red"], ["favourite"], true), ["red", "favourite"]);
  assert.deepEqual(changeMarks(["red"], ["red"], true), ["red"]);
  assert.deepEqual(changeMarks(["red", "toDo"], ["red"], false), ["toDo"]);
  assert.deepEqual(changeMarks(["blue", "toDo"], MARKS.map((m) => m.id), false), []);
});
