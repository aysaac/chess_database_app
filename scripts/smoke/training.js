// Smoke-test driver for replay training (TRN-03), with Stockfish (run
// scripts/fetch-stockfish.sh first), on testdata/pgn/training.pgn: Morphy's
// opera game and a small repertoire. In an editor window (DB-07): the main
// window only opens it.
//
// Starting by itself, a game being entered, the radar board in the opening, the game's
// move, another good move, a blunder with its refutation, trying again,
// hints up to the marked squares, the covers over panels that would give
// moves away, the arrow keys, analysis on the board and in the head, saving
// guesses and undoing it, reading, the summary, the repertoire's lines, and
// light mode.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.training) await wait(100);
  const { db, game, analysis, api, invoke, panels, training, appearance, prefs } = window.__chessdb;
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
  const click = async (name) => {
    expect(button(name) && !button(name).disabled, "a button to click: " + name);
    button(name).click();
    await wait(150);
  };
  const key = (k) => document.body.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true }));
  const s = () => training.state;
  const myTurn = () => until(() => s()?.yourTurn && !training.busy && s().cursor === game.view.cursor, "a move to guess", 8000);
  /** Pieces on the main board's squares, as chessground draws them. */
  const pieces = () => document.querySelectorAll(".board-square piece:not(.ghost)").length;
  const marks = () => document.querySelectorAll(".board-square svg.cg-shapes circle").length;
  const play = async (uci) => {
    await myTurn();
    await game.playUci(uci);
    return s().feedback;
  };

  try {
    await log("start");
    await db.createAt(OUT + "/training.chessdb");
    await db.importFrom(ROOT + "/testdata/pgn/training.pgn");
    await analysis.loadEngines();
    expect(analysis.engines.some((e) => e.name.startsWith("Stockfish")), "Stockfish detected");

    // ---- Before a game; one being entered isn't guessed.
    panels.show("training");
    await until(() => text().includes("Open a game to guess its moves"), "nothing to train without a game");
    await game.playUci("e2e4");
    await until(() => text().includes("You're entering this game's moves"), "a game being entered");
    await game.playUci("e7e5");
    expect(!training.active && game.view.cursorPath.length === 2, "the board enters moves as always");
    await game.open(db.info.handle, 0, 0);

    // ---- The opening: the radar board, the game's move, the reply.
    await until(() => s()?.yourTurn, "training started by itself", 15000);
    expect(text().includes("Morphy, Paul") && !text().includes("1–0"), "the players, without the result");
    const evalBar = () => getComputedStyle($(".eval-bar [role='meter']")).visibility;
    expect(evalBar() === "hidden" && !panel().querySelector("[role='meter']"), "no evaluation bar");
    expect(s().options.white && !s().options.black && game.orientation === "white", "the winner's side");
    expect(s().engine?.startsWith("Stockfish"), "the engine that judges: " + s().engineError);
    expect(s().inTheory && training.radarOn && panel().querySelector(".board.chessboard piece"), "the radar board");
    await until(() => s().eval, "an evaluation", 8000);
    let f = await play("e2e4");
    expect(f.verdict === "game" && s().score.points === 10, "e4 is the game's move: " + JSON.stringify(f));
    await myTurn();
    expect(game.view.fen.startsWith("rnbqkbnr/pppp1ppp/8/4p3/4P3"), "Black's reply played");
    // The ribbon while guessing: no threats, no pickers in the covered notation; the engine can still be stopped.
    const rb = window.__chessdb.ribbonButton;
    expect(!rb("Analyze").disabled && rb("Show threat").disabled, "Analyze on, Show threat off");
    expect(rb("Medals…").disabled && rb("Marks…").disabled && rb("Text after move").disabled, "no annotating");
    expect(!rb("Get a hint").disabled || !s().moreHints, "a hint to ask for");
    await shot("t02-opening");

    // ---- Another good move: its evaluation, then the game's move.
    f = await play("b1c3");
    expect(f.verdict === "good" && f.points === 10 && f.game.san === "Nf3", "Nc3 is fine: " + JSON.stringify(f));
    expect(f.yours.eval && f.game.eval && f.best?.eval, "three evaluations");
    expect(game.view.cursorPath.length === 3, "the game's move on the board");
    for (const m of ["d2d4", "d4e5"]) await play(m);
    await play("d1f3");
    await play("f1c4");
    await myTurn();

    // ---- A blunder: the board goes back, the refutation, no answer yet.
    const at = game.view.cursor;
    f = await play("f3f6");
    expect(f.verdict === "blunder" && f.points === 0 && !f.game && !f.best, "Qxf6 is a blunder: " + JSON.stringify(f));
    expect(s().retry && game.view.cursor === at && f.refutation.length, "another try, with the refutation");
    expect(text().includes("Still to find") && !text().includes("♕b3"), "the game's move isn't given away");
    await wait(300);
    expect($(".board-square svg.cg-shapes line, .board-square svg.cg-custom-svgs line") , "the mistake as an arrow");
    await shot("t03-blunder");

    // ---- Hints: more each time, the last two on the board.
    const before = s().score.points;
    for (let i = 0; i < 6 && s().moreHints; i++) {
      await until(() => !button("Hint").disabled, "the hint button");
      await training.hint();
    }
    expect(s().hints.length >= 3 && s().hintSquares.length === 2, "all hints: " + JSON.stringify(s().hints));
    await until(() => marks() >= 2, "the squares marked, got " + marks());
    expect(s().score.points === before, "hints cost nothing");
    await shot("t04-hints");
    f = await play("f3b3");
    expect(f.verdict === "game" && s().score.points === before, "the right move after a mistake, no points");
    await myTurn();

    // ---- Panels that would show the moves are covered, until asked.
    panels.move("notation", { kind: "side", side: "left", slot: 0 });
    await analysis.start();
    await until(() => document.querySelectorAll(".covered").length === 2, "the notation and the engine's lines covered");
    expect(!$("[data-notation] [data-node]"), "no moves in the page");
    await shot("t05-covered");
    await analysis.stop();
    panels.reset();
    panels.show("training");
    await myTurn();

    // ---- The arrow keys: back to the last guess, forward without a picker.
    const here = game.view.cursorPath.length;
    key("ArrowLeft");
    await until(() => game.view.cursorPath.length === here - 2, "← goes to the guess before");
    key("ArrowRight");
    await until(() => game.view.cursorPath.length > here - 2 && !game.branch, "→ steps, with no picker");
    await until(() => game.view.cursorPath.length === here, "and Black replies");
    await myTurn();

    // ---- Analysis on the board, then calculation with it standing still.
    const notation = JSON.stringify(game.notation);
    await click("Analyse");
    await until(() => training.board && !training.board.frozen, "the analysis board");
    await game.playUci("c4f7");
    await game.playUci("e7f7");
    expect(s().lines.length === 2 && training.board.fen.startsWith("rn2kb1r/ppp2qpp"), "two moves tried: " + training.board.fen);
    await click("Analyse");
    await until(() => !training.board && s().yourTurn, "back to the guess");
    await click("Calculate");
    await until(() => training.board?.frozen, "the calculation board");
    const drawn = pieces();
    for (const sq of ["b3", "b7", "e7", "b4", "b7", "b4"]) {
      training.clickSquare(sq);
      await wait(400);
    }
    expect(s().lines.length === 2 && s().lines[0].variations.length === 1, "a variation beside the first: " + JSON.stringify(s().lines));
    expect(pieces() === drawn, "the pieces stay put");
    await shot("t06-calculation");
    await click("Show the position");
    await until(() => pieces() < drawn, "the position it leads to");
    await click("Hide the position");
    key("ArrowLeft");
    await until(() => s().lineCursor !== 0 && s().board.turn === "white", "← steps in the line");
    await click("Back to training");
    await myTurn();
    expect(JSON.stringify(game.notation) === notation && !game.view.dirty, "the game is untouched");

    // ---- To the end; the last moves are tactics.
    for (const m of ["b1c3", "c1g5", "c3b5", "c4b5", "e1c1", "d1d7", "h1d1", "b5d7", "b3b8"]) {
      f = await play(m);
      expect(f.verdict === "game", m + ": " + JSON.stringify(f));
    }
    await play("d1d8");
    await until(() => s().finished, "the end of the game");
    const score = s().score;
    await log("score " + JSON.stringify(score));
    expect(score.max === 170 && score.points === 160 && score.found === 15 && score.losing === 1, "the score");
    expect(score.tactical >= 1 && score.tacticalFound <= score.tactical, "tactical moments");
    expect(text().includes("Finished: 1–0") && text().includes("Look at again"), "the summary");
    await shot("t07-summary");

    // ---- Guesses and lines into the notation, and out again.
    await click("Put guesses in the notation");
    await until(() => game.view.dirty, "the game changed");
    const pgn = await api.gamePgn(game.session);
    expect(/Qxf6 \$4 \{Guessed in training/.test(pgn.replace(/\s+/g, " ")) && pgn.includes("Two threats at once"), "saved:\n" + pgn);
    panels.show("notation");
    await until(() => $("#panel-notation [data-node]"), "the notation");
    expect(evalBar() === "visible", "the evaluation bar back with another tab");
    await shot("t08-saved");
    await game.undo();
    expect(!game.view.dirty, "one undo takes it out");
    panels.show("training");

    // ---- Reading, in light mode.
    await click("Read");
    await game.step("start");
    await until(() => text().includes("Played in a box at the opera"), "the opening comment");
    for (let i = 0; i < 6; i++) await game.step("forward");
    await until(() => text().includes("A weak move already"), "a move's comment");
    const theme = appearance.theme;
    prefs.set("theme", "light");
    document.documentElement.dataset.theme = "light";
    await shot("t09-reading-light");
    document.documentElement.dataset.theme = "dark";
    prefs.set("theme", theme ?? "system");

    // ---- A repertoire: Black's moves, each of White's second moves.
    await game.open(db.info.handle, 1, 1);
    await until(() => s()?.guesses.length === 0 && s().yourTurn, "the second game's own training", 15000);
    await training.setOptions({ black: true });
    await training.setOptions({ white: false, repertoire: true });
    await click("Start again");
    await until(() => s()?.yourTurn, "White's first move played", 15000);
    expect(game.orientation === "black" &&  s().progress.total === 14, "from Black's side, 14 moves: " + JSON.stringify(s().progress));
    const replies = { "Nc3": ["b8c6", "g7g6", "f8g7"], "c3": ["g8f6", "f6d5"], "Nf3": ["d7d6"] };
    const lines = [];
    // A move outside it goes back for another try, without the right one.
    const start = game.view.cursor;
    f = await play("e7e5");
    expect(f.verdict === "offRepertoire" && s().retry && game.view.cursor === start && !f.game && !f.best,
      "e5 isn't in it: " + JSON.stringify(f));
    await until(() => text().includes("isn't in your repertoire. Try again.") && !text().includes("c5"), "another try: " + text());
    await shot("t10-off-repertoire");
    // Nor after stepping away from it.
    key("ArrowLeft");
    await until(() => s().cursor === 0 && !s().retry, "back at the start");
    expect(text().includes("Still to find") && !text().includes("c5"), "the answer still hidden: " + text());
    for (let i = 0; i < 3; i++) {
      await play("c7c5");
      await myTurn();
      const second = game.view.fen.includes("/2N5/PPPP1PPP") ? "Nc3" : game.view.fen.includes("/2P5/PP1P1PPP") ? "c3" : "Nf3";
      lines.push(second);
      for (const m of replies[second]) expect((await play(m)).verdict === "game", second + " " + m);
      await until(() => s().finished, "the end of the line");
      if (i < 2) await click("Next line");
    }
    expect(new Set(lines).size === 3 && lines[0] === "Nc3", "every line, the longest first: " + lines);
    expect(s().progress.seen === 14, "all trained: " + JSON.stringify(s().progress));
    await shot("t11-repertoire");

    // ---- A game standing at its end is guessed from the start.
    panels.show("notation");
    await game.open(db.info.handle, 0, 0);
    await game.stepGame("end");
    panels.show("training");
    await until(() => s()?.yourTurn && game.view.cursorPath.length === 0, "from the start", 15000);
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.stack ?? JSON.stringify(e)) + " " + (e?.message ?? ""));
  }
})();
