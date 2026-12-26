// Smoke-test driver for the player dossier (REF-01), on the fixture
// testdata/pgn/dossier.pgn whose counts are known (Tal's games):
// opened from the Players list, the game header and the game list's menu;
// Overview (results with each colour, years, opponents and the way back from
// one), Openings (both colours, moves played on the dossier's own board with
// the main one staying put, the line's buttons, a top game on the mini
// board), Best games (stepping, opening one at the move shown), going on
// from there when it's opened again, Show games, Escape after the focused
// button is gone, a name the database doesn't have, and light mode. Also
// what happens to an open dossier when the list says the games changed (it
// stays on screen) and when another window compacts without this one being
// told (its game ids are refused, and it's made again). Run it
// with OFFSCREEN_SIZE=900x1000 too, for the narrow layout. With the 1M
// Lichess games (__BIG__) it times the player with the most games, found by
// a job, and closes one while its job runs.
//
// The main window is the library (DB-07): there the driver only opens an
// editor window, which runs the same script and does the checks.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";
  const BIG = "__BIG__" === "1";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { db, game, dossier, jobs, notices, appearance, api, invoke } = window.__chessdb;
  // A native dialog would open where nobody can click it.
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
  const same = (got, want, what) => expect(String(got) === String(want), `${what} "${want}", got "${got}"`);
  const until = async (cond, what, ms = 8000) => {
    const end = performance.now() + ms;
    while (!cond() && performance.now() < end) await wait(30);
    expect(cond(), what);
  };
  const $ = (s, root = document) => root?.querySelector(s);
  const $$ = (s, root = document) => [...(root?.querySelectorAll(s) ?? [])];
  const text = (el) => (el?.textContent ?? "").replace(/\s+/g, " ").trim();
  const key = (el, k) => el.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
  window.addEventListener("error", (e) => log("window error: " + e.message));
  window.addEventListener("unhandledrejection", (e) =>
    log("unhandled rejection: " + (e.reason?.message ?? JSON.stringify(e.reason))),
  );

  if (document.querySelector(".home")) {
    await log("library window: opening an editor window for the checks");
    await api.openEditorWindow(null);
    return;
  }

  const dialog = () => $(".dossier")?.closest("[role='dialog']");
  const title = () => dialog()?.getAttribute("aria-label");
  const button = (label, root = dialog()) => $$("button", root).find((b) => text(b) === label);
  const rows = (cls) => $$(`.dossier .${cls} tbody tr`);
  const cells = (tr) => $$("th, td", tr).filter((c) => !c.classList.contains("bar-col")).map(text);
  const moves = () => rows("moves").map((r) => cells(r).slice(0, 3).join(" "));
  const topGames = () => $$(".dossier .top-games tbody tr");
  const caption = () => text($(".dossier .mini .caption"));
  const tree = async (act, games, what) => {
    act();
    await until(() => !dossier.treeLoading && dossier.tree?.total.games === games, what);
    await wait(50);
  };
  const ready = async (name) => {
    await until(() => title() === name && dossier.data?.name === name, "the dossier of " + name, 30000);
    await wait(50);
  };
  const closed = () => until(() => !dialog(), "the dossier closed");
  const listTab = (id) => $(`[role='tab'][data-tab='${id}']`);

  async function fromPlayersList(name) {
    listTab("player").click();
    await until(() => $(".names"), "the Players list");
    const input = $(".names .bar input");
    input.value = name;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    const row = () => $$(".names .rows .row").find((r) => text($(".cell", r)) === name);
    await until(row, name + " in the Players list");
    row().dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    await wait(50);
    const t0 = performance.now();
    button("Dossier", $(".names")).click();
    await ready(name);
    return performance.now() - t0;
  }

  try {
    await log("start");
    await db.createAt(OUT + "/dossier.chessdb");
    await db.importFrom(ROOT + "/testdata/pgn/dossier.pgn");
    await until(() => db.info?.games === 10 && db.info.index.upToDate, "10 games imported and indexed", 20000);

    // ---- Overview, from the Players list.
    await fromPlayersList("Tal, Mikhail");
    const all = await api.playerDossier(db.info.handle, "Tal, Mikhail", true);
    await log("Tal: " + JSON.stringify(all.dossier));
    const results = rows("results").map(cells);
    await log("results: " + JSON.stringify(results));
    same(results.length, 3, "rows of results");
    const [a, w, b] = results.map((r) => Number(r[1]));
    // The game against himself is left out; the unfinished one isn't in the score.
    same([a, w, b].join(" "), "8 5 3", "games in all, with White and with Black");
    same(results[0].slice(2, 6).join(" "), "79% 5 1 1", "score, won, drawn, lost");
    expect(rows("years").length === all.dossier.years.length, "a row per year");
    expect(rows("opponents").length === all.dossier.opponentCount, "a row per opponent");
    await shot("01-overview");

    // An opponent's dossier, and back.
    const opponent = all.dossier.opponents[0].name;
    button(opponent).click();
    await ready(opponent);
    await until(() => document.activeElement?.closest("[role='dialog']"), "the focus still in the dialog");
    button("Back to Tal, Mikhail").click();
    await ready("Tal, Mikhail");
    expect(!button("Back to Tal, Mikhail"), "no way back left");

    // ---- Openings: the dossier's own board; the main one stays.
    const mainFen = game.view.fen;
    await tree(() => button("Openings").click(), w, "his games with White");
    await log("White: " + moves().join(" | "));
    await shot("02-openings");
    const first = dossier.tree.moves[0];
    await tree(() => rows("moves")[0].querySelector("button.move").click(), first.games, "the games after " + first.san);
    expect(document.activeElement?.closest("[role='dialog']"), "the focus still in the dialog after a move");
    same($$(".dossier nav .step").length, 2, "Start and a move in the line:");
    same(game.view.fen, mainFen, "the main board still at");
    same(caption(), "The position of the moves above", "the mini board's caption");
    const second = dossier.tree.moves[0];
    await tree(() => dossier.play(second.uci), second.games, "the games after " + second.san);
    // A top game on the mini board, from where it reaches the position.
    topGames()[0].click();
    await until(() => dossier.mini, "a game on the mini board");
    same(dossier.mini.index, 2, "the game at half-move");
    key($(".dossier .top-games table"), "ArrowRight");
    await until(() => dossier.mini.index === 3, "the mini board a move on");
    await shot("03-openings-line");
    await tree(() => button("Start").click(), w, "back at the start");
    expect(!dossier.mini, "the mini board back at the position");
    await tree(() => button("With Black").click(), b, "his games with Black");
    await until(() => $(".dossier .mini .cg-wrap.orientation-black, .dossier .mini .orientation-black"), "the board seen from Black");
    await shot("04-openings-black");
    // Back to the colour shown before the other one is here.
    button("With White").click();
    button("With Black").click();
    await until(() => !dossier.treeLoading, "the tree");
    same(dossier.white, false, "With White, then With Black at once: White");
    // An opponent and back: still there.
    dossier.showOpponent(opponent);
    await ready(opponent);
    button("Back to Tal, Mikhail").click();
    await ready("Tal, Mikhail");
    await until(() => dossier.tree && !dossier.treeLoading, "his openings again");
    same([dossier.view, dossier.white, dossier.tree.total.games].join(" "), `openings false ${b}`, "back at");

    // ---- The list says the games changed, as it does several times a
    // second during an import: nothing blinks, and a real change is shown.
    topGames()[0].click();
    await until(() => dossier.mini, "a game on the mini board");
    let blank = 0;
    const watch = setInterval(() => (blank += !dossier.data || !dossier.tree || !dossier.mini || !dialog()), 5);
    for (let i = 0; i < 5; i++) {
      db.listVersion++;
      await wait(150);
    }
    const drawn = dossier.data.bestGames.at(-1).id;
    await api.setDeleted(db.info.handle, [drawn], true);
    db.listVersion++;
    await until(() => dossier.data.all.games === a - 1, "the dossier without the deleted game");
    await api.setDeleted(db.info.handle, [drawn], false);
    db.listVersion++;
    await until(() => dossier.data.all.games === a, "the dossier with it again");
    await wait(100);
    clearInterval(watch);
    same(blank, 0, "times it went blank or put the mini board back:");

    // ---- Best games: opened at the move shown, and the dossier goes on from there.
    button("Best games").click();
    await until(() => topGames().length === all.dossier.bestGames.length, "his best games");
    topGames()[0].click();
    await until(() => dossier.mini, "the best game on the mini board");
    for (let i = 0; i < 3; i++) key($(".dossier .top-games table"), "ArrowRight");
    await until(() => dossier.mini.index === 3, "three half-moves in");
    await shot("05-best-games");
    const best = all.dossier.bestGames[0];
    const at = dossier.mini.positions[3].fen;
    key($(".dossier .top-games table"), "Enter");
    await closed();
    await until(() => game.view?.source?.game === best.id && game.view.fen === at, "the game open at the move shown");

    // ---- From the game header, where it was.
    const headerName = () => $$("header .player").find((x) => text(x).startsWith("Tal, Mikhail"));
    await until(headerName, "the players' names in the header");
    headerName().click();
    await ready("Tal, Mikhail");
    same(dossier.view, "best", "the view it was left at:");
    // Escape works though the button pressed is gone.
    button("Openings").click();
    await tree(() => dossier.goTo(0), b, "still with Black");
    await tree(() => rows("moves")[0].querySelector("button.move").click(), dossier.tree.moves[0].games, "a move of his opponents");
    await until(() => document.activeElement?.closest("[role='dialog']"), "the focus in the dialog");
    key(document.activeElement, "Escape");
    await closed();

    // ---- Another window compacts: this one isn't told. The unrated opponent's
    // game goes, and every one after it has another id.
    await tree(() => headerName().click(), dossier.tree.total.games, "the dossier again");
    button("Best games").click();
    await until(() => topGames().length, "his best games");
    const label = (tr) => $$("td", tr).slice(0, 4).map(text).join(" ");
    const compact = async (id) => {
      await api.setDeleted(db.info.handle, [id], true);
      const done = await jobs.waitFor(await api.compactDb(db.info.handle));
      same(done.state, "done", "the compaction");
    };
    const byName = (g) => `${g.white} ${g.black}`;
    const strongest = dossier.data.bestGames[0];
    let compactions = dossier.data.compactions;
    await compact(dossier.data.bestGames.at(-1).id);
    same(dossier.data.compactions, compactions, "the dossier not told, at");
    topGames()[0].click();
    await until(() => dossier.data?.compactions > compactions, "the dossier made again on a click");
    expect(notices.current?.text.includes("compacted"), "it said why, got " + notices.current?.text);
    same(byName(dossier.data.bestGames[0]), byName(strongest), "the strongest win");
    expect(dossier.data.bestGames[0].id !== strongest.id, "its new id");
    expect(!dossier.mini && dossier.selected === null, "nothing selected any more");
    // Straight to opening it: refused, then right.
    compactions = dossier.data.compactions;
    await compact(dossier.data.years.length && dossier.data.bestGames.at(-1).id);
    topGames()[0].dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await until(() => dossier.data?.compactions > compactions, "the dossier made again on opening");
    expect(dialog(), "the dossier still open");
    await log("after compacting: " + topGames().map(label).join(" | "));
    // Closed on a selected game while it happens: gone when it's opened again.
    topGames()[0].click();
    await until(() => dossier.mini, "the game on the mini board");
    same(dossier.mini.title.includes("Keres"), true, "the game against Keres shown:");
    dossier.close();
    await closed();
    compactions = dossier.data.compactions;
    await compact(0);
    headerName().click();
    expect(dossier.settling, "what it had last time blocked at first");
    await until(() => !dossier.settling && dossier.data?.compactions > compactions, "the dossier made again");
    expect(!dossier.mini && dossier.selected === null, "its old selection gone");
    const top = topGames()[0];
    top.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await closed();
    same([game.view.headers.white, game.view.headers.black].join(" "), byName(strongest), "the game opened");

    // A name that isn't saved has no dossier.
    const headers = JSON.parse(JSON.stringify(game.view.headers));
    await game.setHeaders({ ...headers, white: "Somebody Else" });
    await until(() => $$("header .player").length === 1, "no button for the unsaved name");
    await game.undo();
    await until(() => $$("header .player").length === 2, "both again");

    // ---- From the game list's menu, then Show games.
    await db.refresh();
    listTab("games").click();
    await until(() => $(".list .viewport .row"), "the game list");
    $(".list .viewport .row").dispatchEvent(
      new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 400, clientY: 500 }),
    );
    const items = () => $$(".list ~ .menu .dossier, .menu button.dossier");
    await until(() => items().length === 2, "both players' dossiers in the menu");
    await shot("06-menu");
    const box = $(".menu").getBoundingClientRect();
    expect(box.bottom <= window.innerHeight, "the menu inside the window");
    // Not Tal: Show games lists his game against himself, which his dossier leaves out.
    const other = items().find((i) => !text(i).includes("Tal, Mikhail"));
    const who = text(other).replace("Dossier of ", "");
    other.click();
    await ready(who);
    const theirs = dossier.data.all.games;
    button("Show games").click();
    await closed();
    await until(() => db.info.filter && db.info.filter.count === theirs, "their games in the list");
    await db.clearFilter();

    // ---- A name the database doesn't have.
    dossier.show(db.info.handle, "Nobody, At All");
    await until(() => $(".dossier [role='alert']"), "an error in the dialog");
    expect(text($(".dossier [role='alert']")).startsWith("There is no player called “Nobody, At All”"),
      "it said why, got " + text($(".dossier [role='alert']")));
    dossier.close();
    await closed();

    // ---- Light.
    const theme = appearance.theme;
    appearance.theme = "light";
    dossier.show(db.info.handle, "Tal, Mikhail");
    await ready("Tal, Mikhail");
    await shot("07-overview-light");
    button("Openings").click();
    await until(() => dossier.tree, "the openings");
    await shot("08-openings-light");
    appearance.theme = theme;
    dossier.close();
    await closed();

    // ---- 1M games: the player with the most, by a job.
    if (BIG) {
      // With a dossier open during the import: it stays, and goes on following.
      dossier.show(db.info.handle, "Tal, Mikhail");
      await ready("Tal, Mikhail");
      button("Best games").click();
      await until(() => topGames().length, "his best games");
      topGames()[0].click();
      await until(() => dossier.mini, "a game on the mini board");
      let gone = 0;
      let updates = 0;
      let last = dossier.data;
      const during = setInterval(() => {
        gone += !dossier.data || !dossier.mini;
        if (dossier.data !== last) updates++;
        last = dossier.data;
      }, 5);
      expect(await db.importFrom(ROOT + "/testdata/large/lichess_1m.pgn"), "the 1M games imported");
      clearInterval(during);
      await log(`1M import with a dossier open: loaded again ${updates} times, blank ${gone} times`);
      same(gone, 0, "times it went blank during the import:");
      dossier.close();
      await closed();
      await until(() => db.info.index.upToDate, "the index", 300000);
      const list = await api.listNames(db.info.handle, "player", "", true, 1);
      const most = list.rows[0].name;
      let t0 = performance.now();
      dossier.show(db.info.handle, most);
      await ready(most);
      await log(`1M games, dossier of ${most} (${dossier.data.all.games} games): ${(performance.now() - t0).toFixed(0)} ms`);
      await shot("09-big-overview");
      // Looking again after a change, cancelled: what's there stays, and says so.
      const { playerDossier } = api;
      api.playerDossier = async (...args) => {
        const r = await playerDossier(...args);
        if (r.kind === "job") await api.cancelJob(r.job);
        return r;
      };
      const lost = dossier.data.bestGames[0].id;
      const before = dossier.data.all.games;
      await api.setDeleted(db.info.handle, [lost], true);
      db.listVersion++;
      await until(() => $(".dossier .outdated"), "a note that it may be out of date");
      same(dossier.data.all.games, before, "the games still shown");
      api.playerDossier = playerDossier;
      button("Update").click();
      await until(() => dossier.data.all.games === before - 1, "the dossier up to date");
      expect(!$(".dossier .outdated"), "the note gone");
      await api.setDeleted(db.info.handle, [lost], false);
      db.listVersion++;
      await until(() => dossier.data.all.games === before, "the game back");
      for (const label of ["Openings", "With Black", "With White"]) {
        t0 = performance.now();
        button(label).click();
        await until(() => dossier.tree && !dossier.treeLoading, "the tree");
        await log(`1M games, ${label}: ${(performance.now() - t0).toFixed(0)} ms`);
      }
      await shot("10-big-openings");
      dossier.close();
      await closed();
      // Closed at once: its job goes, and nothing is said about it.
      const other = (await api.listNames(db.info.handle, "player", "", true, 2)).rows[1].name;
      notices.current = null;
      dossier.show(db.info.handle, other);
      dossier.close();
      await wait(1000);
      expect(!jobs.running.some((j) => j.kind === "dossier"), "no dossier job left");
      expect(!notices.current, "no notice about it, got " + notices.current?.text);
    }

    await log("done");
  } catch (e) {
    await shot("failed");
    await log("FAILED: " + (e?.message ?? e) + "\n" + (e?.stack ?? ""));
  }
})();
