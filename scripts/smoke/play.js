// Smoke-test driver for the Play zone (PLAY-*, PLAY-13), with Stockfish
// (run scripts/fetch-stockfish.sh first). The library opens an editor
// window, the editor "Play from here", and the zone's window does the rest:
// the position handed over, a new game's board where both sides move, the
// opening tree and Theme blitz from it, a game at 1320 with clocks, the engine's answer,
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
    /** Clicks an item of a ribbon menu. */
    const pick = async (menu, item) => {
      await click(menu, $(".ribbon"));
      const b = [...document.querySelectorAll(".ribbon [role^='menuitem']")].find((x) => x.textContent.trim().endsWith(item));
      expect(b && !b.disabled, `${item} in the ${menu} menu`);
      b.click();
      await wait(300);
    };
    /** The panel's big button; its tab is called Play too. */
    const start = async () => {
      expect($(".go") && !$(".go").disabled, "the Play button");
      $(".go").click();
      await wait(200);
    };
    const nothingOpen = () => expect(!$("[aria-modal='true']"), "no dialog left open");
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
    await start();
    await until(() => g()?.player === "black" && g().moves.length === 3, "a game as Black with its moves");
    expect(!play.settingUp && pieces() === 32 && !g().started, "the game on the board");

    // ---- A new game from the start as White.
    await play.prepare(null);
    await wait(200);
    expect(byText("Back to your game"), "a way back to the game");
    await click("White");
    await shot("p02-new-game");
    await start();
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

    // ---- Assisted calculation (TRN-08) during the game: the pieces stand
    // still, any move is taken, the right button shows the position.
    const point = (key) => {
      const r = $(".court .board").getBoundingClientRect();
      const [f, k] = [key.charCodeAt(0) - 97, Number(key[1]) - 1];
      const [x, y] = play.orientation === "white" ? [f, 7 - k] : [7 - f, k];
      return { clientX: r.left + ((x + 0.5) * r.width) / 8, clientY: r.top + ((y + 0.5) * r.height) / 8 };
    };
    const pointer = (type, key, button = 0) =>
      $(".court .board").dispatchEvent(new PointerEvent(type, { bubbles: true, button, ...point(key) }));
    const tap = async (key) => (pointer("pointerdown", key), pointer("pointerup", key), await wait(60));
    const enter = async (m, n) => {
      await tap(m.slice(0, 2));
      await tap(m.slice(2, 4));
      await until(() => play.calc.steps.length === n, `${m} entered: ${JSON.stringify(play.calc.steps)}`);
    };
    const drawn = () => [...document.querySelectorAll(".court cg-board piece:not(.ghost)")].map((p) => p.className + p.style.transform).sort().join();
    await until(() => play.myTurn && !g().checking, "White's turn", 20000);
    const [plies, calcAt] = [g().moves.length, drawn()];
    await click("Calculate");
    await until(() => play.calc, "the calculation");
    const own = Object.entries(g().dests).find(([, to]) => to.length);
    await enter(own[0] + own[1][0], 1);
    // The rook jumps to the other end of the board: illegal, and nothing says so.
    const wrong = "a1a8";
    pointer("pointerdown", wrong.slice(0, 2));
    pointer("pointerup", wrong.slice(2));
    await until(() => play.calc.steps.length === 2, "a move by dragging");
    await wait(300);
    expect(g().moves.length === plies && drawn() === calcAt, "the pieces where they were");
    expect(play.calc.steps.every((s) => s.legal === null) && !$(".calc").innerText.includes("illegal"), "nothing told");
    expect($(".calc .lines").innerText.includes("a1a8") && !$(".calc .lines").innerText.includes("R"), "squares, not notation");
    expect(document.querySelectorAll(".court svg.cg-shapes line").length === 1, "an arrow for the last move");
    expect(g().clocks.running, "the clock runs on");
    pointer("pointerdown", "e4", 2);
    await wait(400);
    expect(play.peeking && drawn() !== calcAt, "the position while the right button is held");
    await shot("p04i-calc-look");
    pointer("pointerup", "e4", 2);
    await wait(400);
    expect(!play.peeking && drawn() === calcAt && play.calc.peeks === 1, "and gone after it");
    await click("Start", $(".calc"));
    await click("Hint", $(".calc"));
    await until(() => play.calcMessage, "a hint", 20000);
    await click("Hint", $(".calc"));
    expect(/is a good move here|You have the good moves/.test(play.calcMessage), "the move: " + play.calcMessage);
    const second = own[1][1] ? own[0] + own[1][1] : Object.entries(g().dests).filter(([k]) => k !== own[0]).map(([k, to]) => k + to[0])[0];
    await enter(second, 3);
    await enter("h7h6", 4);
    square();
    await shot("p04j-calc");
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", bubbles: true }));
    await until(() => play.calc.steps.length === 3, "a move taken out");
    await click("Minimize");
    expect(!play.calc && g().calculations[0].minimized && $(".results").innerText.includes("Minimized"), "put away");
    await shot("p04j-calc-minimized");
    await click("Continue");
    await until(() => play.calc?.steps.length === 3, "gone on with");
    // Its options: folded at first, both on.
    const box = (t) => $(`.calc [role='checkbox'][aria-label='${t}']`);
    expect(!box("Look at the position") && byText("Look", $(".calc")), "the options folded, Look there");
    await click("Calculation options");
    expect(box("Look at the position").ariaChecked === "true" && box("Score during the game").ariaChecked === "true", "both on");
    box("Look at the position").click();
    box("Score during the game").click();
    await wait(200);
    expect(play.calc.at && !byText("Look", $(".calc")), "no Look");
    pointer("pointerdown", "e4", 2);
    await wait(300);
    expect(!play.peeking && drawn() === calcAt && play.calc.peeks === 1, "nor by the right button");
    pointer("pointerup", "e4", 2);
    square();
    await shot("p04j-calc-options");
    await click("Done");
    expect($(".results") && !byText("Score now"), "no score during the game");
    // Its row folds the lines, and opens them with the board at their position.
    play.goTo(1);
    $(".results .row").click();
    await wait(200);
    expect(!$(".results .body") && play.ply === 1, "folded, the board left alone");
    $(".results .row").click();
    await wait(200);
    expect($(".results .body") && play.ply === g().calculations[0].ply, "opened at its position");
    play.calcLook = play.calcScoreInGame = true;
    await wait(200);
    expect(!play.calc && g().calculations.length === 1 && !g().calculations[0].scored, "kept, and not scored during the game");
    expect($(".results").innerText.includes("Not scored yet"), "which it says");
    square();
    await click("Score now");
    await until(() => g().calculations[0].scored, "the score", 30000);
    const scored = g().calculations[0];
    await log("calculated: " + JSON.stringify(scored));
    expect(scored.illegal === 1 && scored.steps[1].legal === false && scored.steps[0].grade, "one illegal move, the others graded");
    expect($(".results .illegal") && $(".results").innerText.includes("points"), "shown");
    await shot("p04k-calc-scored");
    expect((await api.playPgn()).includes("Calculated"), "in the game's PGN");
    // The other style, on a position gone back to.
    play.style = "classic";
    await play.goTo(1);
    await play.calculate();
    await until(() => $(".panes .calc") && play.calc.ply === 1, "Classic's panel, at an earlier move");
    await play.calcMove("a7", "a6");
    await shot("p04l-calc-classic");
    const layout = ["clocks", "notation", "engine", "profile"].map((p) => [p, play.shows(p)]);
    for (const [p] of layout) play.show(p, false);
    await wait(300);
    expect($(".calc") && byText("Done", $(".calc")), "the calculation's panel with every pane closed");
    for (const [p, on] of layout) play.show(p, on);
    await wait(200);
    await click("Done");
    await shot("p04m-calc-classic-kept");
    await play.calcDelete(g().calculations.at(-1).id);
    play.style = "modern";
    await play.goTo(Infinity);
    square();

    // ---- Infinite analysis: lines, the bar, both sides, one move at a time.
    await play.toggleAnalysis();
    await until(() => play.thoughts?.lines.length === 3 && play.thoughts.depth > 8, "three lines", 20000);
    expect($(".bar[role=meter]") && $(".lines .pv"), "the bar and the lines");
    const n = g().moves.length;
    for (const _ of [1, 2]) {
      const [from, dests] = Object.entries(g().dests)[0];
      await play.move(from, dests[0]);
    }
    expect(g().moves.length === n + 2, "two moves by hand");
    await play.takeBack();
    expect(g().moves.length === n + 1, "one taken back");
    await play.goTo(1);
    await until(() => play.thoughts?.fen === play.fen, "the lines of an earlier move", 20000);
    await play.goTo(Infinity);
    square();
    await shot("p04b-analysis");
    await click("Play on");
    await until(() => play.mode === "play" && g().turn === g().player, "the game again");

    // ---- Notes, marks and medals, and a game saved, copied and pasted.
    await play.goTo(1);
    await play.setText("after", "The king's pawn");
    await play.setText("before", "A test game");
    await play.mark(1);
    await play.medal("tactics");
    expect(g().moves[0].note.text === "The king's pawn" && g().moves[0].note.nags[0] === 1 && g().intro, "the notes");
    await play.save();
    const pgn = await api.playPgn();
    expect(pgn.includes("{A test game}") && pgn.includes("$1") && pgn.includes("Tactics"), "them in the PGN: " + pgn.slice(0, 900));
    await shot("p04c-notes");
    await play.load({ kind: "text", text: pgn });
    expect(g().loaded && play.mode === "off" && [g().white, g().black].includes("Ana") && g().moves[0].note.text, "the pasted game to look at");
    await shot("p04d-loaded");
    await play.load({ kind: "previous" });
    expect(g().loaded, "the game played before");
    await play.toggleAnalysis();
    await play.toggleAnalysis();
    expect(play.mode === "off", "without an opponent after the analysis");

    // ---- A new game's board: both sides move, nobody answers, Play starts it.
    await play.prepare();
    await play.setCoach(false);
    const last = g().game;
    for (const [m, turn] of [["d2d4", "b"], ["d7d5", "w"], ["c2c4", "b"]]) {
      await play.move(m.slice(0, 2), m.slice(2));
      expect(play.settingUp && play.fen.split(" ")[1] === turn, "only the start changes: " + play.fen);
    }
    await wait(1500);
    expect(g().game === last && play.start.moves.length === 3 && pieces() === 32, "no game and no answer");
    expect($(".where").innerText.includes("Queen's Gambit"), "the opening's name: " + $(".where").innerText);
    await click("Undo move");
    expect(play.start.moves.length === 2, "a move taken back");
    await click("Openings");
    await until(() => $(".tree .move"), "the tree's moves");
    square();
    await shot("p04e-start");
    await click("c4", $(".tree"));
    await until(() => play.start.moves.length === 3, "a move of the tree");
    await click("Set up pieces…");
    await until(() => $("[aria-modal='true'] .palette"), "the piece editor");
    await click("Clear board", $("[aria-modal='true']"));
    await click("Start position", $("[aria-modal='true']"));
    await wait(400);
    await click("Use this position", $("[aria-modal='true']"));
    await until(() => play.start === null && play.settingUp, "the usual position again");
    nothingOpen();
    await play.startAt("8/P6k/8/8/8/8/8/K7 w - - 0 1", []);
    await play.move("a7", "a8");
    expect(play.promotion && $(".picker"), "a promotion to choose");
    play.promote("q");
    await until(() => play.fen.startsWith("Q7"), "the queen");
    await click("Reset");
    expect(play.start === null, "the usual start");

    // ---- Theme blitz from the opening tree.
    await click("Practice");
    expect($(".go").disabled, "a position to choose first");
    const find = $(".tree input");
    find.value = "najdorf";
    find.dispatchEvent(new Event("input", { bubbles: true }));
    await until(() => $(".found"), "the Najdorf by name");
    await shot("p04f-theme-find");
    $(".found").click();
    await until(() => play.start?.moves.length === 10, "its position");
    await until(() => $(".where").innerText.includes("Najdorf") && $(".tree .move"), "its name and the tree from there");
    await click("Black");
    square();
    await shot("p04g-theme");
    play.changeSides = true;
    $(".go").click();
    await until(() => play.theme && !play.settingUp && g().player === "black" && g().moves.length >= 10, "the theme's game");
    await until(() => g().moves.length === 11, "the engine's move from there", 20000);
    await shot("p04h-theme-game");
    await play.another();
    await until(() => g().player === "white" && g().moves.length === 10, "the same position with the other side");
    await click("Change…");
    expect(play.settingUp && play.tab === "practice" && play.start.moves.length === 10, "the theme to change");
    expect((await api.playPuzzle(0)).steps.length > 1, "a puzzle from the command");
    await click("Play");

    await play.resetStart();
    await play.move("d2", "d4");
    await click("White");
    await start();
    await until(() => !play.settingUp && !play.theme && g().moves[0]?.san === "d4" && g().player === "white", "a game from the moves made");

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
    nothingOpen();
    await shot("p06-resign");
    await click("Keep playing");
    expect(!byText("Yes, resign") && !g().outcome, "the cross goes on with the game");
    await click("Resign");
    await until(() => !byText("Yes, resign"), "the question gone by itself", 5000);
    expect(!g().outcome, "still playing");
    square();
    await click("Resign");
    await click("Yes, resign");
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
    const colour = g().player;
    await pick("New game", "New game");
    await until(() => !g().outcome && g().player !== colour, "another game at once, with the other colour");
    await pick("New game", "Opponent and time…");
    await until(() => $("[aria-modal='true']"), "the new game dialog");
    await play.place("e2", "e4");
    await until(() => play.start?.moves.length === 1, "a move on the dialog's board");
    await click("Openings", $("[aria-modal='true']"));
    await shot("p09-classic-new");
    await click("Custom…").catch(() => click("3+1"));
    await click("More settings…");
    expect(play.dialog === "new" && play.start.moves.length === 1, "back in the dialog, the start kept");
    await click("Reset");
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
    // Classic's own: the tabs, the coach's and the hint's windows, layouts, menus.
    for (const t of ["Score sheet", "Openings book", "Training", "Notation"]) {
      await click(t, $(".panes"));
      await shot("p10b-" + t.replace(" ", "-"));
    }
    await until(() => play.myTurn, "White's turn", 20000);
    await click("Hint");
    await click("What are they up to?");
    await until(() => !byText("Show the move").disabled, "their plan");
    await click("Show the move");
    await until(() => !$("dl").innerText.includes("…"), "both answers", 10000);
    await shot("p10c-hint");
    await click("Close", $("[aria-modal='true']"));
    await play.setCoach(true);
    await play.move("f3", "g5");
    if (g().ask) {
      await shot("p10d-coach");
      await click("Give me a broad hint");
      await click("OK, I take that back");
    } else await log("no coach: Ng5 was fine here");
    await until(() => play.myTurn, "White's turn again", 20000);
    await play.setCoach(false);
    await play.setMode("off");
    await play.setMode("analysis");
    await until(() => play.thoughts?.depth > 8, "the engine pane's lines", 20000);
    play.setLayout("all");
    play.show("double", false);
    play.show("difference", true);
    await shot("p10e-all-windows");
    for (const l of ["notation", "engine", "board"]) {
      play.setLayout(l);
      await wait(300);
      square();
      await shot("p10f-layout-" + l);
    }
    play.setLayout("standard");
    play.show("double", true);
    play.show("difference", false);
    await play.setMode("play");
    for (const page of ["Insert", "Board", "Training", "Analysis", "Opening", "Engine", "View", "Help"]) {
      await click(page, $(".tablist"));
      await shot("p10g-page-" + page);
    }
    await play.openTheme();
    await until(() => play.start?.moves.length === g().moves.length, "Theme blitz from the game's position");
    await shot("p10h-theme-here");
    play.back();
    for (const d of ["blitz", "position", "theme", "details", "book", "engines", "options", "about", "text-after"]) {
      play.dialog = d;
      await until(() => $("[aria-modal='true']"), "the dialog " + d);
      await shot("p10h-" + d);
      play.dialog = null;
      await wait(150);
    }
    nothingOpen();
    await click("Home", $(".tablist"));
    await click("File");
    await shot("p10i-file");
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await wait(200);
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
    // Resigning from the folded ribbon: its page stays open for the answer.
    await click("Home", $(".tablist"));
    await click("Resign", $(".ribbon"));
    await shot("p18-resign-ribbon");
    await click("Yes, resign", $(".ribbon"));
    await until(() => g().savedIn, "saved");
    await prefs.flush();
    await click("Analyse in the database app");
    await log("zone checked");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
