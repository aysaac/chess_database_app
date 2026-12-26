// Smoke-test driver for the Plan explorer (OPEN-16), on the fixture
// testdata/pgn/plans.pgn whose counts are known (10 games A, 6 B, 4 C, see
// the file): the panel tab and its ribbon button, queries only while it
// shows, the tree and the routes with their counts and scores, opening and
// closing plans with the mouse and the keyboard, choosing one (arrows on the
// main board, its strongest games, the mini board, opening a game), how many
// moves to look ahead and the threshold (saved, kept in range), the side
// following the board, the narrow layout and light mode. With the 1M-game
// file (__BIG__) it times common positions and a cancelled job. Run it with
// OFFSCREEN_SIZE=5120x1600: the editor shares the display with the library,
// and the ribbon needs the whole width.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";
  const BIG = "__BIG__" === "1";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { db, game, panels, plans, jobs, notices, prefs, appearance, api, invoke } = window.__chessdb;
  // A native dialog would open on the user's screen, outside the harness's
  // hidden monitor: never ask about unsaved changes.
  game.confirmDiscard = async () => true;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const shot = async (name) => {
    await wait(600);
    await log("shot:" + name);
    await wait(1200);
  };
  const expect = (ok, what) => {
    if (!ok) throw new Error("expected " + what);
  };
  const until = async (cond, what, ms = 5000) => {
    const end = performance.now() + ms;
    while (!cond() && performance.now() < end) await wait(50);
    expect(cond(), what);
  };
  const $ = (s, root = document) => root.querySelector(s);
  const $$ = (s, root = document) => [...root.querySelectorAll(s)];
  const text = (el) => (el?.textContent ?? "").replace(/\s+/g, " ").trim();
  const shown = (el) => !!el && el.getClientRects().length > 0;
  const key = (el, k) => el.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
  const rb = (label) => $$(".ribbon > .groups button").find((b) => b.getAttribute("aria-label") === label);
  const P = "#panel-plans ";
  const tree = () => $(P + "[role='tree']");
  const rows = () => $$(P + "[role='treeitem']");
  const row = (label) => rows().find((r) => text($(".piece", r)) + text($(".step", r)) === label);
  const list = () => rows().map((r) => `${text($(".piece", r))}${text($(".step", r))} ${text($(".games", r))}`).join(" ");
  const routeRows = () => $$(P + ".routes tbody tr");
  const routes = () => routeRows().map((r) => $$("td", r).map(text).filter(Boolean).join(" ")).join(" / ");
  const gameRows = () => $$(P + ".top-games tbody tr");
  const arrows = () => $$(".board-square svg.cg-shapes line, .board-square svg.cg-shapes g[cgHash]").length;
  const setNumber = (name, value) => {
    const input = $(P + `input[name='${name}']`);
    input.value = String(value);
    input.dispatchEvent(new Event("change", { bubbles: true }));
    return input;
  };
  const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
  window.addEventListener("error", (e) => log("window error: " + e.message));
  window.addEventListener("unhandledrejection", (e) =>
    log("unhandled rejection: " + (e.reason?.message ?? JSON.stringify(e.reason))),
  );

  // Every query the tab makes.
  let queries = 0;
  let lookups = 0;
  let atOnce = 0;
  let most = 0;
  const planGames = api.planGames;
  api.planGames = async (...args) => {
    lookups++;
    most = Math.max(most, ++atOnce);
    try {
      const games = await planGames(...args);
      await wait(250); // as slow as at a common position of a big database
      return games;
    } finally {
      atOnce--;
    }
  };
  const planExplorer = api.planExplorer;
  api.planExplorer = (...args) => {
    queries++;
    return planExplorer(...args);
  };

  // The panels are an editor's (DB-07): from the library, only open one; the
  // harness runs this driver there too.
  if ($(".home")) {
    await api.openEditorWindow(null);
    return;
  }

  try {
    await log("start");
    await db.createAt(OUT + "/plans.chessdb");
    await db.importFrom(ROOT + "/testdata/pgn/plans.pgn");
    await until(() => db.info?.index.built && db.info.index.upToDate, "the index built", 20000);
    expect(db.info.games === 20, "20 games, got " + db.info.games);
    await game.newGame();

    // ---- The tab, from the ribbon; nothing asked before.
    await wait(300);
    expect(queries === 0 && !panels.isShowing("plans"), "no query while hidden, got " + queries);
    rb("Plan explorer").click();
    await until(() => plans.current?.fen === START && rows().length, "the plans of the starting position");
    expect(queries === 1, "one query, got " + queries);
    expect(rb("Plan explorer").getAttribute("aria-pressed") === "true", "the ribbon's button pressed");
    expect(shown($("#panel-plans")), "the panel on screen");
    const name = text($(P + "header .name"));
    expect(name === "plans · 20 games · White scores 60%", "the header, got " + name);

    // ---- The tree: White's plans, whenever they were played.
    expect(plans.moves === 10 && $(P + "input[name='moves']").value === "10", "10 moves ahead by default");
    const closed = "c2–c4 (20) d2–d4 (20) e2–e3 (20) ♘b1–c3 (16) ♗c1–g5 (16) ♘g1–f3 (10) ♗f1–d3 (4) ♔O-O (4)";
    expect(list() === closed, "White's plans, got " + list());
    expect(text($(".score", row("♗f1–d3"))) === "50%", "Bd3's score, got " + text($(".score", row("♗f1–d3"))));
    expect(routes() === "16 63% c2–c4 c4×d5 / 6 0% ♗ c1–g5 g5–h4", "the whole routes, got " + routes());
    // The triangle opens a plan without choosing it.
    $(".twist", row("c2–c4")).dispatchEvent(new MouseEvent("click", { bubbles: true }));
    await until(() => row("c4×d5"), "c4×d5 under c2–c4");
    expect(row("c4×d5").getAttribute("aria-level") === "2" && plans.chosen === null, "one level down, nothing chosen");
    $$(P + "header button").find((b) => text(b) === "Expand all").click();
    await until(() => rows().length === 10, "every plan open, got " + rows().length);
    await shot("plans01-tree");
    $$(P + "header button").find((b) => text(b) === "Collapse all").click();
    await until(() => list() === closed, "all closed again");

    // ---- The keyboard: ↓, → to open, → to go in, ← out and closed.
    tree().focus();
    key(tree(), "ArrowDown");
    await until(() => row("c2–c4").getAttribute("aria-selected") === "true", "↓ chooses the first plan");
    expect(tree().getAttribute("aria-activedescendant") === row("c2–c4").id, "the tree's active row");
    key(tree(), "ArrowRight");
    await until(() => row("c4×d5"), "→ opens it");
    key(tree(), "ArrowRight");
    await until(() => row("c4×d5").getAttribute("aria-selected") === "true", "→ goes in");
    expect(game.view.fen === START, "the board didn't move");

    // ---- The plan chosen: arrows on the board, its games, strongest first.
    await until(() => plans.games && gameRows().length === 16, "its 16 games, got " + gameRows().length);
    expect(plans.arrows.map((a) => a.join("")).join(" ") === "c2c4 c4d5", "the arrows, got " + plans.arrows.join(" "));
    await until(() => arrows() >= 2, "the arrows drawn on the main board, got " + arrows());
    expect(text($("td.num", gameRows()[0])) === "2605", "the strongest first, got " + text(gameRows()[0]));
    expect(text($(P + ".top-games .title")) === "Games with c2–c4×d5", "the list's title, got " + text($(P + ".top-games .title")));
    gameRows()[0].click();
    await until(() => plans.mini?.kind === "game", "the game on the mini board");
    $(P + '.mini button[aria-label="Next move"]').click();
    await until(() => text($(P + ".mini .caption")).startsWith("1.d4"), "the mini board steps, got " + text($(P + ".mini .caption")));
    expect(game.view.fen === START && window.__chessdb.reference.mini === null, "only this tab's mini board moved");
    await shot("plans02-chosen");
    key(tree(), "ArrowLeft");
    await until(() => row("c2–c4").getAttribute("aria-selected") === "true", "← goes out");
    key(tree(), "ArrowLeft");
    await until(() => !row("c4×d5"), "← closes it");

    // ---- How many moves to look ahead.
    setNumber("moves", 3);
    await until(() => plans.current?.moves === 3 && list() === "c2–c4 (20) d2–d4 (20) ♘b1–c3 (10) ♘g1–f3 (10)", "3 moves ahead, got " + list());
    expect(plans.chosen === null && plans.arrows.length === 0, "no plan chosen any more");
    await until(() => arrows() === 0, "no arrows left");
    expect(setNumber("moves", 99).value === "40", "at most 40 moves");
    await until(() => plans.current?.moves === 40, "40 moves ahead");
    expect(setNumber("moves", "").value === "40", "an empty field keeps the old value");
    setNumber("moves", 3);
    await prefs.flush();
    expect((await api.uiPrefs()).values.planMoves === 3, "the look-ahead saved");
    setNumber("moves", 10);
    await until(() => plans.current?.moves === 10 && list() === closed, "back to 10");

    // ---- The threshold only filters.
    const before = queries;
    setNumber("threshold", 30);
    await until(() => rows().length === 6, "Bd3 and O-O left out at 30%, got " + list());
    setNumber("threshold", 80);
    await until(() => routes() === "16 63% c2–c4 c4×d5", "one route at 80%, got " + routes());
    setNumber("threshold", 10);
    await until(() => list() === closed, "all back at 10%");
    await wait(200);
    expect(queries === before, "the threshold asks for nothing");

    // ---- The side follows the board, or stays.
    await game.playUci("d2d4");
    await until(() => plans.current && !plans.white && row("d7–d5"), "Black's plans after 1.d4, got " + list());
    expect(text(row("♚O-O") ?? row("♔O-O")) !== "" && text($(P + "header .name")).endsWith("Black scores 40%"), "Black's score");
    const side = $(P + "header select");
    side.value = "white";
    side.dispatchEvent(new Event("change", { bubbles: true }));
    await until(() => row("c2–c4") && !row("d7–d5"), "White's plans, with Black to move");
    side.value = "move";
    side.dispatchEvent(new Event("change", { bubbles: true }));
    await until(() => row("d7–d5"), "the side to move's again");

    // ---- A game opens where it reaches the position.
    row("d7–d5").click();
    await until(() => gameRows().length === 20, "20 games with d7–d5");
    gameRows()[0].dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await until(() => game.view?.cursorPath.length === 1 && game.view.ref, "the game open at 1.d4").catch(async () => {
      expect(game.view.cursorPath.length === 1, "the game open at 1.d4");
    });

    // ---- ↓ held down: the lookups don't pile up, and the last plan wins.
    await game.newGame();
    await until(() => plans.current?.fen === START && list() === closed, "the start, from a game");
    tree().focus();
    await until(() => atOnce === 0, "no lookup running");
    lookups = most = 0;
    for (let i = 0; i < 20; i++) {
      key(tree(), i === 19 ? "End" : i % 8 === 7 ? "Home" : "ArrowDown");
      await wait(33);
    }
    expect(plans.arrows.length === 1 && row("♔O-O").getAttribute("aria-selected") === "true", "the last plan chosen at once");
    await until(() => plans.games?.length === 4, "castling's 4 games, got " + plans.games?.length);
    expect(lookups <= 2 && most === 1, `few lookups, one at a time, got ${lookups}, ${most} at once`);
    // Another plan while one is being looked up: it's next.
    row("♗f1–d3").click();
    await until(() => atOnce === 1, "a lookup running");
    row("♘g1–f3").click();
    await until(() => plans.games?.length === 10, "Nf3's 10 games, got " + plans.games?.length);
    expect(most === 1, "still one at a time");

    // ---- Limiting the list changes nothing here, but the games do: with
    // the open database as the reference too, as its window often is.
    await db.setReference(db.info.path);
    await until(() => plans.target?.reference && plans.current && row("c2–c4"), "the reference database's plans");
    row("c2–c4").click();
    await until(() => plans.games?.length === 20, "c2–c4's games from the reference");
    const asked = queries;
    await db.refresh();
    await wait(300);
    expect(plans.plan && plans.games?.length === 20 && queries === asked, "the plan and its games kept when nothing changed");
    const gone = plans.games[0];
    const next = plans.games[1];
    await db.setDeleted([gone.id], true);
    await until(() => plans.games?.length === 19 && plans.current.total.games === 19, "a deleted game gone from the list");
    expect(plans.plan && plans.games[0].white === next.white, "the plan still chosen");
    await db.compact();
    await until(() => db.info.games === 19 && db.info.index.built && db.info.index.upToDate, "compacted and indexed", 20000);
    await until(() => plans.current?.total.games === 19 && row("c2–c4"), "the plans after compacting");
    if (!plans.plan) row("c2–c4").click();
    await until(() => plans.games?.length === 19, "the list after compacting");
    for (const g of [plans.games[0], plans.games[18]]) {
      const line = await api.gameLine(plans.target.handle, g.id, game.view.session);
      expect(line.white === g.white, `game ${g.id} is ${g.white}'s, got ${line.white}`);
    }
    // The same after the open database closes, with the tab hidden.
    row("c2–c4").click();
    await until(() => plans.games?.length === 19, "the list before compacting again");
    panels.show("notation");
    const [first, second] = [plans.games[0], plans.games[1]];
    await db.setDeleted([first.id], true);
    await db.compact();
    await until(() => db.info.games === 18 && db.info.index.built && db.info.index.upToDate, "compacted again", 20000);
    const path = db.info.path;
    await db.close();
    expect(!plans.current || plans.current.total.games === 18, "the plans from before compacting aren't current");
    panels.show("plans");
    expect(!plans.plan || plans.current.total.games === 18, "nor is their list shown");
    await until(() => plans.current?.total.games === 18, "18 games in the closed database, still the reference");
    if (!plans.plan) row("c2–c4").click();
    await until(() => plans.games?.length === 18, "its list, got " + plans.games?.length);
    const strongest = await api.gameLine(plans.target.handle, plans.games[0].id, game.view.session);
    expect(plans.games[0].white === second.white && strongest.white === second.white, `${second.white}'s game first, got ${strongest.white}`);
    await db.openAt(path);
    await db.setReference(null);

    // ---- A position no game reaches.
    await game.newGame();
    await game.playUci("a2a4");
    await until(() => text($("#panel-plans")).includes("No game in plans reaches this position"), "the note for a position without games");

    // ---- Narrow, and light.
    await game.newGame();
    await until(() => plans.current?.fen === START && row("c2–c4"), "the start again");
    row("c2–c4").click();
    await until(() => gameRows().length === 18, "c2–c4's games (two were deleted above)");
    const top = $(P + ".top");
    expect(getComputedStyle(top).gridTemplateColumns.split(" ").length === 2, "the tree beside the routes when wide");
    panels.resizeSide("right", 0.25);
    await until(() => getComputedStyle(top).gridTemplateColumns.split(" ").length === 1, "stacked when narrow");
    await shot("plans03-narrow");
    panels.reset();
    panels.show("plans");
    appearance.theme = "light";
    await until(() => shown(tree()), "the tab after Reset layout");
    await shot("plans04-light");
    appearance.theme = "system";
    panels.show("notation");
    await until(() => arrows() === 0, "no arrows once the tab is hidden");

    if (BIG) {
      await db.createAt(OUT + "/plans-big.chessdb");
      await log("importing 1M games…");
      await db.importFrom(ROOT + "/testdata/large/lichess_1m.pgn");
      await until(() => db.info?.index.built && db.info.index.upToDate, "the 1M games indexed", 300000);
      const handle = db.info.handle;
      for (const [label, ucis] of [
        ["the start", []],
        ["1.e4 c5 2.Nf3 d6", ["e2e4", "c7c5", "g1f3", "d7d6"]],
        ["the Najdorf", ["e2e4", "c7c5", "g1f3", "d7d6", "d2d4", "c5d4", "f3d4", "g8f6", "b1c3", "a7a6"]],
      ]) {
        await game.newGame();
        for (const u of ucis) await game.playUci(u);
        const session = game.view.session;
        const t0 = performance.now();
        let r = await api.planExplorer(handle, session, 10);
        const job = r.kind === "job";
        if (job) {
          const done = await jobs.waitFor(r.job);
          expect(done.state === "done", "the job done, got " + done.state);
          r = await api.planExplorer(handle, session, 10);
        }
        const ms = Math.round(performance.now() - t0);
        const p = r.plans.white[0];
        const t1 = performance.now();
        const games = await api.planGames(handle, session, 10, p.key);
        await log(`plans at ${label}: ${r.plans.total.games} games in ${ms} ms${job ? " (a job)" : ""}; ` +
          `most played ${p.piece}${p.squares.join("-")} ${p.stats.games}, its games ${Math.round(performance.now() - t1)} ms`);
        expect(games.length === Math.min(100, p.stats.games), "its strongest games, got " + games.length);
      }
      // A common position is a job; moving on cancels it, quietly.
      notices.current = null;
      await game.newGame();
      await game.playUci("e2e4");
      panels.show("plans");
      await until(() => plans.job, "a job after 1.e4", 10000);
      expect(text($("#panel-plans")).includes("Finding the plans in"), "the tab says so");
      const id = plans.job.id;
      const askedBefore = queries;
      panels.resizeSide("bottom", 0.35);
      await wait(150);
      expect(queries === askedBefore, "resizing a panel doesn't count again");
      await game.step("back");
      const done = await jobs.waitFor(id);
      expect(done.state === "cancelled", "cancelled when the board moved on, got " + done.state);
      await until(() => plans.current?.fen === START && rows().length, "the start's plans, cached");
      expect(!notices.current, "no notice for a job cancelled by moving on, got " + JSON.stringify(notices.current));
      // A database change with Black to move counts again and keeps the plan.
      await game.playUci("e2e4");
      await until(() => plans.current && !plans.white, "Black's plans after 1.e4", 60000);
      rows()[0].click();
      await until(() => plans.games?.length === 100, "the plan's games", 10000);
      const [kept, old] = [plans.chosen, plans.games];
      await db.setDeleted([old[0].id], true);
      await until(() => plans.job, "a job counting again", 10000);
      await until(() => plans.current && plans.games && plans.games !== old, "the plans and games again", 60000);
      expect(plans.chosen === kept && plans.games[0].id === old[1].id, "the plan kept, without the deleted game");
      notices.current = null; // the deletion's
      // Two windows waiting for one job: the first to leave doesn't stop it.
      await game.newGame();
      for (const u of ["e2e4", "e7e5"]) await game.playUci(u);
      const { session } = game.view;
      const [a, b] = [await planExplorer(handle, session, 7), await planExplorer(handle, session, 7)];
      expect(a.kind === "job" && a.job === b.job, "one job for both, got " + JSON.stringify([a.job, b.job]));
      await jobs.leave(a.job);
      expect((await jobs.waitFor(b.job)).state === "done", "the job done for the other window");
      expect(!notices.current, "no notice for it, got " + JSON.stringify(notices.current));
      await shot("plans05-big");
    }

    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
