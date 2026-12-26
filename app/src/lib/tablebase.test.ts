// Unit tests for the Tablebase panel's lookups (NET-07): `npm test` in app/.
import assert from "node:assert/strict";
import { test } from "node:test";
import { Lookup } from "./tablebase.ts";

type Answer = { fen: string };

/** A lookup whose answers are given by hand, in any order. */
function setup() {
  const pending: { fen: string; resolve: (a: Answer) => void; reject: (e: unknown) => void }[] = [];
  let asking = "";
  const lookup = new Lookup<Answer>(
    () =>
      new Promise((resolve, reject) => {
        pending.push({ fen: asking, resolve, reject });
      }),
    () => {},
    (e) => ({ message: String(e), code: null }),
  );
  const refresh = (fen: string) => {
    asking = fen;
    return lookup.refresh(fen);
  };
  return { lookup, pending, refresh };
}

test("an answer for the position shown is kept", async () => {
  const { lookup, pending, refresh } = setup();
  const done = refresh("A");
  assert.equal(lookup.loading, true);
  pending[0]!.resolve({ fen: "A" });
  await done;
  assert.deepEqual(lookup.data, { fen: "A" });
  assert.equal(lookup.loading, false);
});

test("an older answer that comes late is dropped", async () => {
  const { lookup, pending, refresh } = setup();
  const a = refresh("A");
  const b = refresh("B");
  pending[1]!.resolve({ fen: "B" });
  await b;
  pending[0]!.resolve({ fen: "A" });
  await a;
  assert.deepEqual(lookup.data, { fen: "B" });
});

test("stepping from A to B and back to A shown: B's answer doesn't replace A's", async () => {
  const { lookup, pending, refresh } = setup();
  const first = refresh("A");
  pending[0]!.resolve({ fen: "A" });
  await first;
  const toB = refresh("B");
  // Back on A before B answered: nothing to ask, and B is stale.
  await refresh("A");
  assert.equal(lookup.loading, false);
  pending[1]!.resolve({ fen: "B" });
  await toB;
  assert.deepEqual(lookup.data, { fen: "A" }, "the answer for the board's position stays");
  assert.equal(lookup.loading, false);
});

test("a failure for an older question is dropped too", async () => {
  const { lookup, pending, refresh } = setup();
  const a = refresh("A");
  const b = refresh("B");
  pending[1]!.resolve({ fen: "B" });
  await b;
  pending[0]!.reject("too many requests");
  await a;
  assert.equal(lookup.failed, null);
  assert.deepEqual(lookup.data, { fen: "B" });
});

test("a failure is kept with its position, and cleared before trying again", async () => {
  const { lookup, pending, refresh } = setup();
  const a = refresh("A");
  pending[0]!.reject("offline");
  await a;
  assert.deepEqual(lookup.failed, { fen: "A", message: "offline", code: null });
  assert.equal(lookup.loading, false);
  lookup.clearFailure();
  assert.equal(lookup.failed, null);
});

test("only failures that aren't about the position are worth trying again", () => {
  assert.equal(Lookup.retryable({ fen: "A", message: "", code: "network" }), true);
  assert.equal(Lookup.retryable({ fen: "A", message: "", code: "invalidInput" }), false);
});
