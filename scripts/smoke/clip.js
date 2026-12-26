// Smoke-test driver for the clip database (DB-14): the scratch database that
// is always there. Adding the selected rows (the list's menu path) and the
// game on the board, a game already in it left out, a game edited since it
// was saved going in as its own game, Open clip showing it in the list,
// Save clip as copying its games to a new database, Empty clip leaving it
// empty and games coming in again, and the ribbon's four buttons. The
// native confirmation and save dialogs are skipped: the commands they lead
// to are called directly.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";
  const RUN = Date.now(); // the output folder may hold an earlier run

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { db, game, jobs, notices, api, clip, invoke } = window.__chessdb;
  game.confirmDiscard = async () => true;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const expect = (ok, what) => {
    if (!ok) throw new Error("expected " + what);
  };
  const until = async (cond, what, ms = 8000) => {
    const end = performance.now() + ms;
    while (!(await cond()) && performance.now() < end) await wait(50);
    expect(await cond(), what);
  };
  const $$ = (s) => [...document.querySelectorAll(s)];
  const rb = (label) => $$(".ribbon > .groups button").find((b) => b.getAttribute("aria-label") === label);
  window.addEventListener("unhandledrejection", (e) =>
    log("unhandled rejection: " + (e.reason?.message ?? JSON.stringify(e.reason))),
  );

  if (document.querySelector(".home")) {
    const button = $$(".home header button").find((b) => (b.textContent ?? "").trim() === "Open board");
    expect(button, "an Open board button in the library");
    button.click();
    return;
  }

  try {
    await log("start");
    // The app's data folder outlives runs: start from an empty clip.
    let first = await clip.refresh();
    if (first.total > 0) await clip.emptyNow(first.total);
    first = await clip.refresh();
    expect(first && first.games === 0, "an empty clip to start with");
    expect(first.path.endsWith("Clip database.chessdb"), "the clip's name: " + first.path);

    await db.createAt(OUT + "/source" + RUN + ".chessdb");
    for (const f of ["variations.pgn", "setup.pgn", "lichess.pgn"]) await db.importFrom(ROOT + "/testdata/pgn/" + f);
    expect(db.info.games === 6, "6 games in the source, got " + db.info.games);
    const source = db.info.handle;
    const sourcePath = db.info.path;

    // The ribbon's buttons.
    for (const l of ["Add game to clip", "Open clip", "Save clip as…", "Empty clip"]) {
      expect(rb(l), "a ribbon button " + l);
    }

    // Rows 0-2 in, then rows 1-4: only 3 and 4 are new.
    await clip.addRows([[0, 3]]);
    expect(clip.games === 3, "3 games in the clip, got " + clip.games);
    await clip.addRows([[1, 5]]);
    expect(clip.games === 5, "5 games, rows 1 and 2 were there, got " + clip.games);
    expect(/Added 2 games to the clip \(2 games already there\)/.test(notices.current?.text ?? ""),
      "the notice says what happened: " + notices.current?.text);

    // The game on the board: stored as it is, so already there.
    await game.open(source, 4);
    await clip.addGame();
    expect(clip.games === 5, "a stored game already there isn't added again, got " + clip.games);
    // Edited, it is a game of its own.
    await game.newGame();
    await game.play("e2", "e4");
    await clip.addGame();
    expect(clip.games === 6, "a new game on the board is added, got " + clip.games);

    // Open clip: in the game list, with the games and their origins.
    await clip.open();
    await until(() => db.info?.path === first.path, "the clip open in the list");
    expect(db.info.games === 6, "6 games listed, got " + db.info.games);
    const clipHandle = db.info.handle;
    // Closing it in the list only takes it off; it opens again at once.
    await db.close();
    await clip.open();
    expect(db.info?.path === first.path && db.info.games === 6, "the clip opens again after closing");
    // Its own games aren't added to it.
    await clip.addRows([[0, 1]]);
    expect(clip.games === 6, "the clip's games aren't copied into it");
    expect(/in the clip already/.test(notices.current?.text ?? ""), "the refusal: " + notices.current?.text);

    // Save as: a new database with the games; the clip keeps them.
    const saved = OUT + "/saved" + RUN + ".chessdb";
    await jobs.waitFor(await api.clipSaveAs(saved));
    await db.open(saved);
    expect(db.info.games === 6, "6 games saved, got " + db.info.games);
    let refused = false;
    try {
      await api.clipSaveAs(saved);
    } catch {
      refused = true;
    }
    expect(refused, "an existing database isn't overwritten");
    await clip.refresh();
    expect(clip.games === 6, "the clip keeps its games");

    // Empty: nothing left, and games come in again.
    await db.open(first.path);
    // A game of the clip open in a tab, which emptying renumbers away.
    await db.open(first.path);
    await game.open(db.info.handle, 0);
    const stale = game.active.session;
    await clip.refresh();
    await clip.emptyNow((await api.clipInfo()).total);
    expect(clip.games === 0, "empty, got " + clip.games);
    await until(() => db.info?.games === 0, "the open clip's list empty");
    await db.open(sourcePath);
    await clip.addRows([[0, 2]]);
    expect(clip.games === 2, "games come in after emptying, got " + clip.games);
    // The new first game of the clip opens as itself, not as the stale tab.
    await clip.open();
    await until(() => db.info?.path === first.path && db.info.games === 2, "the clip listed with 2 games");
    const w0 = (await db.rowAt(0)).white;
    await game.open(db.info.handle, 0);
    expect(game.active.session !== stale, "the old tab isn't reused for the new game");
    expect(game.active.view.headers.white === w0, "the game opened is the clip's first: " + w0);
    void clipHandle;
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
