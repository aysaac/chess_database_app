// Smoke-test driver for DB-11, marks on games: a colour and flags given from
// the list's menu, the row's colour and the Marks column (there only while a
// game has a mark), sorting by it with the rows staying put while they're
// marked, the open game's Marks button, the search dialog's Marks criterion
// and that filter back after reopening, and the marks after an edit, a
// compaction and a copy, but not in a PGN file. Then a second window on the
// same database sorts, filters and compacts it: rows selected in the first
// one are refused, not taken for the games on them now.
//
// The main window is the library (DB-07): there the driver only opens an
// editor window, which runs the same script and does the checks. The second
// window runs it too; they take turns through a preference (`turn`).
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.cross) await wait(100);
  const { db, game, jobs, api, invoke, appearance } = window.__chessdb;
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
  const marks = (row) => [...(row?.querySelectorAll(".mark") ?? [])].map((m) => m.dataset.mark).join(" ");
  const number = (row) => Number(row.querySelector(".cell").textContent);
  const column = () => list().querySelector('[data-column="marks"]');
  const button = (root, text) => [...root.querySelectorAll("button")].find((b) => b.textContent.trim().startsWith(text));
  /** The open game's. */
  const header = () => document.querySelector("header:has(h1)");
  const picker = () => document.querySelector(".picker");
  const item = (name) => [...picker().querySelectorAll("button")].find((b) => b.textContent.includes(name));
  const ticked = (name) => item(name).getAttribute("aria-checked") === "true";
  const press = (row, extra = {}) => {
    const r = row.getBoundingClientRect();
    const at = { bubbles: true, button: 0, pointerId: 1, clientX: r.left + 90, clientY: r.top + 8, ...extra };
    row.dispatchEvent(new PointerEvent("pointerdown", { ...at, buttons: 1 }));
    window.dispatchEvent(new PointerEvent("pointerup", at));
  };
  const menu = () => document.querySelector(".menu[role='menu']");
  const inside = (el, what) => {
    const r = el.getBoundingClientRect();
    expect(r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight, what + " on screen");
  };
  /** Opens the list's menu on a row and clicks one of its items. */
  const choose = async (row, text) => {
    const r = row.getBoundingClientRect();
    row.dispatchEvent(
      new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + 120, clientY: r.top + 10 }),
    );
    await until(menu, "the list's menu");
    inside(menu(), "the list's menu");
    button(menu(), text).click();
    await until(() => !menu(), "the menu closed");
  };
  const openPicker = async (row) => {
    await choose(row, "Marks");
    await until(picker, "the mark picker");
  };
  const closePicker = async () => {
    picker().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    await until(() => !picker(), "the picker closed");
  };
  const marksOf = async (handle = db.info.handle) =>
    (await api.listGames(handle, { key: "id", descending: false }, 0, 100)).rows.map((r) => r.marks.join("+"));
  const same = (a, b, what) => expect(JSON.stringify(a) === JSON.stringify(b), `${what}, got ${JSON.stringify(a)}`);
  /** A row not loaded yet has only its place in the list as its number. */
  const filled = () => until(() => rows().every((r) => r.querySelectorAll(".cell").length > 3), "the rows filled in");
  const settled = async () => {
    // The index job refreshes the list: its rows are blank for a moment.
    await until(() => db.info.index.upToDate && !jobs.running.length, "the position index");
    await wait(500);
    await filled();
  };
  const sortByMarks = async () => {
    const was = db.sort.descending;
    const again = db.sort.key === "marks";
    column().querySelector("button").click();
    await until(() => db.sort.key === "marks" && (!again || db.sort.descending !== was), "sorted by marks");
    await wait(400);
    await filled();
    return rows().map(number);
  };

  // Whose turn it is, set and awaited through the Rust side (see library.js).
  const step = (name) => api.setUiPref("smokeStep", name);
  const saved = async () => (await api.uiPrefs()).values.smokeStep;
  const turn = async (name) => {
    for (let i = 0; i < 600 && (await saved()) !== name; i++) await wait(50);
    expect((await saved()) === name, "the other window to reach " + name);
  };

  if ((await saved()) === "second") {
    try {
      await until(() => db.info?.name === "Two" && db.sort.key === "marks" && !db.sortingKey, "the view put back here");
      await settled();
      await step("opened");
      await turn("sort");
      await sortByMarks();
      await sortByMarks();
      await step("sorted");
      await turn("filter");
      await db.search({ marks: ["red"] });
      await step("filtered");
      await turn("compact");
      await db.clearFilter();
      await api.setDeleted(db.info.handle, [0], true);
      await db.compact();
      await step("compacted");
    } catch (e) {
      await log("FAILED: second window: " + (e?.message ?? JSON.stringify(e)));
    }
    return;
  }

  /** DB-11 review: another window changes which games the rows are. */
  const twoWindows = async () => {
    await db.createAt(OUT + "/Two.chessdb");
    for (const f of ["variations.pgn", "setup.pgn", "lichess.pgn"]) await db.importFrom(ROOT + "/testdata/pgn/" + f);
    await settled();
    const { handle, path } = db.info;
    await db.setMarksRows([[3, 4]], ["red"], true);
    await until(column, "the Marks column");
    same(await sortByMarks(), [4, 1, 2, 3, 5, 6], "game 4 first");
    // Out of date, but in place.
    await db.setMarksRows([[2, 3]], ["red"], true);
    await filled();
    const viewport = () => list().querySelector(".viewport");
    const picked = () => rows().flatMap((r, i) => (r.getAttribute("aria-selected") === "true" ? [i] : []));
    const pressDelete = () =>
      viewport().dispatchEvent(new KeyboardEvent("keydown", { key: "Delete", bubbles: true, cancelable: true }));
    const deleted = async () =>
      (await api.listGames(handle, { key: "id", descending: false }, 0, 100)).rows.filter((r) => r.deleted).map((r) => r.id + 1);
    const refused = async (what) => {
      await until(() => !picked().length, "the selection dropped: " + what);
      await filled();
      same(await deleted(), [], "no game deleted: " + what);
    };

    // The same window: a header edit moves no row, and keeps the selection.
    press(rows()[1]);
    await choose(rows()[1], "Open game");
    await until(() => game.view?.source?.game === 0, "game 1 open");
    await game.setHeaders({ ...game.view.headers, event: "Edited" });
    await game.save();
    await wait(800);
    await filled();
    same(rows().map(number), [4, 1, 2, 3, 5, 6], "no row moved by an edit");
    same(picked(), [1], "game 1 still selected");

    press(rows()[0]);
    await step("second");
    await api.openEditorWindow(path);
    await turn("opened");
    same((await api.listGames(handle, db.sort, 0, 10)).rows.map((r) => r.id + 1), [4, 1, 2, 3, 5, 6], "opening it again sorts nothing");
    same(picked(), [0], "game 4 still selected");
    // A menu opened before the other window sorts keeps its rows' order.
    await openPicker(rows()[0]);
    await step("sort");
    await turn("sorted");
    same((await api.listGames(handle, db.sort, 0, 10)).rows.map((r) => r.id + 1), [2, 4, 1, 3, 5, 6], "sorted anew there");
    item("Blue").click();
    await refused("marks");
    same(await marksOf(), ["", "red", "", "red", "", ""], "no game marked");
    if (picker()) await closePicker();
    same(rows().map(number), [2, 4, 1, 3, 5, 6], "the list as it is now");
    await shot("07-list-changed");

    press(rows()[2]);
    await step("filter");
    await turn("filtered");
    pressDelete();
    await refused("a filter set there");
    await until(() => rows().length === 2 && db.info.filter?.count === 2, "the filtered list here too");

    // Games 1 (in this tab), which goes, and 2, which moves up, are open.
    const gone = game.activeSession;
    await choose(rows()[0], "Open in a new tab");
    await until(() => game.view?.source?.game === 1, "game 2 open too");
    const moved = game.activeSession;
    press(rows()[1]);
    await step("compact");
    await turn("compacted");
    // Game 4 is game 3 now.
    pressDelete();
    await refused("compacted there");
    // The open games follow, in this window too, and are marked by what they
    // are, not by the numbers they had.
    await until(() => game.view?.source?.game === 0, "game 2 is game 1 here too");
    await until(() => header().querySelector(".mark")?.textContent.trim() === "Red", "with its mark");
    button(header(), "Marks").click();
    await until(picker, "its picker");
    item("Purple").click();
    await until(() => ticked("Purple"), "it's purple");
    await closePicker();
    same(await marksOf(), ["purple", "", "red", "", ""], "that game marked, no other");
    await game.activate(gone);
    await until(() => game.view.session === gone && !game.view.source, "game 1 is in no database now");
    expect(!button(header(), "Marks") && !button(header(), "Medals") && !header().querySelector(".mark"), "nor can it be marked");
    for (const give of [() => api.setMarks(gone, ["purple"], true), () => api.setMedals(gone, ["novelty"], true)]) {
      const said = await give().then(() => "", (e) => e.message);
      expect(said.includes("isn't in its database any more"), "refused, got " + said);
    }
    same(await marksOf(), ["purple", "", "red", "", ""], "no game marked for it");
    await game.activate(moved);
    // Selected again, it's what is on screen that goes.
    await until(() => rows().length === 5, "five games left");
    await filled();
    const last = number(rows()[4]);
    press(rows()[4]);
    pressDelete();
    await until(() => db.info.deleted === 1, "a game deleted");
    same(await deleted(), [last], "the game selected");
  };

  /**
   * A compaction the page didn't ask for (as another window's), with the
   * answers about the open games slow to come: closing a tab and playing on
   * meanwhile stay as they are, and no tab keeps the row it had.
   */
  const slowReload = async () => {
    await db.createAt(OUT + "/Slow.chessdb");
    for (const f of ["variations.pgn", "setup.pgn", "lichess.pgn"]) await db.importFrom(ROOT + "/testdata/pgn/" + f);
    await settled();
    const { handle } = db.info;
    const tab = async (id) => {
      await game.open(handle, id, id, "tab");
      return game.activeSession;
    };
    const [behind, playing, closed] = [await tab(1), await tab(3), await tab(5)];
    await game.activate(playing);
    await db.refresh();
    const real = api.gameView;
    const failed = [];
    const { notices } = window.__chessdb;
    const show = notices.error;
    notices.error = (e) => failed.push(e?.message ?? String(e));
    let asked = null;
    api.gameView = async (session) => {
      asked = session;
      const view = await real(session);
      await wait(400);
      return view;
    };
    try {
      await api.setDeleted(handle, [0], true);
      await jobs.waitFor(await api.compactDb(handle));
      await game.closeTab(closed);
      await until(() => asked === playing, "the game played on asked for");
      await game.step("forward");
      await game.step("forward");
      const { cursor } = game.view;
      await until(() => game.view.source?.game === 2, "it follows its game");
      await wait(1000);
      expect(game.view.cursor === cursor && (await real(playing)).cursor === cursor, "the board where it was played to");
    } finally {
      api.gameView = real;
      notices.error = show;
    }
    same(failed, [], "no error for the closed tab");
    await filled();
    await game.activate(behind);
    await wait(300);
    same([game.view.source.game, game.listIndex], [0, null], "the tab behind has no row");
    expect(!rows().some((r) => r.getAttribute("aria-selected") === "true"), "and selects none");

    // A row opened in a list that changed: not opened, and it says why.
    const opened = game.view.session;
    await jobs.waitFor(await api.searchGames(handle, { white: "player1" }, false, false, null));
    rows()[2].dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await until(() => document.body.textContent.includes("The list changed meanwhile"), "a word about it");
    await until(() => rows().length === 1, "the list as it is");
    expect(game.activeSession === opened, "no game opened");
    await db.clearFilter();
  };

  /** Another database opened while a compaction's answers are slow to come: it stays the one shown, with no report. */
  const switchMeanwhile = async () => {
    for (const which of ["dbInfo", "importReport"]) {
      await db.createAt(OUT + "/From " + which + ".chessdb");
      await db.importFrom(ROOT + "/testdata/pgn/malformed.pgn");
      await settled();
      await until(() => db.importReport, "the import's warnings");
      const { handle } = db.info;
      await api.setDeleted(handle, [0], true);
      const real = api[which];
      let asked = 0;
      let answered = 0;
      api[which] = async (h) => {
        const answer = await real(h);
        if (h === handle) {
          asked++;
          await wait(2500);
          answered++;
        }
        return answer;
      };
      try {
        const compacted = db.compact();
        await until(() => asked, "the compaction asks: " + which);
        await db.createAt(OUT + "/To " + which + ".chessdb");
        const now = db.info.handle;
        expect(now !== handle, "another database");
        await compacted;
        await until(() => answered === asked, "every late answer");
        await wait(200);
        same([db.info?.handle, db.importReport], [now, null], "the database opened meanwhile, after " + which);
      } finally {
        api[which] = real;
      }
    }
  };

  try {
    await log("start");
    await db.createAt(OUT + "/Marks.chessdb");
    for (const f of ["variations.pgn", "setup.pgn", "lichess.pgn"]) await db.importFrom(ROOT + "/testdata/pgn/" + f);
    await until(() => rows().length === 6, "six rows");
    await settled();
    expect(!column() && db.info.marks === 0, "no Marks column while no game has one");

    // Two games at once, from the list's menu.
    press(rows()[1]);
    press(rows()[3], { ctrlKey: true });
    await openPicker(rows()[3]);
    expect(picker().textContent.includes("Marks of 2 games"), "the picker says what it acts on");
    expect(picker().querySelectorAll("[role='menuitemcheckbox']").length === 9, "nine marks");
    item("Red").click();
    await until(() => ticked("Red") && marks(rows()[1]) === "red" && marks(rows()[3]) === "red", "both rows red");
    expect(!!column(), "the Marks column");
    item("Favourite").click();
    await until(() => marks(rows()[3]) === "red favourite", "a flag next to the colour");
    item("Blue").click();
    await until(() => marks(rows()[3]) === "blue favourite" && ticked("Blue") && !ticked("Red"), "blue in place of red");
    inside(picker(), "the picker");
    await shot("01-picker");
    await closePicker();
    same(await marksOf(), ["", "blue+favourite", "", "blue+favourite", "", ""], "the two games' marks");
    press(rows()[0]);
    const tint = (row) => getComputedStyle(row).backgroundColor;
    expect(rows()[1].classList.contains("marked") && tint(rows()[1]) !== tint(rows()[2]), "the row's colour");

    // Sorted by marks: the rows stay put while they're marked, until the
    // order is asked for again.
    await openPicker(rows()[4]);
    item("Red").click();
    await until(() => marks(rows()[4]) === "red", "a red game");
    await closePicker();
    same(await sortByMarks(), [5, 2, 4, 1, 3, 6], "red, blue, then the unmarked");
    press(rows()[3]);
    await openPicker(rows()[3]);
    item("Red").click();
    await until(() => ticked("Red") && marks(rows()[3]) === "red", "game 1 red, in its place");
    same(rows().map(number), [5, 2, 4, 1, 3, 6], "no row moved");
    item("To do").click();
    await until(() => marks(rows()[3]) === "red toDo", "a second mark on the same game");
    await closePicker();
    same(await sortByMarks(), [2, 4, 5, 1, 3, 6], "descending, made anew");
    same(await sortByMarks(), [1, 5, 2, 4, 3, 6], "ascending, made anew");
    await shot("02-sorted");
    // In a filtered list too.
    await db.search({ marks: ["red", "blue"] });
    await until(() => rows().length === 4, "four games");
    await wait(400);
    await filled();
    same(rows().map(number), [1, 5, 2, 4], "the filtered list by marks");
    await openPicker(rows()[2]);
    item("Red").click();
    await until(() => marks(rows()[2]) === "red favourite", "game 2 red");
    same(rows().map(number), [1, 5, 2, 4], "no row moved in the filtered list");
    await closePicker();
    await sortByMarks();
    same(await sortByMarks(), [2, 1, 5, 4], "the filtered list made anew");
    await db.clearFilter();
    await db.setSort({ key: "id", descending: false });
    await wait(400);

    // The open game: its marks, its button, both ways.
    press(rows()[1]);
    await choose(rows()[1], "Open game");
    await until(() => game.view?.source?.game === 1, "the game opened from the menu");
    await until(() => header()?.querySelector(".mark")?.textContent.trim() === "Red", "the marks by name");
    button(header(), "Marks").click();
    await until(picker, "the open game's picker");
    item("Green").click();
    await until(() => ticked("Green") && marks(rows()[1]) === "green favourite", "the list follows the header");
    item("Checked").click();
    await until(() => header().querySelectorAll(".mark").length === 3, "three marks in the header");
    inside(picker(), "the open game's picker");
    await shot("03-open-game");
    button(header(), "Marks").dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    button(header(), "Marks").click();
    await until(() => !picker(), "its button closes it");
    expect(!game.view.dirty, "no unsaved change");
    // The header's buttons stay inside it, in a narrow window too.
    const app = document.getElementById("app");
    for (const width of ["", "760px", "620px"]) {
      app.style.width = width;
      window.dispatchEvent(new Event("resize"));
      await wait(500);
      const h = header().getBoundingClientRect();
      for (const b of header().querySelectorAll(".buttons button")) {
        const r = b.getBoundingClientRect();
        expect(r.left >= h.left && r.right <= h.right + 1, `${b.textContent.trim()} inside the header at ${width || "full width"}`);
      }
      expect(rows()[3].classList.contains("marked"), "the row's colour at " + width);
      if (width) await shot("03-narrow-" + width);
    }
    app.style.width = "";
    window.dispatchEvent(new Event("resize"));
    await wait(500);
    await openPicker(rows()[1]);
    item("Favourite").click();
    await until(() => header().querySelectorAll(".mark").length === 2, "the header follows the list");
    await closePicker();

    // The search dialog, and its filter after reopening.
    button(list().querySelector(".bar"), "Search…").click();
    await until(() => document.querySelector("details.marks"), "the Marks criterion");
    const criterion = document.querySelector("details.marks");
    expect(!criterion.open || db.lastQuery.marks?.length, "folded unless the last search was for marks");
    if (!criterion.open) criterion.querySelector("summary").click();
    const box = (name) =>
      [...criterion.querySelectorAll("label")].find((l) => l.textContent.trim() === name).querySelector("input");
    for (const name of ["Red", "Blue"]) if (box(name).checked) box(name).click();
    box("Green").click();
    box("To do").click();
    await wait(100);
    expect(criterion.querySelector("summary").textContent.includes("any of 2"), "the choice in its title");
    criterion.scrollIntoView({ block: "center" });
    await shot("04-search");
    button(document.querySelector('[role="dialog"]'), "Search").click();
    await until(() => db.info.filter?.count === 2, "two games, green or to do");
    expect(db.info.filter.description === "Mark: Green or To do", "its description, got " + db.info.filter.description);
    await db.setSort({ key: "marks", descending: false });
    await wait(500);
    await db.close();
    await db.openAt(OUT + "/Marks.chessdb");
    await until(() => db.info?.filter?.count === 2 && !db.restoring && db.sort.key === "marks", "both back after reopening");
    await until(() => rows().length === 2 && marks(rows()[0]) === "red toDo", "the filtered games in that order");
    await db.clearFilter();
    await db.setSort({ key: "id", descending: false });
    await settled();

    // An edit saved, a compaction that renumbers, a copy; a PGN file has none.
    await choose(rows()[1], "Open game");
    await until(() => game.view?.source?.game === 1, "the game open again");
    await game.setHeaders({ ...game.view.headers, event: "Edited" });
    await game.save();
    press(rows()[0]);
    await choose(rows()[0], "Mark game as deleted");
    await until(() => db.info.deleted === 1, "the game deleted from the menu");
    await db.compact();
    const now = ["green+checked", "", "blue+favourite", "red", ""];
    same(await marksOf(), now, "the marks after an edit and a compaction");
    await until(() => header().querySelectorAll(".mark").length === 2, "the open game's still");
    await db.copyRows([[0, 5]], OUT + "/Copy.chessdb", "copy", true);
    const pgn = OUT + "/marks.pgn";
    await jobs.waitFor(await api.exportPgn(db.info.handle, pgn));
    await db.openAt(OUT + "/Copy.chessdb");
    same(await marksOf(), now, "the copies' marks");
    await db.createAt(OUT + "/Back.chessdb");
    await db.importFrom(pgn);
    same(await marksOf(), ["", "", "", "", ""], "no marks in a PGN file");
    expect(!column(), "no column for them");
    await db.openAt(OUT + "/Copy.chessdb");
    await settled();
    appearance.theme = "light";
    await wait(300);
    await shot("05-light");
    appearance.theme = "dark";
    await wait(300);
    await shot("06-dark");
    appearance.theme = "system";

    // The last marks removed: the column goes.
    press(rows()[0]);
    press(rows()[4], { shiftKey: true });
    await openPicker(rows()[0]);
    item("Remove all marks").click();
    await until(() => db.info.marks === 0 && !column(), "no mark and no column left");
    await closePicker();
    await slowReload();
    await switchMeanwhile();
    await twoWindows();
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
