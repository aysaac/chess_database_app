// Smoke-test driver for ENG-06, the hover preview of engine lines. Needs
// Stockfish: run scripts/fetch-stockfish.sh first. Runs in an editor window
// (DB-07); in the library window it only opens one.
//
// With the engine analysing the start position, the pointer over a move of
// the first line shows a small board of the position after that move (a
// piece placement that differs from the main board's, with the move's two
// squares marked), without moving the main board; the preview is inside the
// window, follows the pointer to another move, goes when the pointer leaves,
// on Escape and when the board moves, shows on keyboard focus too, and works
// in light mode. Shots in dark and light mode.
(async () => {
  const OUT = "__OUT__";
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { db, game, analysis, appearance, api, invoke } = window.__chessdb;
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
  const until = async (cond, what, ms = 8000) => {
    const end = performance.now() + ms;
    while (!(await cond()) && performance.now() < end) await wait(50);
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

  const moves = () => [...document.querySelectorAll("section.analysis ol li:first-child .pvmove")];
  const preview = () => document.querySelector("[data-pv-preview]");
  const pieces = (root) =>
    [...root.querySelectorAll("piece")]
      .map((p) => `${p.className}@${p.style.transform}`)
      .sort()
      .join("|");
  const fire = (el, type) => el.dispatchEvent(new PointerEvent(type, { bubbles: false, pointerType: "mouse" }));

  try {
    await log("start");
    await db.createAt(OUT + "/pv.chessdb");
    await analysis.loadEngines();
    expect(analysis.engines.some((e) => e.name.startsWith("Stockfish")), "Stockfish detected");
    await game.newGame();
    await analysis.start();
    await until(
      () => analysis.current?.lines[0]?.moves.length >= 4 && moves().length >= 4,
      "a line of four moves in the pane",
      20000,
    );
    const before = game.view.fen;
    expect(!preview(), "no preview before hovering");

    // Pointer over the second move of the line.
    fire(moves()[1], "pointerenter");
    await until(() => preview(), "a preview on hover");
    const r = preview().getBoundingClientRect();
    expect(r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight, "the preview inside the window");
    expect(getComputedStyle(preview()).pointerEvents === "none", "the preview takes no pointer events");
    expect(preview().querySelectorAll("piece").length === 32, "32 pieces on the preview");
    expect(preview().querySelectorAll("square.last-move").length === 2, "the move's two squares marked");
    const second = pieces(preview());
    expect(game.view.fen === before, "the main board didn't move");
    await shot("pv1-hover-dark");

    // Another move: another position.
    fire(moves()[1], "pointerleave");
    fire(moves()[3], "pointerenter");
    await until(() => preview() && pieces(preview()) !== second, "another position for the fourth move");
    expect(game.view.fen === before, "the main board still didn't move");

    // A line changing while hovered: the preview stays, for the new line.
    const d = analysis.current.depth;
    await until(() => analysis.current && analysis.current.depth > d, "the engine deepening", 20000);
    expect(preview() || moves().length < 4, "the preview kept (or the line got shorter)");

    // Leaving, Escape and moving the board.
    fire(moves()[3], "pointerleave");
    await until(() => !preview(), "no preview after the pointer left");
    moves()[0].focus();
    await until(() => preview(), "a preview on keyboard focus");
    moves()[0].dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await until(() => !preview(), "Escape closing the preview");
    fire(moves()[0], "pointerenter");
    await until(() => preview(), "a preview again");
    await game.play("e2", "e4");
    await until(() => !preview(), "the preview gone when the board moved");

    // Light mode.
    await until(() => moves().length >= 2, "lines for the new position", 20000);
    appearance.theme = "light";
    fire(moves()[1], "pointerenter");
    await until(() => preview(), "a preview in light mode");
    const bg = getComputedStyle(preview()).backgroundColor;
    expect(bg !== "rgba(0, 0, 0, 0)", "a background in light mode, got " + bg);
    await shot("pv2-hover-light");
    fire(moves()[1], "pointerleave");
    appearance.theme = "dark";
    await analysis.stop();
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.stack ?? e));
  }
})();
