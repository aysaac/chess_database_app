// Smoke-test driver for the Play zone (PLAY-*, PLAY-13), with Stockfish
// (run scripts/fetch-stockfish.sh first). The library opens an editor
// window, the editor "Play from here", and the zone's window does the rest:
// the position handed over, a game at 1320 with clocks, the engine's answer,
// hint, take back and replay, taking the engine's side, Move now for both,
// the coach's warning and its answers, stopped clocks, resigning, the saved
// game, the Classic style with its panes, menus and dialogs, light and dark,
// and narrow windows. Ends in an editor window with the played game open.
(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.training) await wait(100);
  const { api, invoke, play, game, db, appearance, prefs } = window.__chessdb;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const shot = async (name) => {
    await wait(700);
    await log("shot:" + name);
    await wait(1500);
  };
  const expect = (ok, what) => {
    if (!ok) throw new Error("expected " + what);
  };
  const until = async (cond, what, ms = 10000) => {
    const end = performance.now() + ms;
    while (!cond() && performance.now() < end) await wait(50);
    expect(cond(), what);
  };
  window.addEventListener("error", (e) => log("window error: " + e.message));
  window.addEventListener("unhandledrejection", (e) =>
    log("unhandled rejection: " + (e.reason?.message ?? JSON.stringify(e.reason))),
  );
  const $ = (s) => document.querySelector(s);
  const byText = (t, root = document) =>
    [...root.querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent).trim() === t);
  const click = async (t, root = document) => {
    const b = byText(t, root);
    expect(b && !b.disabled, "a button to click: " + t);
    b.click();
    await wait(200);
  };

  try {
    // ---- The library opens an editor.
    if ($(".home")) {
      expect(byText("Play zone"), "the library's Play zone button");
      await api.openEditorWindow(null);
      return;
    }
    // ---- The editors: the first plays from its board, the second shows the game played.
    if (!$(".zone")) {
      game.confirmDiscard = async () => true;
      await wait(1500);
      if (db.info?.name?.includes("Played games") || db.info?.path?.includes("Played games")) {
        await until(() => game.view?.headers?.white === "Ana" || game.view?.headers?.black === "Ana", "the played game open");
        expect(game.view.fen.length > 0, "its board");
        await shot("p20-played-game");
        await log("done");
        return;
      }
      for (const m of ["e2e4", "c7c5", "g1f3"]) await game.playUci(m);
      await api.openPlayWindow(game.activeSession);
      // Out of the way, so the zone gets half the screen.
      await wait(3000);
      await prefs.flush();
      await invoke("plugin:window|destroy", { label: window.__TAURI_INTERNALS__.metadata.currentWindow.label });
      return;
    }

    // ---- The zone: a position handed over (PLAY-09).
    await log("play zone");
    const g = () => play.game;
    const pieces = () => document.querySelectorAll(".square piece:not(.ghost)").length;
    const square = () => {
      const [b, c] = [$(".square").getBoundingClientRect(), $(".court").getBoundingClientRect()];
      expect(Math.abs(b.width - b.height) < 1 && b.width >= 160, `a square board: ${b.width}×${b.height}`);
      expect(b.top >= c.top - 1 && b.bottom <= c.bottom + 1 && b.left >= c.left - 1 && b.right <= c.right + 1, "the board inside its area");
      expect(document.documentElement.scrollWidth <= innerWidth, "nothing wider than the window");
      for (const x of document.querySelectorAll(".commands button, .nav button, .times button"))
        expect(x.scrollWidth <= x.clientWidth + 1, "a label that fits: " + x.textContent);
    };
    await until(() => play.engine, "the engine found", 20000);
    expect(play.engine.name.startsWith("Stockfish"), "Stockfish: " + play.engine.name);
    expect(play.eloRange?.min === 1320 && play.eloRange.max === 3190, "its ratings: " + JSON.stringify(play.eloRange));
    expect(play.style === "modern" && play.settingUp, "Modern first, with the new game's setup");
    expect(play.start?.moves.length === 3 && play.orientation === "black", "the editor's position, Black to move");
    square();
    await shot("p01-from-here");

    play.name = "Ana";
    play.elo = 1320;
    await click("10+5" + "Rapid");
    play.pace = { kind: "clock", stages: [{ moves: null, timeMs: 180000, incMs: 1000 }] };
    await click("Play");
    await until(() => g()?.player === "black" && g().moves.length === 3, "a game as Black with its moves");
    expect(!play.settingUp && pieces() === 32 && !g().started, "the game on the board");

    // ---- A new game from the start as White.
    await play.prepare(null);
    await wait(200);
    expect(byText("Back to your game"), "a way back to the game");
    await click("White");
    await shot("p02-new-game");
    await click("Play");
    await until(() => g()?.player === "white" && g().moves.length === 0, "a game as White");
    await play.setCoach(false);
    await play.move("e2", "e4");
    expect(g().moves[0]?.san === "e4", "e4 played");
    await until(() => g().moves.length === 2, "the engine's answer", 20000);
    expect(g().clocks.running && play.clock("white") < 180000 + 1001, "White's clock runs");
    const before = play.clock("white");
    await wait(1200);
    expect(play.clock("white") < before - 800, "and shows it");

    // ---- Hint: the piece, then the move.
    await click("Hint");
    await until(() => play.message, "a hint");
    expect(/^Look at your \w+ on [a-h][1-8]/.test(play.message), "the piece: " + play.message);
    await shot("p03-hint");
    await click("Hint");
    expect(play.message.includes("is a good move"), "then the move");
    expect(document.querySelector(".square svg line"), "as an arrow");
    await play.threat();
    expect(play.message, "a threat or none");

    // ---- Take back and replay, with the keys too.
    await click("Take back");
    expect(g().moves.length === 0 && g().canReplay, "both moves back");
    await play.replay();
    expect(g().moves.length === 2, "and played again");
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }));
    expect(play.ply === 1 && !play.canMove, "looking back, not playing");
    await play.goTo(Infinity);

    // ---- Any side at any moment (PLAY-14).
    await click("Move now");
    await until(() => g().player === "black", "the sides swapped");
    expect(g().moves.length >= 3, "a move for White");
    await until(() => g().turn === "black", "Black to move");
    await wait(300);
    const to = Object.entries(g().dests)[0];
    await play.move(to[0], to[1][0]);
    await until(() => g().turn === "black", "the engine plays White", 20000);
    await play.moveNow();
    await until(() => g().player === "white" && g().turn === "white", "White again", 20000);
    await play.stopClocks(true);
    const held = play.clock("white");
    await wait(600);
    expect(play.clock("white") === held, "the clocks stand");
    await play.stopClocks(false);
    // The setup covers the game: its clocks wait, and go on after it.
    play.flip();
    play.prepare(await api.playStartOf("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1"));
    await until(() => g().clocks.stopped, "the game to wait behind the setup");
    await click("Back to your game");
    await until(() => g().clocks.running, "and to go on");
    expect(play.start === null && play.orientation === "black", "as it was, flipped");
    play.flip();
    square();
    await shot("p04-game");

    // ---- The coach before a blunder.
    await play.setCoach(true);
    play.prepare(await api.playStartOf("r1bqkbnr/pppp1ppp/2n5/4p2Q/4P3/8/PPPP1PPP/RNB1KBNR w KQkq - 2 3"));
    await play.begin("white");
    await until(() => g().turn === "white" && !play.settingUp, "the position");
    await play.move("h5", "h7");
    await until(() => g().ask, "the coach's warning", 20000);
    await log("coach: " + JSON.stringify(g().ask));
    await click("Why?");
    expect($(".bubble").innerText.includes("was better"), "why");
    await shot("p05-coach");
    await click("Take it back");
    expect(!g().ask, "answered");

    // ---- Resign: the game is saved.
    await play.move("f1", "c4");
    expect(!g().ask, "Bc4 isn't a mistake");
    await until(() => g().turn === "white", "White's turn", 20000);
    await click("Resign");
    await click("Resign", $("[aria-modal='true']"));
    await until(() => g().outcome && g().savedIn, "a saved game");
    expect(g().outcome.won === false && $(".bubble").innerText.includes("You lost"), "lost");
    square();
    await shot("p06-over");

    // ---- A rematch is the same game with the other colour.
    const first = g().startFen;
    await click("Rematch");
    await until(() => g().player === "black" && !g().outcome, "the rematch");
    expect(g().startFen === first, "from the same position");
    await until(() => g().turn === "black", "the engine's move", 20000);
    await play.resign();
    await until(() => g().savedIn, "the rematch saved");

    // ---- Classic.
    await click("View");
    await shot("p07-view-folded");
    await click("Classic");
    await until(() => $(".panes .face time"), "Classic's clocks");
    expect(play.ribbonOpen, "with the ribbon open");
    square();
    await shot("p08-classic-over");
    await click("Home");
    await click("New game");
    await until(() => $("[aria-modal='true']"), "the new game dialog");
    await shot("p09-classic-new");
    play.start = null;
    await click("White");
    await click("Start game");
    await until(() => g().moves.length === 0 && !g().outcome, "a Classic game");
    await play.setCoach(false);
    for (const m of ["e2e4", "g1f3"]) {
      await until(() => g().turn === "white", "White's turn", 20000);
      await play.move(m.slice(0, 2), m.slice(2));
    }
    await until(() => g().moves.length === 4, "four moves", 20000);
    await shot("p10-classic");
    await click("Levels");
    await shot("p11-levels");
    await click("Long game…");
    await shot("p12-long-game");
    play.dialog = null;
    play.clocksAtBoard = true;
    await wait(300);
    square();
    await shot("p13-clocks-at-board");
    play.clocksAtBoard = false;
    const theme = appearance.theme;
    appearance.theme = "light";
    await shot("p14-classic-light");
    play.style = "modern";
    await shot("p15-modern-light");
    appearance.theme = "dark";
    await shot("p16-modern-dark");
    appearance.theme = theme;

    // ---- Other sizes.
    const app = $("#app");
    for (const [w, h] of [[620, 860], [1000, 600], [420, 760]]) {
      app.style.width = w + "px";
      app.style.height = h + "px";
      for (const style of ["modern", "classic"]) {
        play.style = style;
        await wait(500);
        square();
        await shot(`p17-${w}x${h}-${style}`);
      }
    }
    app.style.width = app.style.height = "";
    play.style = "modern";

    // ---- The game played goes to the database app (PLAY-11).
    await until(() => g().turn === "white", "White's turn", 20000);
    await play.resign();
    await until(() => g().savedIn, "saved");
    await prefs.flush();
    await click("Analyse in the database app");
    await log("zone checked");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
