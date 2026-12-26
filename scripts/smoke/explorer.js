// Smoke-test driver for the online trees (OPEN-02), against a server standing
// in for Lichess, never the real one:
//
//   cargo run -p chess-net --example lichess_standin -- 18452 &
//   CHESSDB_LICHESS_URL=http://127.0.0.1:18452 CHESSDB_BROWSER=approve \
//     scripts/smoke/run.sh scripts/smoke/explorer.js
//
// The Reference tab in an editor window without a database: nothing asked
// online until a source is picked in its header; the masters' moves with
// their openings, a move played from the table, steps back answered without
// a new look; a top game on the mini board and opened where it reaches the
// position; a position nobody played; a 429 (the wait counted down, then
// asked again), an error and Try again; the players' database asking for
// the login, then its moves (more games than 32 bits count) and its
// filters; stepping quickly showing only the last position; the tab hidden
// asking nothing; the source and filters after a reload; back to a database.
// The stand-in fails on cue, by the studies of a made-up user being asked
// for (the app's CSP keeps the page from reaching it).
//
// The main window is the library (DB-07): there the driver only opens an
// editor window, which runs the same script and does the checks.
(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.explorer) await wait(100);
  const { game, api, invoke, panels, reference, lichess, explorer } = window.__chessdb;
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
    const end = Date.now() + ms;
    while (!cond() && Date.now() < end) await wait(50);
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

  const P = "#panel-reference ";
  const $ = (s) => document.querySelector(P + s);
  const $$ = (s) => [...document.querySelectorAll(P + s)];
  const text = (el) => (el?.textContent ?? "").replace(/\s+/g, " ").trim();
  const panel = () => text(document.querySelector(P.trim()));
  const pick = (value) => {
    const s = $("header select");
    s.value = value;
    s.dispatchEvent(new Event("change", { bubbles: true }));
  };
  const moves = () => $$(".online-moves tbody tr").map((r) => text(r.querySelector("td")));
  const settled = () => !$(".tree.stale");
  const caption = () => text($(".mini .caption"));

  // Every look the tab takes.
  let asked = 0;
  const explorerTree = api.explorerTree;
  api.explorerTree = (...args) => {
    asked++;
    return explorerTree(...args);
  };

  try {
    if (sessionStorage.getItem("explorer-phase") === "reloaded") {
      await until(() => game.view, "a game after the reload");
      panels.show("reference");
      await until(() => explorer.source === "lichess", "the source remembered");
      expect(!explorer.filters.speeds.includes("blitz"), "the filters remembered");
      await until(() => moves().length === 1, "the players' moves after the reload");
      const before = asked;
      pick("database");
      await until(() => panel().includes("Open a database"), "the database's note again");
      expect(!$(".online-moves"), "no online table");
      await game.playUci("e2e4");
      await wait(500);
      expect(asked === before, "nothing asked online for a database");
      await log("done");
      return;
    }

    await log("start");
    if (!game.view) await game.newGame();
    panels.show("reference");
    await until(() => $("header select"), "the source picker");
    await wait(500);
    expect(explorer.source === "database" && asked === 0, "nothing asked online by default, got " + asked);

    // ---- The masters.
    pick("masters");
    await until(() => moves().length === 2, "the masters' two moves, got " + moves());
    expect(panel().includes("2,700,000 games"), "the total in the header");
    expect(panel().includes("King's Pawn Game"), "the openings the moves lead to");
    expect($$(".online-games tbody tr").length === 2, "two top games");
    await shot("masters");
    $(".online-moves tbody tr button").click();
    await until(() => settled() && moves().length === 1 && moves()[0].includes("c5"), "1...c5 after 1.e4, got " + moves());
    expect(game.view.fen.startsWith("rnbqkbnr/pppppppp/8/8/4P3"), "1.e4 played on the board");
    const before = asked;
    await game.step("back");
    await until(() => settled() && moves().length === 2, "the start position again");
    expect(asked === before + 1, "asked of Rust, which has it");

    // ---- A game on the mini board, then opened.
    $$(".online-games tbody tr")[0].click();
    await until(() => caption().includes("Carlsen"), "the game on the mini board, got " + caption());
    $('.mini button[aria-label="Next move"]').click();
    $('.mini button[aria-label="Next move"]').click();
    await until(() => caption().startsWith("1…c5"), "1…c5 on the mini board, got " + caption());
    await shot("mini-board");
    // A divider dragged: the tab still shows, so nothing is dropped.
    let stops = 0;
    const explorerStop = api.explorerStop;
    api.explorerStop = (...args) => (stops++, explorerStop(...args));
    const zones = panels.layout.zones;
    const side = Object.keys(zones).find((z) => JSON.stringify(zones[z].groups).includes('"reference"'));
    const size = zones[side].size;
    const looks = asked;
    for (let i = 1; i <= 10; i++) {
      panels.resizeSide(side, size - i * 0.005);
      await wait(30);
    }
    panels.resizeSide(side, size);
    await wait(300);
    expect(stops === 0 && asked === looks, `no lookup stopped or made by a resize, got ${stops} and ${asked - looks}`);
    expect(explorer.selected === "Master01" && caption().startsWith("1…c5"), "the game still on the mini board");

    $$(".online-games tbody tr")[0].dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await until(() => game.view.fen.startsWith("rnbqkbnr/pp1ppppp/8/2p5/4P3"), "the game opened at 1…c5");
    expect(game.view.headers.white === "Carlsen, M.", "Carlsen's game, got " + game.view.headers.white);
    await until(() => settled() && moves().length === 1 && moves()[0].includes("f3"), "2.Nf3 there, got " + moves());

    // Another game opened at the start position: the mini board lets go of
    // the one it shows.
    await game.step("start");
    await until(() => settled() && $$(".online-games tbody tr").length === 2, "the start position's games");
    $$(".online-games tbody tr")[0].click();
    await until(() => caption().includes("Carlsen"), "Carlsen's game on the mini board");
    $$(".online-games tbody tr")[1].dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await until(() => game.view.headers.white === "Wall, G.", "Wall's game opened");
    await until(() => caption() === "The position on the board", "the mini board back, got " + caption());

    // ---- Back before the answer came: that lookup is given up.
    await game.newGame();
    await until(() => settled() && explorer.current && !explorer.loading, "the start position's tree");
    await game.playUci("a2a4");
    await until(() => explorer.loading, "1.a4 being looked up");
    const stopped = stops;
    await game.step("back");
    void explorer.refresh();
    expect(stops === stopped + 1 && !explorer.loading, "1.a4's lookup given up");
    await wait(500);
    expect(settled() && moves().length === 2, "the start position's moves still there, got " + moves());
    await game.newGame();
    for (const m of ["e2e4", "c7c5", "g1f3", "d7d6", "d2d4", "c5d4"]) await game.playUci(m);

    // ---- Stepping quickly: only where it stops.
    await game.step("start");
    await until(() => settled() && moves().length === 2, "the start position");
    for (const dir of ["forward", "forward", "forward"]) await game.step(dir);
    await until(() => panel().includes("No game in the masters database"), "a position without games");
    expect(explorer.current?.fen === game.view.fen, "the last position's answer");

    // ---- Too many requests, then an error.
    await api.lichessStudies("SmokeExplorerBusy");
    await wait(600);
    await game.step("end");
    await until(() => panel().includes("too many requests"), "the wait after a 429");
    expect(/in [3-5] seconds/.test(panel()), "how long, got " + panel());
    await shot("wait");
    await until(() => explorer.current?.fen === game.view.fen, "asked again when it's over", 9000);
    await api.lichessStudies("SmokeExplorerDown");
    await wait(600);
    await game.newGame();
    await game.playUci("g1f3");
    await until(() => panel().includes("HTTP 502"), "the error, got " + panel());
    await shot("error");
    [...$$("button")].find((b) => text(b) === "Try again").click();
    await until(() => panel().includes("No game in the masters database"), "the answer after Try again");

    // ---- The players: a login first.
    await game.newGame();
    pick("lichess");
    await until(() => panel().includes("only to users who are logged in"), "the login asked for");
    await shot("login");
    [...$$("button")].find((b) => text(b).startsWith("Log in to Lichess")).click();
    await until(() => lichess.username === "SmokeUser", "logged in");
    await until(() => moves().length === 1, "the players' moves");
    expect(panel().includes("7,000,000,000 games"), "all of the games counted, got " + panel());
    $("details.filters summary").click();
    await shot("players");
    const count = asked;
    [...$$("details.filters label")].find((l) => text(l) === "Blitz").querySelector("input").click();
    await until(() => asked > count && settled() && moves().length === 1, "asked again without blitz");
    expect(text($("details.filters summary")).startsWith("Rapid, Classical"), "the filters named");

    // ---- Hidden: nothing asked.
    panels.show("notation");
    await wait(300);
    const hidden = asked;
    await game.playUci("e2e4");
    await wait(500);
    expect(asked === hidden, "nothing asked while hidden");
    panels.show("reference");
    await until(() => settled() && moves()[0]?.includes("e5"), "1...e5 once shown, got " + moves());

    // ---- After a reload.
    const saved = async () => JSON.stringify((await api.uiPrefs()).values);
    for (let i = 0; i < 50 && !/"referenceSource":"lichess"/.test(await saved()); i++) await wait(100);
    for (let i = 0; i < 50 && !/"speeds":\["rapid","classical"\]/.test(await saved()); i++) await wait(100);
    sessionStorage.setItem("explorer-phase", "reloaded");
    location.reload();
  } catch (e) {
    await shot("failed");
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
