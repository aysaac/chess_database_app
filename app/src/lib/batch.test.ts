import assert from "node:assert/strict";
import { test } from "node:test";
import { batchEstimate } from "./batch.ts";

test("the time a batch analysis takes, roughly", () => {
  assert.equal(batchEstimate(1, 100), "less than a minute");
  assert.equal(batchEstimate(1, 1000), "about 1 minute");
  assert.equal(batchEstimate(100, 300), "about 40 minutes");
  assert.equal(batchEstimate(1000, 300), "about 7 hours");
  assert.equal(batchEstimate(1_000_000, 1000), "about 926 days");
});

test("no estimate for a depth or without games", () => {
  assert.equal(batchEstimate(100, null), null);
  assert.equal(batchEstimate(0, 300), null);
});
