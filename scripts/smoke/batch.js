// Smoke-test driver for ANL-03, analysing many games in the background. It
// uses the toy engine, never Stockfish: build it first with
// `cargo build -p chess-engine --bins`. See scripts/smoke/run.sh for the
// placeholders.
//
// The board is an editor's (DB-07): the main window is the library, so
// there the driver only opens an editor window, which runs the same script.
// On the 56 games of testdata/pgn/reference.pgn: the list menu's "Analyse
// 3 games…" with the selection chosen, its evaluations stored and shown in
// the tab that has one of the games open (marks and better lines are in
// the Rust tests: these games have no blunders);
// the ribbon's "Analyse games…" with the filter and with all games; the
// engine pane's analysis stopped by the start, and the batch paused while
// it's on again and going on after; Cancel in the status bar keeping the
// games done; the rest with "Skip games…"; one batch at a time and no
// compaction meanwhile. Shots of the dialog in dark and light and of the
// status bar.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { db, game, jobs, analysis, appearance, notices, api, invoke } = window.__chessdb;
  // A native dialog would open on the user's screen: never ask about
  // unsaved changes.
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
  const until = async (cond, what, ms = 10000) => {
    const end = performance.now() + ms;
    while (!(await cond()) && performance.now() < end) await wait(30);
    expect(await cond(), what);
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

  const dialog = () => document.querySelector('[role="dialog"][aria-label="Analyse games"]');
  const labelled = (text) => [...dialog().querySelectorAll("label")].find((l) => l.textContent.includes(text));
  const set = (el, value) => {
    el.value = value;
    el.dispatchEvent(new Event(el.tagName === "SELECT" ? "change" : "input", { bubbles: true }));
  };
  const button = (root, text) => [...root.querySelectorAll("button")].find((b) => b.textContent.trim() === text);
  const running = () => jobs.running.find((j) => j.kind === "batch");
  const footer = () => document.querySelector("footer .jobs").textContent.replace(/\s+/g, " ").trim();
  const rows = () => [...document.querySelectorAll(".row[role='row']:not(.head)")];
  const ribbon = () => document.querySelector('.ribbon > .groups button[aria-label="Analyse games…"]');
  const openDialog = async () => {
    // Narrow: the Database group may be a dropdown.
    if (!ribbon()) document.querySelector('.ribbon > .groups [data-group="database"] button').click();
    await until(ribbon, "Analyse games… in the ribbon");
    ribbon().click();
    await until(dialog, "the dialog");
  };
  const start = async () => {
    await wait(50);
    button(dialog(), "Start analysis").click();
    await until(() => !dialog(), "the dialog closed; " + (notices.current?.text ?? ""));
  };
  const finished = () => until(() => !running(), "the batch done", 60000);
  /** How many moves of the first `n` games have no evaluation, by game. */
  const missing = async (n) => {
    const out = [];
    for (let id = 0; id < n; id++) {
      const view = await api.openGame(db.info.handle, id);
      out.push(view.notation.moves.filter((m) => m.eval === null).length);
      await api.closeSession(view.session);
    }
    return out;
  };

  try {
    await log("start");
    await db.createAt(OUT + "/batch.chessdb");
    await db.importFrom(ROOT + "/testdata/pgn/reference.pgn");
    const total = db.info.games;
    expect(total === 56, "56 games, got " + total);

    // Only the toy engine, so nothing here can start Stockfish. It's added
    // first: with an empty list the app looks for Stockfish again.
    await until(() => analysis.engines.length || !analysis.loadingEngines, "the engines looked for");
    const exe = navigator.userAgent.includes("Windows") ? ".exe" : "";
    const fake = (await api.addEngine(ROOT + "/target/debug/fake-uci" + exe)).find((e) => e.name.startsWith("Fake"));
    for (const e of await api.listEngines()) if (e.id !== fake.id) await api.removeEngine(e.id);
    await analysis.loadEngines();
    expect(analysis.engines.length === 1 && analysis.defaultEngine.name.startsWith("Fake"), "the toy engine, got " + JSON.stringify(analysis.engines.map((e) => e.name)));

    // The list's menu, on three selected games, one of them open in a tab.
    await until(() => rows().length > 5, "the games in the list");
    await game.open(db.info.handle, 1);
    expect(game.notation.moves.every((m) => m.eval === null), "no evaluations yet");
    const row = rows()[0];
    const at = row.getBoundingClientRect();
    const press = (el, mods = {}) => {
      const r = el.getBoundingClientRect();
      for (const type of ["pointerdown", "pointerup"])
        el.dispatchEvent(new PointerEvent(type, {
          bubbles: true, cancelable: true, pointerId: 1, isPrimary: true, button: 0,
          buttons: type === "pointerup" ? 0 : 1, clientX: r.left + 60, clientY: r.top + 8, ...mods,
        }));
    };
    press(row);
    await wait(80);
    press(rows()[2], { shiftKey: true });
    await wait(80);
    row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: at.left + 60, clientY: at.top + 8 }));
    await until(() => document.querySelector(".menu"), "the list's menu");
    const item = [...document.querySelectorAll(".menu [role='menuitem']")].find((b) => b.textContent.includes("Analyse"));
    expect(item?.textContent.trim() === "Analyse 3 games…", "Analyse 3 games…, got " + item?.textContent);
    await shot("b01-menu");
    item.click();
    await until(dialog, "the dialog");
    expect(labelled("The 3 selected games").querySelector("input").checked, "the selection chosen");
    expect(labelled("All 56 games"), "all games on offer");
    expect(labelled("Threads").querySelector("input").value === "1", "one thread by default");
    expect(labelled("Skip games").querySelector("input").checked, "skipping games with evaluations by default");
    expect(!labelled("Mark inaccuracies").querySelector("input").checked, "marks only when asked for");
    labelled("Mark inaccuracies").querySelector("input").click();
    appearance.theme = "dark";
    await shot("b02-dialog-dark");
    appearance.theme = "light";
    await shot("b03-dialog-light");
    appearance.theme = "dark";
    await start();
    await until(() => notices.current?.text.startsWith("Analysed 3 games"), "the notice, got " + notices.current?.text);
    expect((await missing(4)).map((n) => n > 0).join() === "false,false,false,true", "the three games evaluated only");
    await until(() => game.notation.moves.every((m) => m.eval !== null), "the open tab shows them");
    expect(!game.view.dirty, "with nothing to save");
    await shot("b04-stored");

    // Slower from here on, to see it run.
    await analysis.setOptions(fake.id, [["Delay", "15"]]);

    // The list's filter, from the ribbon. The engine pane runs: it stops.
    await db.quickFilter("a");
    await until(() => db.info.filter, "a filter");
    await db.clearFilter();
    await analysis.start();
    expect(analysis.status.running, "the engine pane's analysis on");
    await openDialog();
    expect(!labelled("selected"), "no selection from the ribbon");
    expect(labelled("Mark inaccuracies").querySelector("input").checked, "the choices remembered");
    set(labelled("Search").querySelector("select"), "d14");
    await start();
    await until(() => running()?.total === total - 3, "the 53 games left to do, got " + running()?.total);
    await until(() => !analysis.status.running, "the pane shows its analysis stopped");
    expect(!(await api.analysisStatus()).running, "and it is");
    await until(() => running()?.done >= 2, "two games done");
    await until(() => /a minute|an hour/.test(footer()), "the pace in the status bar, got " + footer());
    await shot("b05-running");
    await log(footer());

    // One at a time, and no compaction under it.
    const refused = async (f) => {
      try {
        await f();
      } catch (e) {
        return e.message;
      }
      return "";
    };
    const options = { engine: null, movetimeMs: 100, depth: null, threads: 1, skipEvaluated: true, markMistakes: false };
    expect((await refused(() => api.analyseGames(db.info.handle, { kind: "all" }, options))).includes("already"), "a second batch refused");
    expect((await refused(() => api.compactDb(db.info.handle))).includes("being analysed"), "a compaction refused");

    // The engine pane again: the batch waits, then goes on.
    await analysis.start();
    await until(() => footer().includes("paused"), "the batch paused, got " + footer());
    const held = running().done;
    await wait(1500);
    expect(running().done === held && analysis.status.running, "nothing analysed meanwhile");
    await shot("b06-paused");
    await analysis.stop();
    await until(() => running()?.done > held, "the batch going on");

    // Cancel in the status bar keeps what's done.
    button(document.querySelector("footer .jobs"), "Cancel").click();
    await finished();
    const said = notices.current?.text ?? "";
    const kept = Number(/the (\d+) games analysed are stored/.exec(said)?.[1]);
    expect(kept > held - 1 && kept < total - 3, "the games kept, got " + said);
    const left = (await missing(total)).filter((n) => n > 0).length;
    expect(left === total - 3 - kept, `${total - 3 - kept} games without evaluations, got ${left}`);
    await shot("b07-cancelled");

    // The rest, fast, with a filter: only its games.
    await analysis.setOptions(fake.id, [["Delay", "0"]]);
    await db.search({ result: "decisive" });
    await until(() => db.info.filter, "a filter");
    const inFilter = db.info.filter.count;
    await openDialog();
    expect(labelled(`${inFilter} game`).querySelector("input").checked, "the filter's games chosen");
    button(dialog(), "Cancel").click();
    await db.clearFilter();
    await openDialog();
    await start();
    await finished();
    await until(() => notices.current?.text.startsWith(`Analysed ${left} game`), "the rest analysed, got " + notices.current?.text);
    expect((await missing(total)).every((n) => n === 0), "an evaluation on every move of every game");
    await log(notices.current.text);
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)) + (e?.stack ? "\n" + e.stack : ""));
  }
})();
