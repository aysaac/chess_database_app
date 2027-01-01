// Smoke-test driver for rated games in the Play zone (PLAY-06), with
// Stockfish (run scripts/fetch-stockfish.sh first): Modern's setup with
// Rated chosen, a game that's cancelled, one without any help that's
// resigned, its rating, the same from Classic's dialog, and closing the
// window in the middle of one, which asks first.
(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.training) await wait(100);
  const { api, invoke, play, appearance } = window.__chessdb;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const shot = async (name) => {
    await wait(700);
    await log("shot:" + name);
    await wait(1500);
  };
  const expect = (ok, what) => {
    if (!ok) throw new Error("expected " + what);
  };
  const until = async (cond, what, ms = 20000) => {
    const end = performance.now() + ms;
    while (!cond() && performance.now() < end) await wait(50);
    expect(cond(), what);
  };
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
    await wait(300);
  };
  const refused = async (what, f) => {
    let failed = false;
    await f().catch(() => (failed = true));
    expect(failed, what + " refused");
  };

  try {
    // ---- The library opens the zone, and sees what closing it did.
    if ($(".home")) {
      await api.openPlayWindow(null);
      let list = [];
      for (let i = 0; i < 400 && list.length < 4; i++) {
        await wait(500);
        list = (await api.playRatings()).games;
      }
      expect(list.length === 4 && list[0].score === "lost", "the game left is lost: " + list.length);
      await wait(500);
      expect((await api.playState()) === null, "the zone's game gone");
      await log("done");
      return;
    }
    if (!$(".zone")) return;
    await log("rated play");
    const g = () => play.game;
    const fits = () => {
      expect(document.documentElement.scrollWidth <= innerWidth, "nothing wider than the window");
      for (const x of document.querySelectorAll(".commands button, .chips button"))
        expect(x.scrollWidth <= x.clientWidth + 1, "a label that fits: " + x.textContent);
    };
    await until(() => play.engine && play.ratings, "the engine and the ratings");
    expect(play.ratings.speeds.every((s) => s.games === 0), "no rated games yet");
    play.name = "Ana";
    play.elo = null;

    // ---- Modern: Rated brings a clock and an opponent with a rating.
    play.pace = { kind: "moveTime", ms: 1000 };
    await click("Rated");
    expect(play.rated && play.pace.kind === "clock" && play.ratedElo === 3190, "a clock and a rating");
    expect($(".panel").innerText.includes("Your blitz rating: 1500?"), "the player's own");

    // ---- Against the engine itself; the style of casual games stays chosen.
    const faces = () => document.querySelectorAll("[role='radiogroup'] label").length;
    play.opponent = "timid";
    await wait(200);
    expect(faces() === 0 && $(".panel").innerText.includes("against the engine itself") && $(".panel select"), "no styles, but the engines");
    expect(play.foe.startsWith("Stockfish") && $(".player .name").innerText.includes("Stockfish"), "the plain engine: " + play.foe);
    await click("Casual");
    expect(faces() === 8 && play.foe === "Timid", "the style again in a casual game");
    await click("Rated");
    fits();
    await shot("r01-setup");
    await click("No clock");
    expect(!play.rated, "casual without a clock");
    await click("5+0Blitz");
    expect(play.rated, "rated again");
    await play.move("e2", "e4");
    expect(!play.rated && play.start, "casual from another position");
    play.resetStart();
    await click("White");
    play.elo = 1320;

    // ---- Left before it counts.
    await click("Play rated game");
    await until(() => g()?.rated, "a rated game");
    expect(!g().opponent && play.opponent === "timid", "no style in it, and the casual one kept");
    expect(byText("Cancel") && !byText("Resign"), "it can be cancelled");
    await click("Cancel");
    expect(!g() && play.settingUp, "the setup again");
    expect((await api.playRatings()).games.length === 0, "nothing counted");

    // ---- Played: no help, and the clocks wait for nobody.
    await click("Play rated game");
    await until(() => g()?.rated, "another");
    await play.move("e2", "e4");
    await until(() => g().moves.length === 2, "the answer");
    expect(g().moves.every((m) => !m.eval) && !play.thoughts, "no scores or thoughts");
    expect(!byText("Hint") && !byText("Take back") && byText("Resign"), "only Draw and Resign");
    expect([...document.querySelectorAll(".ribbon [role='tab']")].map((t) => t.textContent).join() === "Rated game", "one ribbon page");
    play.prepare();
    expect(!play.settingUp, "no other game meanwhile");
    const [same, clock] = [g().game, play.pace];
    await play.beginAgainst("attacker", 1500);
    expect(g().game === same && play.opponent === "timid" && play.elo === 1320 && play.pace === clock, "no other opponent meanwhile");
    await refused("another opponent", () => api.playNew({ start: null, white: true, pace: play.pace, elo: 1500, engine: null, opponent: "attacker", bonusMs: 0, coach: false, name: "Ana", date: "2026.12.31", rated: false, fast: false }));
    await refused("a hint", api.playHint);
    await refused("a take back", api.playTakeBack);
    await refused("a pause", () => api.playStopClocks(true));
    await refused("the database app", () => api.playOpenGame(null, null));
    fits();
    await shot("r02-game");
    await click("Resign");
    await click("Yes, resign");
    await until(() => g().outcome && g().rated.recorded, "the result saved");
    const after = g().rated.after;
    expect(after < 1500 && $(".bubble").innerText.includes(`${after}`), "the new rating: " + after);
    await until(() => play.ratings.games.length === 1, "the list read again");
    expect(byText("Take back") || play.canTakeBack, "help again");
    await shot("r03-over");

    // ---- Classic: its dialog, and the ratings.
    play.style = "classic";
    await wait(400);
    play.openRated();
    await wait(300);
    expect($("[aria-modal='true']").innerText.includes(`${after}?`), "the rating in the dialog");
    expect(faces() === 0 && $("[aria-modal='true'] select") && $("[aria-modal='true']").innerText.includes("against the engine itself"), "no styles there either");
    await shot("r04-classic-dialog");
    await click("Change…");
    expect(!byText("Start game") && !$("[aria-modal='true']").innerText.includes("Human bonus"), "only the time");
    await click("Use this time");
    await click("Start game", $("[aria-modal='true']"));
    await until(() => g().rated && !g().outcome, "a game from Classic");
    if (g().player === "white") await play.move("d2", "d4");
    await until(() => g().moves.length && g().turn === g().player, "the engine's move");
    if (g().player === "black") {
      await play.move("g8", "f6");
      await until(() => g().moves.length === 3, "its next");
    }
    expect(play.rated === false, "Classic's New game stays casual");
    await shot("r05-classic-game");
    await click("Resign", $(".ribbon"));
    await click("Yes, resign");
    await until(() => play.ratings.games.length === 2, "the second rated game");
    play.dialog = "ratings";
    await wait(300);
    expect(document.querySelectorAll(".games tbody tr").length === 2, "both listed");
    await shot("r06-ratings");
    appearance.theme = "dark";
    await shot("r07-ratings-dark");
    await click("Close", $("[aria-modal='true']"));

    // ---- A game that goes on after a take back is casual, and so is its rematch.
    play.coach || (await play.setCoach(true));
    await play.takeBack();
    expect(!g().rated && g().coach, "casual, with the coach");
    await play.resign();
    await until(() => g().outcome, "the casual game's end");
    await play.rematch();
    expect(!play.serious && !g().rated, "a casual rematch");
    await play.beginAgainst("endgame", 1320);
    await play.rematch();
    expect(g().opponent === "endgame" && !g().rated, "a casual rematch keeps the style");

    // ---- A clock that runs out while the window asks about closing.
    appearance.theme = "light";
    play.style = "modern";
    play.prepare();
    play.rated = true;
    play.colour = "white";
    play.pace = { kind: "clock", stages: [{ moves: null, timeMs: 4000, incMs: 0 }] };
    await play.beginRated();
    await play.move("e2", "e4");
    await until(() => g().moves.length === 2, "the answer");
    await invoke("plugin:window|close", { label: "play" });
    await until(() => byText("Resign and close"), "the question");
    await until(() => g().outcome && g().rated.recorded, "the flag");
    await wait(200);
    expect(!$("[aria-modal='true']"), "no question any more");
    await shot("r07b-flag-light");
    await play.rematch();
    await wait(300);
    expect(play.serious && !$("[aria-modal='true']"), "nor in the next game");
    await play.cancel();

    // ---- Closing the window asks, then loses the game.
    play.pace = { kind: "clock", stages: [{ moves: null, timeMs: 300000, incMs: 0 }] };
    play.prepare();
    await play.beginRated();
    await until(() => g()?.rated && !g().outcome, "a rated game");
    if (g().player === "white") await play.move("e2", "e4");
    await until(() => g().moves.length && g().turn === g().player, "the engine's move");
    if (g().player === "black") await play.move("e7", "e5");
    await invoke("plugin:window|close", { label: "play" });
    await until(() => $("[aria-modal='true']"), "the question");
    await shot("r08-leave");
    await click("Keep playing");
    expect(play.serious && g().clocks.running, "it goes on");
    await invoke("plugin:window|close", { label: "play" });
    await until(() => byText("Resign and close"), "the question again");
    await log("resigning and closing");
    await click("Resign and close");
  } catch (e) {
    await shot("failed");
    await log("FAILED: " + (e.message ?? JSON.stringify(e)));
  }
})();
