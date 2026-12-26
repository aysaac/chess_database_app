// Smoke-test driver for replay training (TRN-03) when other things happen
// at the same time, with Stockfish, on testdata/pgn/training.pgn; the
// training itself is in training.js. In an editor window (DB-07).
//
// Entering two games in turns, the arrow keys on a checkbox, typing a move
// after leaving an analysis open, another game's tab while a guess is
// compared, games closed while the engine works, an undo while a good guess
// still shows, impatient clicks on Hint, an open next-move picker, a game
// pasted over a trained one, an engine added later.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.training) await wait(100);
  const { db, game, analysis, api, invoke, panels, training, notices } = window.__chessdb;
  game.confirmDiscard = async () => true;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const expect = (ok, what) => {
    if (!ok) throw new Error("expected " + what);
  };
  const until = async (cond, what, ms = 6000) => {
    const end = performance.now() + ms;
    while (!cond() && performance.now() < end) await wait(50);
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

  const $ = (s) => document.querySelector(s);
  const panel = () => $("#panel-training");
  const text = () => panel().innerText;
  const button = (name) =>
    [...panel().querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent.trim()) === name);
  const key = (k, on = document.body) => on.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true }));
  const s = () => training.state;
  const myTurn = () => until(() => s()?.yourTurn && !training.busy && s().cursor === game.view.cursor, "a move to guess", 8000);
  /** Pieces on the main board's squares, as chessground draws them. */
  const pieces = () => document.querySelectorAll(".board-square piece:not(.ghost)").length;
  const play = async (uci) => {
    await myTurn();
    await game.playUci(uci);
    return s().feedback;
  };
  const fresh = async (row) => {
    for (const t of [...game.tabs]) await game.closeTab(t.session);
    await game.open(db.info.handle, row, row);
    await until(() => s()?.yourTurn && s().eval, "game " + row + " trained", 15000);
  };

  try {
    await log("start");
    await db.createAt(OUT + "/training-edges.chessdb");
    await db.importFrom(ROOT + "/testdata/pgn/training.pgn");
    await analysis.loadEngines();
    expect(analysis.engines.length, "an engine detected");
    panels.show("training");

    // ---- A game being entered stays one after a look at another tab.
    await game.playUci("e2e4");
    await game.playUci("e7e5");
    await until(() => training.entering === game.session, "a game being entered");
    const entered = game.session;
    await game.newGame(null, "tab");
    await wait(300);
    await game.activate(entered);
    await wait(1500);
    expect(training.entering === entered && !s() && game.view.cursorPath.length === 2, "still being entered");

    // ---- The arrow keys with the focus on an option.
    await fresh(0);
    await play("e2e4");
    await myTurn();
    const box = panel().querySelectorAll("input")[2];
    box.focus();
    key("ArrowLeft", box);
    await until(() => game.view.cursorPath.length === 0, "← steps back with the focus on a checkbox");
    box.blur();
    await myTurn();

    // ---- An analysis left open doesn't change what can be typed elsewhere.
    await training.toggleMode("analysis");
    await game.playUci("b1c3");
    const typed = async () => {
      game.typing = "a";
      await until(() => $("[aria-label='Move']"), "the move entry");
      await wait(300);
      const shown = [...document.querySelectorAll(".candidates button")].map((b) => b.textContent.trim());
      game.typing = null;
      return shown.join();
    };
    expect((await typed()) === "a5,a6", "Black's moves in the analysis, got " + (await typed()));
    panels.show("notation");
    expect((await typed()) === "a3,a4", "White's moves in the game, got " + (await typed()));
    panels.show("training");
    await training.toggleMode("analysis");
    await myTurn();

    // ---- Another game's tab while a guess is compared, and back.
    const a = game.session;
    for (const m of ["e2e4", "g1f3", "d2d4", "d4e5"]) await play(m);
    await myTurn();
    const drawn = game.view.fen.split(" ")[0].replace(/[^a-z]/gi, "").length;
    expect(drawn < 32, "a capture played");
    await game.open(db.info.handle, 1, 1, "tab");
    await until(() => s()?.yourTurn && s().eval, "the second game", 15000);
    const b = game.session;
    await game.activate(a);
    await until(() => pieces() === drawn, "the first game's board");
    const comparing = game.playUci("b1c3");
    await wait(100);
    expect(training.busy, "comparing");
    await game.activate(b);
    await until(() => pieces() === 32, "the second game's board at once, got " + pieces(), 400);
    expect(!training.busy && training.canMove, "and it can be played");
    await game.activate(a);
    await until(() => pieces() === drawn, "the first game's again", 400);
    await comparing;
    await myTurn();

    // ---- Games closed while the engine works say nothing.
    notices.current = null;
    await game.activate(b);
    await myTurn();
    const lost = game.playUci("a2a3");
    await wait(100);
    await game.closeTab(b);
    await lost;
    for (const row of [0, 1, 0, 1]) {
      await game.open(db.info.handle, row, row, "replace");
      await wait(60);
    }
    await until(() => s()?.yourTurn && s().eval, "the last one trained", 15000);
    expect(!notices.current, "no message, got " + notices.current?.text);

    // ---- An undo while another good move still shows.
    await fresh(0);
    await api.toggleNag(game.session, 1, 1);
    await game.refresh();
    await myTurn();
    await until(() => s().eval, "an evaluation", 8000);
    const good = game.playUci("d2d4");
    await until(() => s().feedback?.verdict === "good", "d4 is good", 8000);
    await game.undo();
    await good;
    const real = await api.gameView(game.session);
    expect(game.view.cursor === real.cursor && game.view.dirty === real.dirty && !real.dirty,
      "the game as it is: " + JSON.stringify([game.view.cursor, real.cursor, game.view.dirty, real.dirty]));

    // ---- Three clicks on Hint while the engine thinks are one hint.
    await game.stepGame("start");
    await training.restart();
    await play("e2e4");
    await myTurn();
    for (let i = 0; i < 3; i++) button("Hint").click();
    await until(() => !training.hinting && s().hints.length, "a hint", 8000);
    await wait(500);
    expect(s().hints.length === 1, "one hint, got " + JSON.stringify(s().hints));

    // ---- An open next-move picker closes.
    panels.show("notation");
    const before7 = game.notation.moves[12];
    await game.goto(before7.parent ?? game.notation.moves[11].id);
    game.forward();
    await until(() => game.branch?.length > 1, "the next moves offered");
    panels.show("training");
    await until(() => !game.branch, "the picker closed");

    // ---- A game pasted over a trained one is trained itself.
    await fresh(0);
    const session = game.session;
    await game.pasteGame('[White "A"]\n[Black "B"]\n[Result "1-0"]\n\n1. c4 c5 2. g3 1-0');
    expect(game.session === session, "in the same tab");
    await until(() => s()?.yourTurn && s().fen === game.view.fen && s().guesses.length === 0, "the pasted game trained", 15000);
    expect((await play("c2c4")).verdict === "game", "its first move");

    // ---- An engine removed, and one added while the tab shows.
    const path = analysis.engines[0].path;
    for (const e of [...analysis.engines]) await analysis.remove(e.id);
    await until(() => !s().engine && text().includes("Add one under Engines"), "no engine", 8000);
    await analysis.add(path);
    await until(() => s().engine && !text().includes("Add one under Engines"), "the new engine", 15000);
    await training.restart();
    await myTurn();
    expect((await play("e2e4")).verdict === "good", "and it judges");
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.stack ?? JSON.stringify(e)) + " " + (e?.message ?? ""));
  }
})();
