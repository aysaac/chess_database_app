// Smoke-test driver for the online tablebase panel (NET-07), against the
// stand-in server (crates/chess-net/examples/tablebase_standin.rs), which the
// app is pointed at with CHESSDB_TABLEBASE_URL (see scripts/smoke/README.md):
// (started with `--delay 800`, so answers are slow and stale ones are visible)
// the Tablebase tab added from the ribbon, nothing asked while it's hidden, a
// won position (result, DTZ/DTM, each move's result for the mover), a click
// playing a move, a drawn position, a position with too many pieces (no
// request), a position the stand-in doesn't know (the error said in the panel),
// stale answers dropped when the board moves on, and the answers cached.
// Runs in an editor window, which the library opens.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { db, game, api, invoke, panels, tablebase, notices, training } = window.__chessdb;
  game.confirmDiscard = async () => true;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const shot = async (name) => {
    await wait(800);
    await log("shot:" + name);
    await wait(1500);
  };
  const expect = (ok, what) => {
    if (!ok) throw new Error("expected " + what);
  };
  const until = async (cond, what, ms = 5000) => {
    const end = performance.now() + ms;
    while (!cond() && performance.now() < end) await wait(50);
    // `what` may be a function, for a message about the state when the wait ended.
    expect(cond(), typeof what === "function" ? what() : what);
  };
  window.addEventListener("error", (e) => log("window error: " + e.message));
  window.addEventListener("unhandledrejection", (e) =>
    log("unhandled rejection: " + (e.reason?.message ?? JSON.stringify(e.reason))),
  );

  if (document.querySelector(".home")) {
    await log("library window: opening an editor window for the checks");
    await api.openEditorWindow(null);
    return;
  }

  const KRK = "8/8/8/8/8/k7/8/K1R5 w - - 0 1";
  const KPK = "8/8/8/4k3/8/8/4P3/4K3 w - - 0 1";
  const LOSS = "8/8/8/8/8/k7/8/K1R5 b - - 0 1";
  const CURSED = "8/8/8/8/1p2P3/4P3/1k6/3K4 w - - 0 1";
  const MATING = "k7/8/1K6/8/8/8/8/7R w - - 0 1";
  const MATED = "k6R/8/1K6/8/8/8/8/8 b - - 0 1";
  const ROUNDED = "6N1/5KR1/2n5/8/8/8/2n5/1k6 w - - 0 1";
  const panel = () => document.querySelector("#panel-tablebase");
  const text = () => panel().textContent.replace(/\s+/g, " ");
  const rows = () =>
    [...panel().querySelectorAll("tbody tr")]
      .map((r) => [...r.querySelectorAll("td")].map((c) => c.textContent.trim()).join(" "))
      .join(" | ");

  let lookups = 0;
  const lookup = api.tablebaseLookup;
  api.tablebaseLookup = (...args) => {
    lookups++;
    return lookup(...args);
  };

  try {
    await log("start");
    // The app starts a game of its own when it opens: wait for it, or it can land after ours.
    await until(() => game.view, "the app's first game");
    await game.newGame(KRK);
    await wait(300);
    expect(!panels.groupOf("tablebase"), "no Tablebase tab until it's asked for");
    expect(lookups === 0, "no lookup while the tab isn't there");

    // The ribbon's button adds the tab and shows it.
    const button = () => document.querySelector(".ribbon > .groups [aria-label='Tablebase']");
    expect(button(), "a Tablebase button in the ribbon");
    button().click();
    await until(() => panels.isShowing("tablebase"), "the Tablebase tab showing");
    const t00 = performance.now();
    await until(() => text().includes("Win for White"), () => "a win for White, got " + text() + " (lookups " + lookups + ", showing " + panels.isShowing("tablebase") + ", " + JSON.stringify(tablebase.current) + ")");
    expect(performance.now() - t00 >= 700, "the first answer took the stand-in's 800 ms: start it with --delay 800");
    expect(lookups === 1, "one lookup, got " + lookups);
    expect(text().includes("DTZ 15") && text().includes("DTM 15"), "DTZ and DTM, got " + text());
    expect(rows().startsWith("♖b1 Win 14 14 | "), "Rb1 first, a win for the mover, got " + rows());
    expect(panel().querySelectorAll("tbody tr").length === 14, "14 moves");
    await shot("t01-win");

    // A click plays the move.
    panel().querySelector("button.move").click();
    await until(() => game.view.cursorPath.length === 1, "a click plays Rb1");
    // Black to move: a loss for Black, as the stand-in doesn't know the
    // position after Rb1 (a refusal, said in the panel; a refused position isn't worth trying again).
    await until(() => panel().querySelector("[role='alert']"), () => "the refusal said, got " + text());
    expect(!panel().querySelector("[role='alert'] button"), "no Try again for a position the server refuses");
    await shot("t02-error");

    // A position seen before comes from the app's cache: no slow request.
    await game.newGame(KPK);
    await until(() => text().includes("Draw for White"), () => "a draw, got " + text(), 8000);
    expect(rows().includes("e3 Draw"), "the draw's moves, got " + rows());
    await shot("t03-draw");
    const t0 = performance.now();
    await game.newGame(KRK);
    await until(() => text().includes("Win for White"), () => "the win again, got " + text());
    const took = performance.now() - t0;
    expect(took < 700, "the cached win needs no server round trip (800 ms), took " + Math.round(took));

    // Too many pieces: the tab says so, and nothing is asked.
    const asked = lookups;
    await game.newGame();
    await until(() => text().includes("up to 7 pieces") && text().includes("this one has 32"), () => "too many pieces, got " + text());
    expect(lookups === asked + 1, "the panel asks the app, which asks no one");
    await shot("t04-too-many");

    // Stale answers. The board shows A's answer, steps to B (its slow answer
    // is on its way) and back to A: B's answer must not replace A's.
    await game.newGame(LOSS);
    await until(() => text().includes("Loss for Black"), () => "A's answer, got " + text(), 8000);
    await game.newGame(CURSED);
    await wait(500);
    await game.newGame(LOSS);
    await wait(3000);
    expect(text().includes("Loss for Black"), "A's answer stays after B's arrived, got " + text());
    expect(tablebase.current?.fen === game.view.fen, "the answer is for the board's position");
    // Two quick moves: the panel shows the last one's position.
    await game.newGame(KRK);
    await game.newGame(KPK);
    await until(() => text().includes("Draw for White"), () => "the newest position's answer, got " + text());
    await wait(500);
    expect(!text().includes("Win for"), "no answer for an old position");

    // A cursed win, and the distances: a mate, a mated position, a rounded DTZ.
    await game.newGame(CURSED);
    await until(() => text().includes("Cursed win for White"), () => "a cursed win, got " + text(), 8000);
    await game.newGame(MATING);
    await until(() => text().includes("Win for White"), () => "the mating position, got " + text(), 8000);
    expect(rows().includes("Mate"), "the mating move says Mate, got " + rows());
    await game.newGame(MATED);
    await until(() => text().includes("Checkmate"), () => "a mated position, got " + text(), 8000);
    expect(!text().includes("DTZ") && !text().includes("DTM"), "no distances once mated, got " + text());
    await game.newGame(ROUNDED);
    await until(() => text().includes("DTZ ≈484"), () => "a rounded DTZ, got " + text(), 8000);
    await shot("t06-rounded");

    // A failure that is worth another try (the server's 500, once): Try again
    // asks again; a 429 says when to try again (the stand-in says 1 second).
    await game.newGame("8/8/8/8/8/k7/8/K7 b - - 0 1");
    await until(() => panel().querySelector("[role='alert']"), () => "a failure said, got " + text(), 8000);
    expect(text().includes("HTTP 500"), "the server's error said, got " + text());
    const retry = panel().querySelector("[role='alert'] button");
    expect(retry?.textContent === "Try again", "a Try again button for a server error");
    retry.click();
    await until(() => text().includes("Insufficient material"), () => "the answer after Try again, got " + text(), 8000);
    await game.newGame("8/8/8/8/8/1k6/8/K7 w - - 0 1");
    await until(() => text().includes("too many requests"), () => "the 429 said, got " + text(), 8000);
    await wait(1500);
    panel().querySelector("[role='alert'] button").click();
    await until(() => text().includes("Insufficient material"), () => "the answer once the wait is over, got " + text(), 8000);

    // Replay training (TRN-03) covers the tab, and nothing is asked meanwhile.
    await db.createAt(OUT + "/training.chessdb");
    await db.importFrom(ROOT + "/testdata/pgn/training.pgn");
    const askedBefore = lookups;
    // Training runs while its own tab shows, so the Tablebase tab goes to a side of its own to stay in view.
    panels.move("tablebase", { kind: "side", side: "left", slot: 0 });
    panels.show("training");
    await until(() => panels.isShowing("tablebase") && panels.isShowing("training"), "both tabs showing");
    await game.open(db.info.handle, 0, 0);
    await until(() => training.active, "training started", 15000);
    await until(() => text().includes("Hidden while you guess the moves"), () => "the tab covered, got " + text());
    await wait(600);
    expect(lookups === askedBefore, "no lookup while the tab is covered, got " + (lookups - askedBefore));
    await shot("t07-covered");

    // The tab survives light mode.
    document.documentElement.dataset.theme = "light";
    await shot("t05-light");
    void notices;
    void ROOT;
    void OUT;
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
