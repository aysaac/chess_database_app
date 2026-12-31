// Smoke-test driver for the opening tree a game starts from in the Play zone
// (PLAY-09, Theme blitz) with a reference database (DB-13) and an opening
// book (IO-06); play.js has the named openings. An editor window imports six
// games and builds the book, then the zone reads both.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.training) await wait(100);
  const { api, invoke, play, game, db, prefs, book } = window.__chessdb;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const shot = async (name) => {
    await wait(700);
    await log("shot:" + name);
    await wait(1500);
  };
  const expect = (ok, what) => {
    if (!ok) throw new Error("expected " + what);
  };
  const until = async (cond, what, ms = 10000) => {
    const end = performance.now() + ms;
    while (!cond() && performance.now() < end) await wait(50);
    expect(cond(), what);
  };
  window.addEventListener("error", (e) => log("window error: " + e.message));
  window.addEventListener("unhandledrejection", (e) =>
    log("unhandled rejection: " + (e.reason?.message ?? JSON.stringify(e.reason))),
  );
  const $ = (s) => document.querySelector(s);
  const byText = (t, root = document) =>
    [...root.querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent).trim() === t);
  const click = async (t, root = document) => {
    const b = byText(t, root);
    expect(b && !b.disabled, "a button to click: " + t);
    b.click();
    await wait(200);
  };

  try {
    // ---- The library opens an editor.
    if ($(".home")) {
      await api.openEditorWindow(null);
      return;
    }
    if (!$(".zone")) {
      await db.createAt(OUT + "/games.chessdb");
      await db.importFrom(ROOT + "/testdata/pgn/book.pgn");
      const done = await book.build(db.info.handle, OUT + "/my book.bin", { maxMoves: 10, minGames: 1, weights: "results", filtered: false });
      expect(done, "a book");
      await api.setReferenceDb(OUT + "/games.chessdb");
      await until(() => db.info.index.covered === 6, "the positions indexed");
      await prefs.flush();
      await api.openPlayWindow();
      return;
    }

    const rows = () => [...document.querySelectorAll(".tree tbody tr")].map((r) => [...r.cells].map((c) => c.textContent.trim()).join(" ")).join(" | ");
    const shows = (want) => until(() => rows() === want, `the tree ${want}, got ${rows()}`);
    const source = async (kind) => {
      const s = $(".tree select");
      s.value = kind;
      s.dispatchEvent(new Event("change", { bubbles: true }));
      await wait(300);
    };
    await until(() => play.engine, "the engine", 20000);
    await click("Practice");
    await until(() => $(".tree select")?.options.length === 3, "three trees to choose from");
    await until(() => rows().startsWith("e4 King's Pawn Game"), "the named openings first");
    await source("book");
    await shows("e4 King's Pawn Game 5 63% | d4 Queen's Pawn Game 3 38%");
    await shot("t01-book");
    await source("reference");
    await until(() => /^e4 King's Pawn Game 3 83% \| d4 Queen's Pawn Game 2 75% \| a3 .* 1 0%$/.test(rows()), "the games: " + rows());
    await shot("t02-reference");
    await click("e4", $(".tree"));
    await until(() => play.start?.moves.length === 1 && rows().startsWith("e5 "), "the games after e4");
    // Castling, which the book has as the king taking its rook.
    await play.startAt(null, ["e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "f8c5"]);
    await source("book");
    await until(() => rows().startsWith("O-O "), "castling: " + rows());
    await click("O-O", $(".tree"));
    await until(() => play.start.moves.length === 7 && play.fen.includes("RK1"), "castled");
    await log("zone checked");
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
