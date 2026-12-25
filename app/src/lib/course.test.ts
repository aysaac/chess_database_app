import assert from "node:assert/strict";
import { test } from "node:test";
import { isCoursePath } from "./course.ts";

test("a course's folder is told from a database's", () => {
  assert.ok(isCoursePath("/home/a/Chess courses/The Alapin.chesscourse"));
  assert.ok(isCoursePath("C:\\Users\\a\\The Alapin.chesscourse\\"));
  assert.ok(!isCoursePath("/home/a/Chess courses/The Alapin.chesscourse/Analysis.chessdb"));
  assert.ok(!isCoursePath("/home/a/My games.chessdb"));
});
