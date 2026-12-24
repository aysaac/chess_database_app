// Smoke-test driver for SRCH-06, material search, on the fixture
// testdata/pgn/material.pgn: the search dialog's Material section filled
// in as a user does (rook and pawn vs rook), one number making an exact
// count, the colours either way round or not, only at the end, half-moves
// in a row, from a move, two minor pieces of any kind vs a rook with any
// pawns, together with a header search and within the results, the export
// and sorting of the filtered list, the dialog and the list as they were
// after reopening the database, the message for a "when" without pieces,
// Clear fields, and a search across two databases (SRCH-13). With
// __BIG__ it times a search over the 1M games and cancels another.
//
// The main window is the library (DB-07): there the driver only opens an
// editor window, which runs the same script and does the checks.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";
  const BIG = "__BIG__" === "1";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.cross) await wait(100);
  const { db, game, jobs, api, invoke, cross } = window.__chessdb;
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

  const dialog = () => document.querySelector('[role="dialog"]');
  const button = (root, text) => [...root.querySelectorAll("button")].find((b) => b.textContent.trim() === text);
  const field = (label) => {
    const input = [...dialog().querySelectorAll(".material input[type=number]")].find(
      (i) => (i.getAttribute("aria-label") ?? i.closest("label").textContent).trim().startsWith(label),
    );
    expect(!!input, "a field " + label);
    return input;
  };
  /** Types into a number field, as leaving it does. */
  const type = async (label, value) => {
    const input = field(label);
    input.value = String(value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
    await wait(20);
  };
  const tick = async (label, on) => {
    const box = [...dialog().querySelectorAll("label.check")].find((l) => l.textContent.includes(label));
    expect(!!box, "a box " + label);
    const input = box.querySelector("input");
    if (input.checked !== on) input.click();
    await wait(20);
  };
  const open = async () => {
    [...document.querySelectorAll(".bar button")].find((b) => b.textContent.trim() === "Search…").click();
    await until(dialog, "the search dialog");
  };
  const unfold = async () => {
    const details = dialog().querySelector("details.material");
    if (!details.open) details.querySelector("summary").click();
    await until(() => details.open, "the Material section open");
  };
  const ids = async () =>
    (await api.listGames(db.info.handle, { key: "id", descending: false }, 0, 100)).rows.map((r) => r.id);
  /** Presses Search and expects these games. */
  const search = async (want, what) => {
    const before = db.filterVersion;
    button(dialog(), "Search").click();
    await until(() => db.filterVersion > before && !db.searching, "the search done: " + what);
    const got = await ids();
    await log(`${what}: ${db.info.filter?.description} → ${JSON.stringify(got)}`);
    expect(JSON.stringify(got) === JSON.stringify(want), `${what}: games ${JSON.stringify(want)}, not ${JSON.stringify(got)}`);
  };
  const description = () => db.info.filter?.description;

  try {
    await log("start");
    const path = OUT + "/Endings.chessdb";
    await db.createAt(path);
    await db.importFrom(ROOT + "/testdata/pgn/material.pgn");
    expect(db.info.games === 7, "7 games");

    // Rook and pawn vs rook, either way round.
    await open();
    expect(!dialog().querySelector("details.material").open, "the section closed at first");
    await unfold();
    await type("White: rooks, at least", 1);
    expect(field("White: rooks, at most").value === "1", "one number makes an exact count");
    await type("White: pawns, at least", 1);
    await type("Black: rooks, at most", 1);
    expect(field("Black: rooks, at least").value === "1", "from either end");
    expect(field("White: queens, at least").placeholder === "0", "blank pieces mean none");
    await shot("01-dialog");
    await search([0, 1, 3], "R+P vs R");
    expect(description() === "Material: R+P vs R (either colour)", "described: " + description());
    await until(() => document.querySelector(".bar .status")?.textContent.includes("3 of 7"), "3 of 7 in the filter bar");
    await until(() => document.querySelectorAll(".viewport .row").length === 3, "three rows listed");
    await shot("02-filtered");

    // The dialog keeps the search; more conditions one by one.
    await open();
    expect(dialog().querySelector("details.material").open, "the section open for a material search");
    expect(field("White: pawns, at least").value === "1" && field("White: queens, at least").value === "", "filled in as before");
    await tick("Either side may be White", false);
    await search([0, 3], "White with the pawn");
    await open();
    await tick("Either side may be White", true);
    await tick("Only when the game ends", true);
    await search([0, 1], "at the end");
    await open();
    await tick("Only when the game ends", false);
    await type("For at least", 2);
    await search([0, 1], "for two half-moves");
    await open();
    await type("For at least", 4);
    await search([0], "for four half-moves");
    await open();
    await type("For at least", "");
    await type("From move", 60);
    await search([1], "from move 60");

    // With a header search, and within the results.
    await open();
    await type("From move", "");
    const white = [...dialog().querySelectorAll("label")].find((l) => l.textContent.trim().startsWith("White")).querySelector("input");
    white.value = "transient";
    white.dispatchEvent(new Event("input", { bubbles: true }));
    await search([3], "a player and the material");
    expect(description() === "White: transient · material: R+P vs R (either colour)", "described: " + description());
    await db.search({ result: "draw" });
    expect(JSON.stringify(await ids()) === "[0,3,4,5]", "the draws: " + (await ids()));
    db.lastQuery = {};
    await open();
    await unfold();
    await type("White: rooks, at least", 1);
    await type("White: pawns, at least", 1);
    await type("Black: rooks, at least", 1);
    await tick("Search within the current", true);
    dialog().querySelector("select").value = "";
    dialog().querySelector("select").dispatchEvent(new Event("change", { bubbles: true }));
    await search([0, 3], "within the draws");
    const refined = description();
    expect(refined === "Draws, then Material: R+P vs R (either colour)", "described: " + refined);

    // The filtered list sorts and exports as any other.
    await db.setSort({ key: "white", descending: true });
    const sorted = (await api.listGames(db.info.handle, db.sort, 0, 10)).rows.map((r) => r.id);
    expect(JSON.stringify(sorted) === "[3,0]", "by White, descending: " + sorted);
    const exported = await jobs.waitFor(await api.exportPgn(db.info.handle, OUT + "/endings.pgn"));
    expect(exported.state === "done" && exported.message.includes("2 games"), "2 games exported: " + exported.message);

    // Reopened, the list and the dialog are as they were.
    await wait(500);
    await db.createAt(OUT + "/Other.chessdb");
    db.lastMaterial = null;
    await db.openAt(path);
    await until(() => db.info?.filter && !db.restoring, "the filter restored");
    expect(description() === refined && db.info.filter.count === 2, "restored: " + JSON.stringify(db.info.filter));
    expect(db.lastMaterial?.white.pawns?.min === 1, "the dialog starts from it");
    await db.clearFilter();
    await db.setSort({ key: "id", descending: false });

    // Two minor pieces of any kind vs a rook, with any pawns.
    await open();
    button(dialog(), "Clear fields").click();
    await wait(100);
    expect(field("White: rooks, at least").value === "", "cleared");
    await type("From move", 20);
    button(dialog(), "Search").click();
    await until(() => dialog()?.querySelector('[role="alert"]'), "a message: no pieces chosen");
    await shot("03-no-pieces");
    await type("From move", "");
    await type("White: bishops and knights together", 2);
    expect(field("White: knights, at least").placeholder === "any", "either kind of minor piece");
    await type("White: pawns, at most", 8);
    await type("White: pawns, at least", 0);
    await type("Black: rooks, at least", 1);
    await type("Black: pawns, at most", 8);
    await type("Black: pawns, at least", 0);
    await shot("04-minors");
    await search([2], "two minor pieces vs a rook");
    expect(description() === "Material: 2 minor pieces+any P vs R+any P (either colour)", "described: " + description());

    // Any number of what's left blank.
    await open();
    button(dialog(), "Clear fields").click();
    await wait(100);
    await tick("No pieces other than these", false);
    expect(field("White: rooks, at least").placeholder === "any", "blank pieces mean any number");
    await type("White: queens, at least", 1);
    await type("Black: queens, at least", 0);
    await search([3, 4], "a queen against none");

    // Several databases (SRCH-13).
    const ref = OUT + "/Reference endings.chessdb";
    await db.createAt(ref);
    await db.importFrom(ROOT + "/testdata/pgn/material.pgn");
    await db.importFrom(ROOT + "/testdata/pgn/reference.pgn");
    await db.openAt(path);
    await until(() => db.info?.path === path && !db.restoring, "the first database open");
    await db.setReference(ref);
    await until(() => db.reference?.info, "the reference database open");
    await db.clearFilter();
    await open();
    button(dialog(), "Clear fields").click();
    await unfold();
    await type("White: rooks, at least", 1);
    await type("White: pawns, at least", 1);
    await type("Black: rooks, at least", 1);
    await until(() => dialog().querySelector("fieldset.dbs"), "the Search in choice");
    await tick("Reference endings", true);
    button(dialog(), "Search").click();
    await until(() => cross.info && !cross.searching, "the search's results");
    await log(`both: ${cross.info.description}, ${cross.info.databases.map((d) => `${d.name} ${d.count}`).join(", ")}`);
    expect(cross.info.databases.length === 2 && cross.info.databases.every((d) => d.count === 3), "3 games in each");
    expect(cross.info.description === "Material: R+P vs R (either colour)", "described: " + cross.info.description);
    await shot("05-several");
    await cross.close();

    if (BIG) {
      await db.createAt(OUT + "/lichess.chessdb");
      await db.importFrom(ROOT + "/testdata/large/lichess_1m.pgn");
      const material = db.lastMaterial;
      let t = performance.now();
      await db.search({}, false, false, material);
      await log(`1M games: ${db.info.filter.count} in ${Math.round(performance.now() - t)} ms`);
      await db.clearFilter();
      const job = await api.searchGames(db.info.handle, {}, false, false, material);
      await wait(300);
      t = performance.now();
      await jobs.cancel(job);
      const ended = await jobs.waitFor(job);
      expect(ended.state === "cancelled", "cancelled, not " + ended.state);
      await log(`cancelled in ${Math.round(performance.now() - t)} ms`);
      expect(!(await api.dbInfo(db.info.handle)).filter, "no filter from a cancelled search");
    }
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? e) + " " + (e?.stack ?? ""));
  }
})();
