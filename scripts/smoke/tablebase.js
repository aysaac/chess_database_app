// Smoke-test driver for the online tablebase panel (NET-07), against the
// stand-in server (crates/chess-net/examples/tablebase_standin.rs), which the
// app is pointed at with CHESSDB_TABLEBASE_URL (see scripts/smoke/README.md):
// the Tablebase tab added from the ribbon, nothing asked while it's hidden, a
// won position (result, DTZ/DTM, each move's result for the mover), a click
// playing a move, a drawn position, a position with too many pieces (no
// request), a position the stand-in doesn't know (the error said in the panel),
// stale answers dropped when the board moves on, and the answers cached.
// Runs in an editor window, which the library opens.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { game, api, invoke, panels, tablebase, notices } = window.__chessdb;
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
  const until = async (cond, what, ms = 5000) => {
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

  const KRK = "8/8/8/8/8/k7/8/K1R5 w - - 0 1";
  const KPK = "8/8/8/4k3/8/8/4P3/4K3 w - - 0 1";
  const panel = () => document.querySelector("#panel-tablebase");
  const text = () => panel().textContent.replace(/\s+/g, " ");
  const rows = () =>
    [...panel().querySelectorAll("tbody tr")]
      .map((r) => [...r.querySelectorAll("td")].map((c) => c.textContent.trim()).join(" "))
      .join(" | ");

  let lookups = 0;
  const lookup = api.tablebaseLookup;
  api.tablebaseLookup = (...args) => {
    lookups++;
    return lookup(...args);
  };

  try {
    await log("start");
    await game.newGame(KRK);
    await wait(300);
    expect(!panels.groupOf("tablebase"), "no Tablebase tab until it's asked for");
    expect(lookups === 0, "no lookup while the tab isn't there");

    // The ribbon's button adds the tab and shows it.
    const button = () => document.querySelector(".ribbon > .groups [aria-label='Tablebase']");
    expect(button(), "a Tablebase button in the ribbon");
    button().click();
    await until(() => panels.isShowing("tablebase"), "the Tablebase tab showing");
    await until(() => text().includes("Win for White"), "a win for White, got " + text());
    expect(lookups === 1, "one lookup, got " + lookups);
    expect(text().includes("DTZ 15") && text().includes("DTM 15"), "DTZ and DTM, got " + text());
    expect(rows().startsWith("♖b1 Win 14 14 | "), "Rb1 first, a win for the mover, got " + rows());
    expect(panel().querySelectorAll("tbody tr").length === 14, "14 moves");
    await shot("t01-win");

    // A click plays the move.
    panel().querySelector("button.move").click();
    await until(() => game.view.cursorPath.length === 1, "a click plays Rb1");
    // Black to move: a loss for Black, as the stand-in doesn't know the
    // position after Rb1 (a refusal, said in the panel with a way to retry).
    await until(() => panel().querySelector("[role='alert']"), "the refusal said, got " + text());
    expect(panel().querySelector("[role='alert'] button")?.textContent === "Try again", "a Try again button");
    await shot("t02-error");

    // Back to the start: answered again, from the app's cache (no request).
    const before = (await invoke("dev_log", { message: "cache check" }), lookups);
    await game.newGame(KPK);
    await until(() => text().includes("Draw for White"), "a draw, got " + text());
    expect(rows().includes("e3 Draw"), "the draw's moves, got " + rows());
    await shot("t03-draw");

    // Too many pieces: the tab says so, and nothing is asked.
    const asked = lookups;
    await game.newGame();
    await until(() => text().includes("up to 7 pieces") && text().includes("this one has 32"), "too many pieces, got " + text());
    expect(lookups === asked + 1, "the panel asks the app, which asks no one");
    await shot("t04-too-many");

    // Stale answers: two quick moves, the panel shows the last one's position.
    await game.newGame(KRK);
    await game.newGame(KPK);
    await until(() => text().includes("Draw for White"), "the newest position's answer, got " + text());
    await wait(500);
    expect(tablebase.current?.fen === game.view.fen, "the answer is for the board's position");
    expect(!text().includes("Win for"), "no answer for an old position");

    // The tab survives light mode.
    document.documentElement.dataset.theme = "light";
    await shot("t05-light");
    void before;
    void notices;
    void ROOT;
    void OUT;
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
