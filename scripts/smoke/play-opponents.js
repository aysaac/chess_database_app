// Smoke-test driver for the Play zone's opponents (PLAY-05) and for playing an
// engine of one's own, with Stockfish and the toy engine (run
// scripts/fetch-stockfish.sh and `cargo build -p chess-engine --bins` first):
// the eight faces in Modern, a game against one, its name and face, the
// hypermodern openings, Classic's Select opponent with a level, another engine
// added and played while Stockfish still advises and analyses, and that
// choice kept apart from the default engine. Light, dark and narrow.
(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.training) await wait(100);
  const { api, invoke, play, game, appearance } = window.__chessdb;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const shot = async (name) => {
    await wait(600);
    await log("shot:" + name);
    await wait(1300);
  };
  const expect = (ok, what) => {
    if (!ok) throw new Error("expected " + what);
  };
  const until = async (cond, what, ms = 20000) => {
    const end = performance.now() + ms;
    while (!cond() && performance.now() < end) await wait(50);
    expect(cond(), what);
  };
  window.addEventListener("error", (e) => log("window error: " + e.message));
  const $ = (s, root = document) => root.querySelector(s);
  const $$ = (s, root = document) => [...root.querySelectorAll(s)];
  const click = async (t, root = document) => {
    const b = $$("button", root).find((x) => (x.getAttribute("aria-label") ?? x.textContent).trim() === t);
    expect(b && !b.disabled, "a button to click: " + t);
    b.click();
    await wait(200);
  };
  const choose = async (name, root = document) => {
    const l = $$("[role='radiogroup'] label", root).find((x) => x.textContent.trim() === name);
    expect(l && !$("input", l).disabled, "the opponent " + name);
    $("input", l).click();
    await wait(200);
  };
  const dialog = () => $("[aria-modal='true']");
  const fits = () => {
    for (const x of $$("[role='radiogroup'] label span")) expect(x.scrollWidth <= x.clientWidth + 1, "a name that fits: " + x.textContent);
    expect(document.documentElement.scrollWidth <= innerWidth, "nothing wider than the window");
  };
  try {
    if ($(".home")) return void (await api.openEditorWindow(null));
    if (!$(".zone")) {
      await until(() => game.activeSession, "a game");
      return void (await api.openPlayWindow(null));
    }
    const g = () => play.game;
    await until(() => play.engine, "the engine found");
    play.pace = { kind: "moveTime", ms: 100 };
    play.elo = 1500;
    await play.setCoach(false);

    // ---- Modern: the faces, and a game against one of them.
    expect($$("[role='radiogroup'] label").length === 8, "eight opponents");
    expect(play.opponent === null && $("[role='radiogroup'] :checked").closest("label").textContent.trim() === "Stockfish", "the plain engine at first");
    fits();
    await choose("Hypermodern");
    expect(play.opponent === "hypermodern" && document.body.innerText.includes("Lets you take the centre"), "what it plays like");
    await shot("o01-modern-faces");
    await click("Black");
    $(".go").click();
    await until(() => g()?.moves.length === 1, "its first move");
    expect(["Nf3", "b3"].includes(g().moves[0].san), "a hypermodern opening: " + g().moves[0].san);
    expect(g().white.startsWith("Hypermodern (Stockfish") && $(".player .name").innerText.includes("Hypermodern"), "its name: " + g().white);
    await play.move("d7", "d5");
    await until(() => g().moves.length === 3, "its second move");
    await shot("o02-hypermodern-game");

    // ---- Each of the others answers.
    for (const o of ["allrounder", "attacker", "swindler", "positional", "timid", "endgame"]) {
      await play.beginAgainst(o, 1500);
      await until(() => g().opponent === o && g().moves.length === 1, o + "'s first move");
      await play.move("g8", "f6");
      await until(() => g().moves.length === 3 && !g().error, o + "'s second move");
      expect((play.thoughts?.lines.length ?? 0) <= 1, "one line of thoughts");
    }

    // ---- Classic: Select opponent.
    play.style = "classic";
    await wait(500);
    await click("Home", $(".tablist"));
    await click("Select opponent", $(".ribbon"));
    await choose("Attacker", dialog());
    $$("fieldset label", dialog()).find((l) => l.textContent.includes("Strong club player")).click();
    await wait(200);
    fits();
    await shot("o03-classic-dialog");
    await click("Start game", dialog());
    await until(() => !dialog() && g().opponent === "attacker" && g().elo === 1800, "the game against it");
    await until(() => g().moves.length === 1, "its move");
    await shot("o04-classic-game");

    // ---- An engine of one's own plays; Stockfish still helps.
    await play.loadEngine();
    await api.addEngine("__ROOT__/target/debug/fake-uci");
    await play.loadEngine(true);
    // As if it had no ratings, like Leela and Fritz.
    play.engines = play.engines.map((e) => (e.isDefault ? e : { ...e, declared: e.declared.filter((o) => o.name !== "UCI_Elo") }));
    expect(play.engine.path.endsWith("fake-uci") && !play.engine.isDefault, "the new engine chosen, not made the default");
    expect(play.eloRange === null && play.hasStyles, "it has no ratings, but several lines");
    await play.beginAgainst(null, null);
    await until(() => g().moves.length === 1, "its move");
    expect(g().engine === play.engine.name && g().helper.startsWith("Stockfish"), `${g().engine} plays, ${g().helper} helps`);
    await until(() => play.myTurn, "Black's turn");
    await play.setMode("analysis");
    await until(() => play.thoughts?.depth > 8, "Stockfish's lines");
    expect($(".pane.engine").innerText.includes("Stockfish"), "named in the engine pane");
    await shot("o05-own-engine");
    await play.setMode("play");
    await play.beginAgainst("swindler", null);
    await until(() => g().moves.length === 1 && g().opponent === "swindler", "a style on it");
    await click("Select opponent", $(".ribbon"));
    await until(() => $("select", dialog())?.value === play.engine.id, "the engine in the dialog");
    await shot("o06-own-engine-dialog");
    const s = $("select", dialog());
    s.value = play.engines.find((e) => e.isDefault).id;
    s.dispatchEvent(new Event("change", { bubbles: true }));
    await until(() => play.engine.isDefault && play.eloRange, "back to Stockfish");
    await until(() => $("fieldset :checked", dialog())?.closest("label").textContent.includes("Strong club player"), "the level last played, not full strength");
    expect($("[role='radiogroup'] :checked", dialog()).closest("label").textContent.trim() === "Swindler", "the opponent still chosen");
    await click("Cancel", dialog());

    // ---- Other looks.
    play.style = "modern";
    play.prepare(null);
    appearance.theme = "light";
    await shot("o07-modern-light");
    const app = $("#app");
    app.style.width = "420px";
    app.style.height = "760px";
    await wait(500);
    fits();
    await shot("o08-narrow");
    play.style = "classic";
    await wait(500);
    const [b, c] = [$(".square").getBoundingClientRect(), $(".court").getBoundingClientRect()];
    expect(b.top >= c.top - 1 && b.bottom <= c.bottom + 1, "room for the board under Classic's ribbon");
    await shot("o09-narrow-classic");
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
