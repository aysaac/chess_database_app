// Update, Pull and Push (NET-16) against a chess-server of the run's own and
// chess-net's stand-in Lichess, never real ones: scripts/smoke/update.sh
// starts both and runs this. Two copies, A and B, of one empty server
// database: games made in A go there with the ribbon's Update and come to B;
// a pull sends nothing, a push brings nothing in; edited in both, both
// versions end up everywhere, once. Then a database linked to a study: Pull,
// Push and Update from the same button. Shots of the button and its menu.
//
// The main window is the library (DB-07): there the driver only opens an
// editor window, which runs the same script and does the checks.
(async () => {
  const OUT = "__OUT__";
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { db, api, invoke, jobs, lichess } = window.__chessdb;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const shot = async (name) => {
    await wait(400);
    await log("shot:" + name);
    await wait(1000);
  };
  const expect = (ok, what) => {
    if (!ok) throw new Error("expected " + what);
  };
  const until = async (cond, what, ms = 15000) => {
    const end = Date.now() + ms;
    while (!(await cond()) && Date.now() < end) await wait(50);
    expect(await cond(), typeof what === "function" ? what() : what);
  };
  if (document.querySelector(".home")) {
    await api.openEditorWindow(null);
    return;
  }
  const text = (el) => el?.textContent.replace(/\s+/g, " ").trim() ?? "";
  const main = () => document.querySelector(".ribbon > .groups .dropdown.sync .rb");
  const items = () => [...document.querySelectorAll(".ribbon > .groups .dropdown.sync [role=menuitem]")];
  const label = () => main()?.getAttribute("aria-label");
  const idle = () => until(() => !db.syncing, "the sync's end", 30000);
  const pick = async (start) => {
    document.querySelector(".ribbon > .groups .dropdown.sync .arrow").click();
    await until(() => items().length, "the menu");
    const item = items().find((b) => text(b).startsWith(start));
    expect(item && !item.disabled, start + " in the menu: " + items().map(text));
    item.click();
    await wait(50);
    await idle();
  };
  const update = async () => {
    main().click();
    await wait(50);
    await idle();
  };
  const make = async (move) => {
    const made = await api.newGame();
    await api.playMove(made.session, ...move);
    await api.saveGame(made.session, "new", db.info.handle);
    await api.closeSession(made.session);
    await db.refresh();
  };
  const edit = async (id, comment) => {
    const opened = await api.openGame(db.info.handle, id, id);
    await api.setComment(opened.session, 0, "after", comment);
    await api.saveGame(opened.session, "replace");
    await api.closeSession(opened.session);
    await db.refresh();
  };
  const pgns = async () => {
    const out = [];
    // Closed again: a sync with a study leaves open games alone.
    for (let i = 0; i < db.info.games; i++) {
      const { session } = await api.openGame(db.info.handle, i, i);
      out.push(await api.gamePgn(session));
      await api.closeSession(session);
    }
    return out;
  };
  const result = () => db.syncInfo?.lastResult;

  try {
    // ---- Two copies of a server's database ----------------------------------
    await api.serverSignIn("__SERVER__", "tester", "smoke password 1");
    const [there] = await api.serverDatabases();
    expect(there.name === "Team" && there.games === 0, "the empty Team: " + JSON.stringify(there));
    const account = await api.serverAccount();
    const source = {
      kind: "server", url: account.url, username: account.username, database: there.id, name: there.name,
      next: null, epoch: null, seq: null,
    };
    const paths = { A: OUT + "/A.chessdb", B: OUT + "/B.chessdb" };
    for (const path of Object.values(paths)) {
      const info = await api.createDb(path);
      await api.setDbSync(info.handle, [source], false, null, "keepLatest");
    }
    const open = async (name) => {
      await db.openAt(paths[name]);
      await until(() => db.info?.name === name && db.syncInfo && db.outgoing, "open: " + name);
      await idle();
    };
    await open("A"); // never updated: its first update runs now
    await until(() => db.syncInfo.lastUpdate !== null, "the first update");
    expect(label() === "Update", "nothing to send: " + label());
    await shot("in-step");

    await make(["e2", "e4"]);
    await make(["d2", "d4"]);
    await until(() => label() === "Update ↑2", () => "two to send: " + label());
    await pick("Pull only");
    expect(result() === "No new games from Team on __HOST__", "a pull sends nothing: " + result());
    await until(() => label() === "Update ↑2", () => "still two: " + label());
    document.querySelector(".ribbon > .groups .dropdown.sync .arrow").click();
    await until(() => items().length, "the menu");
    await shot("menu");
    document.querySelector(".ribbon > .groups .dropdown.sync .arrow").click();
    await update();
    expect(result().endsWith("2 games made here sent"), "sent: " + result());
    await until(() => label() === "Update", () => "all sent: " + label());

    await open("B");
    await until(() => db.info.games === 2, () => "A's games in B: " + db.info.games);
    // A push alone brings nothing in: A gets one more first.
    await open("A");
    await make(["c2", "c4"]);
    await update();
    expect(db.info.games === 3, "none twice in A: " + db.info.games);
    await open("B");
    await make(["g1", "f3"]);
    await edit(0, "from B");
    await until(() => label() === "Update ↑2", () => "one new, one edited: " + label());
    await pick("Push only (2)");
    expect(result() === "Team on __HOST__: 1 edited game sent, 1 game made here sent", "pushed: " + result());
    expect(db.info.games === 3, "nothing came in: " + db.info.games);
    await update();
    expect(db.info.games === 4, "A's third game now: " + db.info.games);

    // Edited in both: both versions stay, everywhere.
    await edit(1, "B's words");
    await update();
    await open("A");
    await edit(1, "A's words");
    await update();
    expect(result().includes("kept as a new game here") && result().includes("1 game made here sent"), "both: " + result());
    await open("B");
    await update();
    const inB = await pgns();
    await open("A");
    await update();
    const inA = await pgns();
    expect(inA.length === 5 && inB.length === 5, "five in each: " + inA.length + " " + inB.length);
    expect([...inA].sort().join() === [...inB].sort().join(), "the same games in both");
    for (const words of ["from B", "B's words", "A's words"]) {
      expect(inA.filter((p) => p.includes(words)).length === 1, words + " once");
    }
    await until(() => label() === "Update", () => "in step: " + label());
    // Games copied in from another database are new to the server too.
    const other = await api.createDb(OUT + "/Other.chessdb");
    const made = await api.newGame();
    await api.playMove(made.session, "a2", "a3");
    await api.saveGame(made.session, "new", other.handle);
    await db.openAt(OUT + "/Other.chessdb");
    await until(() => db.info?.name === "Other" && db.outgoing, "Other open");
    expect(label() === "Update", "not connected: " + label());
    const rows = { ranges: [[0, 1]], sort: { key: "id", descending: false } };
    const copied = await jobs.waitFor(await api.copyGames(db.info.handle, rows, paths.A, false, "copy"));
    expect(copied.state === "done", "copied: " + JSON.stringify(copied));
    await open("A");
    await until(() => label() === "Update ↑1", () => "the copied game is new there: " + label());
    await update();
    expect(result().endsWith("1 game made here sent"), "the copied game sent: " + result());
    await log("server part passed");

    // ---- A database linked to a Lichess study -------------------------------
    await db.createAt(OUT + "/Study.chessdb");
    await until(() => db.info?.name === "Study", "Study made");
    await make(["e2", "e4"]);
    await make(["d2", "d4"]);
    await lichess.login();
    await until(() => lichess.username === "SmokeUser", () => "logged in: " + lichess.loginError, 20000);
    const done = await jobs.waitFor(await api.studySyncSendNew(db.info.handle, "Study", "private"));
    expect(done.state === "done", "linked: " + JSON.stringify(done));
    await db.openAt(OUT + "/A.chessdb");
    await db.openAt(OUT + "/Study.chessdb");
    await until(() => db.info?.name === "Study" && db.outgoing?.canPush, "Study again, linked");
    expect(label() === "Update", "in step: " + label());
    await make(["c2", "c4"]);
    await until(() => label() === "Update ↑1", () => "one to send: " + label());
    await api.lichessStudies("SmokeEditFirst");
    await wait(600);
    await pick("Push only (1)");
    await until(() => label() === "Update", () => "pushed: " + label());
    expect(!(await pgns())[0].includes("Edited on Lichess"), "a push brings nothing in");
    await make(["g1", "f3"]);
    await until(() => label() === "Update ↑1", () => "one more: " + label());
    await shot("study");
    const tab = await api.openGame(db.info.handle, 0, 0);
    await update();
    expect(text(document.body).includes("open in a tab: close it and sync again"), "the open game told of");
    await shot("left-open");
    await api.closeSession(tab.session);
    await update();
    expect((await pgns())[0].includes("Edited on Lichess"), "Lichess's edit came in");
    await until(() => label() === "Update", () => "and the game went: " + label());
    await log("done");
  } catch (e) {
    await shot("failed");
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
