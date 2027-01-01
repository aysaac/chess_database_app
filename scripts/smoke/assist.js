// Smoke-test driver for ENG-10, assisted analysis. Needs Stockfish: run
// scripts/fetch-stockfish.sh first. It picks pieces up with mouse events of
// its own, which the board is told to trust.
//
// In an editor window (DB-07): the main window only opens it. What it checks
// is in the README's table.
(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.training) await wait(100);
  const { game, analysis, assist, api, appearance, invoke, notices, panels, ribbonButton, training } = window.__chessdb;
  game.confirmDiscard = async () => true;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const shot = async (name) => {
    await wait(500);
    await log("shot:" + name);
    await wait(1500);
  };
  const expect = (ok, what) => {
    if (!ok) throw new Error("expected " + what);
  };
  const until = async (cond, what, ms = 8000) => {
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

  /** A mouse event on the middle of a square, with White at the bottom. */
  const mouse = async (type, key) => {
    const board = document.querySelector(".board-square cg-board");
    const r = board.getBoundingClientRect();
    const clientX = r.left + ((key.charCodeAt(0) - 96.5) * r.width) / 8;
    const clientY = r.top + ((8.5 - Number(key[1])) * r.height) / 8;
    board.dispatchEvent(
      new MouseEvent(type, { bubbles: true, cancelable: true, clientX, clientY, buttons: type === "mouseup" ? 0 : 1 }),
    );
    await wait(100);
  };
  const press = (key) => mouse("mousedown", key);
  const drag = async (key) => {
    await mouse("mousemove", key);
    await mouse("mousemove", key);
  };
  const release = (key) => mouse("mouseup", key);
  /** The coloured squares: { f3: "great best" }. */
  const colours = () =>
    Object.fromEntries(
      [...document.querySelectorAll(".board-square cg-board square.assist")]
        // chessground hides the squares it has no use for, and keeps them.
        .filter((s) => s.style.display !== "none")
        .map((s) => [
        s.cgKey,
        [...s.classList].filter((c) => c.startsWith("assist-")).map((c) => c.slice(7)).join(" "),
      ]),
    );
  /** The colour of a square's outline as painted, not only its class. */
  const square = (key) =>
    [...document.querySelectorAll(".board-square cg-board square.assist")].find((s) => s.cgKey === key && s.style.display !== "none");
  const painted = (key) => {
    const line = getComputedStyle(square(key), "::after");
    return parseFloat(line.borderTopWidth) >= 2 ? line.borderTopColor : "transparent";
  };
  const selected = () => [...document.querySelectorAll(".board-square cg-board square.selected")].find((s) => s.style.display !== "none")?.cgKey;
  const keys = () => Object.keys(colours()).sort().join(" ");
  const scanned = (n) => until(() => assist.moves.size === n, `${n} moves scored, got ${assist.moves.size}`);

  try {
    // Without an engine, being on at first says nothing.
    const listEngines = api.listEngines;
    api.listEngines = async () => [];
    await wait(1000);
    analysis.engines = [];
    notices.current = null;
    await game.newGame();
    await game.play("d2", "d4");
    await wait(1000);
    expect(!notices.current && assist.moves.size === 0, "no complaint without an engine, got " + notices.current?.text);
    api.listEngines = listEngines;

    await game.newGame();
    game.orientation = "white";
    await until(() => window.__board, "the board");
    window.__board.state.trustAllEvents = true;
    // On at first, and off when it's turned off.
    expect(assist.on, "assisted analysis on at first");
    await scanned(20);
    ribbonButton("Assisted analysis").click();
    await until(() => !assist.on && assist.moves.size === 0, "off");
    await press("g1");
    await until(() => selected() === "g1", "the knight picked up, got " + selected());
    expect(keys() === "" && assist.moves.size === 0, "nothing coloured while it's off, got " + keys());
    await release("g1");

    // On, while a piece is selected: coloured once the scan is in.
    ribbonButton("Assisted analysis").click();
    await until(() => assist.on, "assisted analysis on");
    await scanned(20);
    expect(!analysis.status.running, "no main analysis needed");
    await until(() => keys() === "f3 h3", "the selected knight's squares coloured, got " + keys());
    await log("knight: " + JSON.stringify(colours()));
    expect(colours().f3.startsWith("great") || colours().f3.startsWith("good"), "Nf3 green");

    // Dragging a move plays it, and the colours go.
    await press("e2");
    await until(() => keys() === "e3 e4", "the pawn's squares, got " + keys());
    await drag("e4");
    expect(keys() === "e3 e4", "still coloured while it's dragged");
    await release("e4");
    await until(() => game.view.fen.startsWith("rnbqkbnr/pppppppp/8/8/4P3"), "e4 played, got " + game.view.fen);
    await until(() => keys() === "", "no colours once it's put down, got " + keys());

    // A mate, and blunders. White's queen is attacked by nothing here.
    await game.newGame("r1bqkbnr/pppp1ppp/2n5/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4");
    await until(() => assist.moves.get("h5f7")?.grade === "mate", "Qxf7# a mate");
    await press("h5");
    await until(() => colours().f7 === "mate best", "f7 marked as the mate, got " + JSON.stringify(colours()));
    await until(() => colours().h7 === "blunder", "Qxh7 a blunder, got " + colours().h7);
    // f7, h7 and e5 are captures, whose squares have a style of their own.
    const clear = Object.keys(colours()).filter((k) => /^rgba\(0, 0, 0, 0\)$|^transparent$/.test(painted(k)));
    expect(clear.length === 0, "every square painted, not " + clear);
    const filled = Object.keys(colours()).filter((k) => getComputedStyle(square(k)).backgroundImage !== "none");
    expect(filled.length === 0, "only outlines, no dots or capture rings on " + filled);
    expect(painted("f7") !== painted("h7") && painted("h7") === painted("g4"), "a mate unlike a blunder, captures like other moves");
    await log("queen: " + JSON.stringify(colours()));
    appearance.theme = "dark";
    await shot("a01-queen-dark");
    appearance.theme = "light";
    await shot("a02-queen-light");
    await release("h5");

    // A middlegame with every grade, in both modes.
    await game.newGame("r1bq1rk1/pp2bppp/2n1pn2/3p4/2PP4/2N2N2/PP2BPPP/R1BQ1RK1 w - - 0 9");
    await until(() => assist.moves.size === 35, "35 moves scored");
    await press("f3");
    await until(() => keys() === "d2 e1 e5 g5 h4", "the knight's squares, got " + keys());
    await log("middlegame knight: " + JSON.stringify(colours()));
    await shot("a03-knight-light");
    appearance.theme = "dark";
    await shot("a04-knight-dark");
    await release("f3");

    // The engine's lines decide, at whatever depth they are.
    await analysis.start();
    await until(() => analysis.current?.lines.length === 3, "three engine lines");
    const top = analysis.current.lines[0];
    const first = analysis.current.lines.map((l) => l.moves[0].uci);
    await log(`engine depth ${top.depth}: ${first.join(" ")}`);
    expect(assist.moves.get(first[0]).best, "the engine's first move the best one, " + first[0]);
    // The engine goes on while this reads, so compare one moment's.
    const bests = [...assist.moves].filter(([, m]) => m.best).map(([uci]) => uci);
    expect(bests.length === 1, "one best move, got " + bests);
    expect(bests[0] === analysis.current.lines[0].moves[0].uci, "it's the engine's first, got " + bests);
    await analysis.stop();

    // Castling (on the rook too) and a promotion.
    await game.newGame("4k3/P7/8/8/8/8/8/4K2R w K - 0 1");
    await until(() => assist.moves.has("e1g1") && assist.moves.has("a7a8q"), "castling and the promotion scored");
    await press("e1");
    await until(() => colours().g1 && colours().g1 === colours().h1, "castling on g1 and h1, got " + JSON.stringify(colours()));
    await release("e1");
    await press("a7");
    await until(() => /^(mate|great)/.test(colours().a8), "a8 good (it mates), got " + JSON.stringify(colours()));
    await release("a7");

    // None while a game is trained.
    await game.newGame();
    await game.play("e2", "e4");
    await game.step("back");
    await scanned(20);
    const before = panels.isShowing("training");
    expect(!before, "the training tab hidden");
    panels.reveal("training");
    await wait(1500);
    if (!training.active) await log("training didn't start by itself (a game being entered): not checked");
    else expect(assist.moves.size === 0, "nothing graded in a training");
    panels.reveal("notation");
    await until(() => !training.active && !ribbonButton("Assisted analysis").disabled, "the training hidden again");

    // Off.
    ribbonButton("Assisted analysis").click();
    await until(() => !assist.on && assist.moves.size === 0, "off");
    await press("d2");
    expect(keys() === "", "no colours once it's off");
    await release("d2");
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)) + (e?.stack ? "\n" + e.stack : ""));
  }
})();
