import assert from "node:assert/strict";
import { test } from "node:test";
import type { CloudDbDto } from "./bindings/CloudDbDto";
import { cloudTotal, startsPicked } from "./chessbase.ts";

const cloud = (id: string, name: string, games: number, here: string | null = null): CloudDbDto => ({
  id,
  name,
  games,
  here,
  sharedBy: null,
});

test("the picker starts with what isn't here, without ChessBase's clipboard", () => {
  const list = [cloud("1", "Openings", 34), cloud("2", "cloudclip", 10), cloud("3", "Mine", 5, "/x")];
  const picked = list.filter(startsPicked).map((d) => d.id);
  assert.deepEqual(picked, ["1"]);
  assert.equal(cloudTotal(list, picked), 34);
  assert.equal(cloudTotal(list, ["1", "2"]), 44);
});
