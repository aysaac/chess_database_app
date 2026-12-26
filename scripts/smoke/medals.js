// Smoke-test driver for GAME-11, medals on games: given from the list's
// menu to several games at once and taken again, the Medals column (there
// only while a game has one), the open game's marks and its Medals button,
// each following a change made in the other, the search dialog's Medals
// criterion, and the medals after an edit, a compaction, a copy to another
// database and through a PGN file.
//
// The main window is the library (DB-07): there the driver only opens an
// editor window, which runs the same script and does the checks.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.cross) await wait(100);
  const { db, game, jobs, api, invoke } = window.__chessdb;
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
  const until = async (cond, what, tries = 100) => {
    for (let i = 0; i < tries && !cond(); i++) await wait(50);
    expect(cond(), what);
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

  const list = () => document.querySelector('section[aria-label="Games"]');
  const rows = () => [...list().querySelectorAll(".viewport .row")];
  const marks = (row) => [...row.querySelectorAll(".medal")].map((m) => m.textContent).join(" ");
  const column = () => list().querySelector('[data-column="medals"]');
  const button = (root, text) => [...root.querySelectorAll("button")].find((b) => b.textContent.trim().startsWith(text));
  const picker = () => document.querySelector(".picker");
  const item = (name) => [...picker().querySelectorAll("button")].find((b) => b.textContent.includes(name));
  const press = (row, extra = {}) => {
    const r = row.getBoundingClientRect();
    const at = { bubbles: true, button: 0, pointerId: 1, clientX: r.left + 90, clientY: r.top + 8, ...extra };
    row.dispatchEvent(new PointerEvent("pointerdown", { ...at, buttons: 1 }));
    window.dispatchEvent(new PointerEvent("pointerup", at));
  };
  /** Opens the list's menu on a row and clicks one of its items. */
  const choose = async (row, text) => {
    const r = row.getBoundingClientRect();
    row.dispatchEvent(
      new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + 120, clientY: r.top + 10 }),
    );
    await until(() => document.querySelector(".menu[role='menu']"), "the list's menu");
    button(document.querySelector(".menu[role='menu']"), text).click();
    await until(() => !document.querySelector(".menu[role='menu']"), "the menu closed");
  };
  const openPicker = async (row) => {
    await choose(row, "Medals");
    await until(picker, "the medal picker");
  };
  const closePicker = async () => {
    picker().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    await until(() => !picker(), "the picker closed");
  };
  const medalsOf = async (handle = db.info.handle) =>
    (await api.listGames(handle, { key: "id", descending: false }, 0, 100)).rows.map((r) => r.medals.join("+"));
  const same = (a, b, what) => expect(JSON.stringify(a) === JSON.stringify(b), `${what}, got ${JSON.stringify(a)}`);

  try {
    await log("start");
    await db.createAt(OUT + "/Medals.chessdb");
    for (const f of ["variations.pgn", "setup.pgn", "lichess.pgn"]) await db.importFrom(ROOT + "/testdata/pgn/" + f);
    await until(() => rows().length === 6, "six rows");
    // The index job refreshes the list: its rows are blank for a moment.
    await until(() => db.info.index.upToDate && !jobs.running.length, "the position index");
    await wait(500);
    await until(() => rows().every((r) => r.querySelectorAll(".cell").length > 3), "the rows filled in");
    expect(!column() && db.info.medals === 0, "no Medals column while no game has one");

    // Two games at once, from the list's menu.
    press(rows()[1]);
    press(rows()[3], { ctrlKey: true });
    await openPicker(rows()[3]);
    expect(picker().textContent.includes("Medals of 2 games"), "the picker says what it acts on");
    expect(picker().querySelectorAll("[role='menuitemcheckbox']").length === 16, "sixteen medals");
    item("Best game").click();
    await until(() => item("Best game").getAttribute("aria-checked") === "true", "Best game ticked");
    await until(() => marks(rows()[1]) === "Be" && marks(rows()[3]) === "Be", "both rows marked");
    expect(!!column(), "the Medals column");
    item("Tactical blunder").click();
    await until(() => marks(rows()[3]) === "Be T?", "a second medal, the picker still open");
    await shot("01-picker");
    item("Best game").click();
    await until(() => marks(rows()[1]) === "T?", "Best game taken again");
    await closePicker();
    same(await medalsOf(), ["", "tacticalBlunder", "", "tacticalBlunder", "", ""], "the two games' medal");
    expect(list().querySelectorAll(".row.selected").length === 2, "the selection kept");

    // The open game: its marks, its button, both ways.
    press(rows()[1]);
    await choose(rows()[1], "Open game");
    await until(() => game.view?.source?.game === 1, "the game opened from the menu");
    const header = () => document.querySelector("header:has(h1)");
    await until(() => header()?.querySelector(".medal")?.textContent === "Tactical blunder", "the medal by name");
    button(header(), "Medals").click();
    await until(picker, "the open game's picker");
    for (const name of ["Novelty", "Sacrifice", "Endgame"]) {
      item(name).click();
      await until(() => item(name).getAttribute("aria-checked") === "true", name + " ticked");
    }
    await shot("02-open-game");
    const r = picker().getBoundingClientRect();
    expect(r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight, "the picker on screen");
    button(header(), "Medals").dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    button(header(), "Medals").click();
    await until(() => !picker(), "its button closes it");
    await until(() => marks(rows()[1]) === "No Sa" && rows()[1].querySelector(".more")?.textContent === "+2", "four medals in the row");
    expect(!game.view.dirty, "no unsaved change");
    await openPicker(rows()[1]);
    item("Sacrifice").click();
    await until(() => header().querySelectorAll(".medal").length === 3, "the header follows the list");
    await closePicker();

    // The search dialog.
    button(list().querySelector(".bar"), "Search…").click();
    await until(() => document.querySelector("details.medals"), "the Medals criterion");
    const criterion = document.querySelector("details.medals");
    expect(!criterion.open, "folded at first");
    criterion.querySelector("summary").click();
    await until(() => criterion.open, "it unfolded");
    [...criterion.querySelectorAll("label")].find((l) => l.textContent.trim() === "Novelty").querySelector("input").click();
    await wait(100);
    expect(criterion.querySelector("summary").textContent.includes("any of 1"), "the choice in its title");
    expect(criterion.open, "it still open after a choice");
    await shot("03-search");
    button(document.querySelector('[role="dialog"]'), "Search").click();
    await until(() => db.info.filter?.count === 1, "one game with a novelty");
    expect(db.info.filter.description === "Medal: Novelty", "its description, got " + db.info.filter.description);
    await until(() => rows().length === 1 && marks(rows()[0]).startsWith("No"), "the game listed");
    await db.search({ medals: ["tacticalBlunder", "bestGame"] });
    expect(db.info.filter?.count === 2, "two games with any of two medals");
    await db.clearFilter();

    // An edit saved, a compaction that renumbers, a copy, a PGN file.
    await game.setHeaders({ ...game.view.headers, event: "Edited" });
    await game.save();
    press(rows()[0]);
    await choose(rows()[0], "Mark game as deleted");
    await until(() => db.info.deleted === 1, "the game deleted from the menu");
    await db.compact();
    const now = ["novelty+endgame+tacticalBlunder", "", "tacticalBlunder", "", ""];
    same(await medalsOf(), now, "the medals after an edit and a compaction");
    await until(() => header().querySelectorAll(".medal").length === 3, "the open game's still");
    await db.copyRows([[0, 5]], OUT + "/Copy.chessdb", "copy", true);
    const pgn = OUT + "/medals.pgn";
    await jobs.waitFor(await api.exportPgn(db.info.handle, pgn));
    await db.openAt(OUT + "/Copy.chessdb");
    same(await medalsOf(), now, "the copies' medals");
    await db.createAt(OUT + "/Back.chessdb");
    await db.importFrom(pgn);
    same(await medalsOf(), now, "the medals from the PGN file");
    await until(() => rows().length === 5 && !!column(), "their column");

    // The last medals removed: the column goes.
    press(rows()[0]);
    press(rows()[4], { shiftKey: true });
    await openPicker(rows()[0]);
    item("Remove all medals").click();
    await until(() => db.info.medals === 0 && !column(), "no medal and no column left");
    await closePicker();
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
