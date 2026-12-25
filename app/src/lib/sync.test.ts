import assert from "node:assert/strict";
import { test } from "node:test";
import type { SyncSourceDto } from "./bindings/SyncSourceDto";
import { day, askBeforeSending, describeSource, describeUnsent, endOfDay, hostOf, lastUpdate, nameFor, syncButton } from "./sync.ts";

const player: SyncSourceDto = {
  kind: "player",
  site: "chessCom",
  username: "hikaru",
  speeds: ["blitz", "correspondence"],
  ratedOnly: true,
  color: null,
  since: null,
  until: null,
  latest: null,
  reached: null,
};

test("sources are described in a few words", () => {
  assert.equal(describeSource(player), "hikaru's Chess.com games (blitz, daily, rated)");
  assert.equal(
    describeSource({ ...player, site: "lichess", speeds: [], ratedOnly: false }),
    "hikaru's Lichess games",
  );
  assert.equal(
    describeSource({ kind: "study", study: "abc", chapter: null, name: "Openings", lastModified: null }),
    "Lichess study: Openings",
  );
  const server: SyncSourceDto = {
    kind: "server",
    url: "https://chess.example.com",
    username: "me",
    database: "d1",
    name: "My games",
    next: null,
    epoch: null,
    seq: null,
  };
  assert.equal(describeSource(server), "My games on chess.example.com");
  assert.equal(nameFor(server), "My games");
  assert.equal(describeUnsent({ new: 1, edited: 0 }), "Not in ChessBase yet: 1 new game.");
  assert.equal(describeUnsent({ new: 1200, edited: 3 }), "Not in ChessBase yet: 1,200 new games and 3 edited here.");
  assert.equal(describeUnsent({ new: null, edited: 0 }), "ChessBase has the games as they are here.");
  const cloud: SyncSourceDto = { kind: "chessBase", user: "me", database: "7", name: "Openings" };
  assert.equal(describeSource(cloud), "Openings in ChessBase's cloud");
  assert.equal(nameFor(cloud), "Openings");
  assert.equal(nameFor(player), "hikaru (Chess.com)");
  assert.equal(hostOf("http://192.168.1.2:8080"), "192.168.1.2:8080");
});

test("filters are part of the description", () => {
  const first = new Date(2025, 0, 31).getTime();
  const last = endOfDay("2025-12-31");
  assert.equal(day(first), "2025-01-31");
  assert.equal(day(last), "2025-12-31", "the last millisecond is still that day");
  assert.equal(
    describeSource({ ...player, speeds: [], ratedOnly: false, color: "white", since: first, until: last }),
    "hikaru's Chess.com games — as white, from 2025-01-31 to 2025-12-31",
  );
  assert.equal(
    describeSource({ ...player, speeds: [], ratedOnly: false, until: last }),
    "hikaru's Chess.com games — to 2025-12-31",
  );
  assert.equal(
    describeSource({ ...player, speeds: [], ratedOnly: false, latest: 50 }),
    "hikaru's Chess.com games — latest 50",
  );
});

test("the last update is told in words", () => {
  const now = 10_000_000_000;
  const sync = {
    sources: [],
    auto: true,
    limit: null,
    limitPolicy: "stop" as const,
    lastUpdate: now - 5 * 60000,
    lastResult: "2 new games",
    lastFailed: false,
  };
  assert.equal(lastUpdate(null, now), "Not updated yet");
  assert.equal(lastUpdate({ ...sync, lastUpdate: null }, now), "Not updated yet");
  assert.equal(lastUpdate(sync, now), "Updated 5 min ago: 2 new games");
  assert.equal(lastUpdate({ ...sync, lastUpdate: now - 3 * 3600000, lastResult: null }, now), "Updated 3 h ago");
});

test("the Update button says what it would send and what it can do", () => {
  const sync = (source: SyncSourceDto) => ({
    sources: [source],
    auto: true,
    limit: null,
    limitPolicy: "stop" as const,
    lastUpdate: null,
    lastResult: null,
    lastFailed: false,
  });
  const cloud: SyncSourceDto = { kind: "chessBase", user: "u", database: "1", name: "Mine" };
  const some = { canPush: true, new: 2, edited: 1 };

  const none = syncButton(null, null, { canPush: false, new: 0, edited: 0 }, 0);
  assert.deepEqual([none.canPull, none.canPush, none.label], [false, false, "Update"]);
  const games = syncButton(sync(player), null, { canPush: false, new: 0, edited: 0 }, 0);
  assert.deepEqual([games.canPull, games.canPush], [true, false]);
  assert.equal(games.title, "Bring in what's new. Not updated yet");

  const b = syncButton(sync(cloud), null, some, 0);
  assert.deepEqual([b.label, b.push, b.canPush], ["Update ↑3", "Push only (3)", true]);
  assert.match(b.title, /To send: 2 new games and 1 changed game\./);
  assert.match(b.pushTitle, /ChessBase's changes come in first/);
  // Before the count is there, the sources say.
  assert.equal(syncButton(sync(cloud), null, null, 0).canPush, true);

  assert.equal(syncButton(null, { name: "S", mode: "twoWay" }, null, 0).canPush, true);
  assert.equal(syncButton(null, { name: "S", mode: "follow" }, null, 0).canPush, false);
});

test("many games are only sent after asking", () => {
  assert.equal(askBeforeSending({ canPush: true, new: 200, edited: 0 }), null);
  assert.match(askBeforeSending({ canPush: true, new: 1200, edited: 1 })!, /1,200 new games and 1 changed game/);
  assert.equal(askBeforeSending({ canPush: false, new: 1200, edited: 0 }), null);
});
