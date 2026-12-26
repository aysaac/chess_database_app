// Smoke-test driver for opening books (IO-06): building a Polyglot book from
// the database through the ribbon's Build book… dialog, the Book panel tab
// (nothing looked up while it's hidden, the moves with their shares, playing
// one, a position the book doesn't have, castling), a book built again while
// it's open, files that aren't books, one deleted while open, the open book
// kept after a reload, and closing it. Runs in an editor window, which the
// library opens (as collapse.js does).
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { db, game, api, invoke, panels, prefs, book, notices, jobs } = window.__chessdb;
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
    expect(cond(), what);
  };
  window.addEventListener("error", (e) => log("window error: " + e.message));
  window.addEventListener("unhandledrejection", (e) =>
    log("unhandled rejection: " + (e.reason?.message ?? JSON.stringify(e.reason))),
  );

  const PHASE = "smoke-book-phase";
  const phase = sessionStorage.getItem(PHASE) || "start";
  if (document.querySelector(".home")) {
    await log("library window: opening an editor window for the checks");
    await api.openEditorWindow(null);
    return;
  }

  const panel = () => document.querySelector("#panel-book");
  const text = () => panel().textContent.replace(/\s+/g, " ");
  /** The table as "e4 50% 2 | d4 …". */
  const rows = () =>
    [...panel().querySelectorAll("tbody tr")]
      .map((r) => [...r.querySelectorAll("td:not(.bar-col)")].map((c) => c.textContent.trim()).join(" "))
      .join(" | ");
  const shows = (want) => until(() => rows() === want, `the book's moves ${want}, got ${rows()} (${text()})`);
  const ribbon = (label) => document.querySelector(`.ribbon > .groups [aria-label='${label}']`);
  const FILE = OUT + "/my book.bin";

  let lookups = 0;
  const bookMoves = api.bookMoves;
  api.bookMoves = (...args) => {
    lookups++;
    return bookMoves(...args);
  };

  try {
    await log("start, phase=" + phase);
    if (phase === "start") {
      await db.createAt(OUT + "/book.chessdb");
      await db.importFrom(ROOT + "/testdata/pgn/book.pgn");
      expect(db.info.games === 6, "6 games, got " + db.info.games);

      // Hidden: no lookups. Shown without a book: how to get one.
      await game.newGame();
      await wait(300);
      expect(lookups === 0, "no lookup while the tab is hidden");
      panels.show("book");
      await until(() => text().includes("No book open") && text().includes("Build book…"), "the panel without a book");
      await shot("b01-no-book");

      // The dialog. Its file dialog can't open here: `build` stands in for it.
      panels.show("notation");
      const open = [...document.querySelectorAll(".ribbon > .groups button")].find((b) =>
        (b.getAttribute("aria-label") ?? b.textContent).includes("Build book"));
      if (open) open.click();
      else {
        // The Database group is collapsed at this width.
        ribbon("Database").click();
        await wait(200);
        [...document.querySelectorAll(".ribbon > .groups button")].find((b) => b.textContent.includes("Build book")).click();
      }
      await until(() => document.querySelector("[role='dialog'] input[name='minGames']"), "the dialog");
      const dialog = document.querySelector("[role='dialog']");
      const set = (name, value) => {
        const el = dialog.querySelector(`[name='${name}']`);
        el.value = value;
        el.dispatchEvent(new Event(el.tagName === "SELECT" ? "change" : "input", { bubbles: true }));
      };
      const go = dialog.querySelector("button.primary");
      set("minGames", "0");
      await until(() => go.disabled, "no building with a minimum of 0");
      set("minGames", "1");
      set("maxMoves", "10");
      await until(() => !go.disabled, "building with a minimum of 1");
      await shot("b02-dialog");
      const buildDialog = book.buildDialog.bind(book);
      let asked = null;
      book.buildDialog = async (options) => ((asked = options), true);
      go.click();
      await until(() => !document.querySelector("[role='dialog']"), "the dialog closed");
      book.buildDialog = buildDialog;
      expect(JSON.stringify(asked) === '{"maxMoves":10,"minGames":1,"weights":"results","filtered":false}',
        "the dialog's options, got " + JSON.stringify(asked));

      // Built and opened; the hidden tab still looks nothing up.
      expect(await book.build(db.info.handle, FILE, asked), "the book built");
      expect(book.name === "my book.bin", "the book open, got " + book.name);
      await until(() => notices.current?.text.startsWith("Built the book my book.bin: ") &&
        notices.current.text.endsWith(" from 6 games"), "the notice, got " + notices.current?.text);
      await wait(300);
      expect(lookups === 0, "no lookup while the tab is hidden, got " + lookups);

      // 1.e4 won twice and drew once (5), 1.d4 won and drew (3), 1.a3 lost.
      panels.show("book");
      await shows("e4 63% 5 | d4 38% 3");
      await shot("b03-moves");
      panel().querySelector("button.move").click();
      await until(() => game.view.cursorPath.length === 1, "a click plays 1.e4");
      await shows("e5 100% 1");
      // The Italian with castling (the book has it as e1h1).
      for (const m of ["e7e5", "g1f3", "b8c6", "f1c4", "f8c5"]) await game.playUci(m);
      await until(() => rows().startsWith("O-O "), "castling in the book, got " + rows());
      panel().querySelector("button.move").click();
      await until(() => game.view.cursorPath.length === 7, "a click castles");
      await game.playUci("a7a5");
      await until(() => text().includes("no move for this position"), "a position the book doesn't have");
      await shot("b04-out-of-book");

      // Built again over the open one, by games: the panel follows.
      await game.newGame();
      expect(await book.build(db.info.handle, FILE, { ...asked, weights: "games", minGames: 2 }), "built again");
      await shows("e4 60% 3 | d4 40% 2");
      // A minimum no move reaches fails and leaves the book.
      expect(!(await book.build(db.info.handle, FILE, { ...asked, minGames: 99 })), "nothing to build");
      await shows("e4 60% 3 | d4 40% 2");

      // Files that aren't books keep the open one.
      for (const f of ["/testdata/pgn/book.pgn", "/nope.bin"]) expect(!(await book.openAt(ROOT + f)), f + " refused");
      expect(book.name === "my book.bin" && rows() === "e4 60% 3 | d4 40% 2", "the book still open");
      expect(jobs.running.length === 0, "no job left");

      for (let i = 0; i < 60 && (await api.uiPrefs()).values.openingBook !== FILE; i++) await wait(50);
      expect((await api.uiPrefs()).values.layout, "the layout saved");
      sessionStorage.setItem(PHASE, "reloaded");
      location.reload();
      return;
    }

    if (phase === "reloaded") {
      await until(() => prefs.raw("openingBook"), "the book remembered");
      await game.newGame();
      panels.show("book");
      await shows("e4 60% 3 | d4 40% 2");
      // A book that's gone: said in the panel, and it can be closed.
      prefs.set("openingBook", OUT + "/gone.bin");
      await until(() => panel().querySelector("[role='alert']")?.textContent.includes("gone.bin"), "the missing book said");
      await shot("b05-missing-book");
      [...panel().querySelectorAll("button")].find((b) => b.textContent === "Close book").click();
      await until(() => text().includes("No book open"), "no book open");
      sessionStorage.removeItem(PHASE);
      await log("done");
    }
  } catch (e) {
    sessionStorage.removeItem(PHASE);
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
