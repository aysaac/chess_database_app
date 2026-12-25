// NET-15 against chess-net's stand-in ChessBase, never the real one (see
// README.md for how to start it, and to give the run its own Documents
// folder: the databases go there). New database, From ChessBase cloud: a
// wrong password refused, the login, the picker, the download of two
// databases, their cards in the library; then the editor window of one,
// which updates on opening: the game that changed and the new one come in,
// and Keep up to date… shows the login. Then a game edited and one made here
// are sent with its Send button, and a database with no sources is put in
// the cloud as a new one, in a window of its own.
//
// The script runs in every window (see library.js): the library's part
// first, then the editor's.
(async () => {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { db, invoke, api } = window.__chessdb;
  const log = (m) => invoke("dev_log", { message: String(m) });
  const shot = async (name) => {
    await wait(500);
    await log("shot:" + name);
    await wait(1200);
  };
  const expect = (ok, what) => {
    if (!ok) throw new Error("expected " + what);
  };
  const until = async (cond, what, tries = 200) => {
    for (let i = 0; i < tries && !(await cond()); i++) await wait(50);
    expect(await cond(), typeof what === "function" ? what() : what);
  };
  const dialog = () => document.querySelector("[role='dialog']");
  const text = () => dialog()?.textContent ?? "";
  const button = (label, root = document) =>
    [...root.querySelectorAll("button")].find((b) => b.textContent.trim().startsWith(label));
  const type = (input, value) => {
    input.value = value;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  };

  const library = async () => {
    const docs = await window.__TAURI_INTERNALS__.invoke("plugin:path|resolve_directory", { directory: 6 });
    expect(docs.startsWith("__OUT__"), "the run's own Documents folder, not " + docs);
    button("+ New database").click();
    await until(() => text().includes("From ChessBase cloud"), "the ChessBase card");
    await shot("choose");
    button("From ChessBase cloud", dialog()).click();
    await until(() => dialog()?.querySelector("input[type=password]"), "the login");
    const logIn = async (password) => {
      const [name, pass] = dialog().querySelectorAll("form input");
      type(name, "tester");
      type(pass, password);
      await wait(50);
      dialog().querySelector("form button").click();
    };
    await logIn("wrong");
    await until(() => text().includes("refused the login"), "the refusal");
    await shot("login-refused");
    await logIn("secret");
    await until(() => dialog().querySelectorAll(".databases li").length === 3, () => "three databases: " + text());
    const boxes = [...dialog().querySelectorAll(".databases input")];
    expect(boxes.map((b) => b.checked).join() === "true,true,false", "all but the clipboard picked");
    expect(button("Download 41 games", dialog()), "the picked games' total");
    await shot("pick");
    button("Download 41 games", dialog()).click();
    await until(() => dialog().querySelector("progress"), "the progress");
    await until(() => dialog().querySelector("progress")?.value > 0.1, "progress that moves");
    await shot("downloading");
    await until(() => text().includes("Downloaded."), () => "the end: " + text(), 600);
    expect(text().includes("Repertoire: 40 new games"), "what came: " + text());
    await shot("downloaded");
    button("Close", dialog()).click();
    await until(() => document.querySelectorAll(".card .cloud-badge").length === 2, "two cloud cards");
    const card = [...document.querySelectorAll(".card")].find((c) => c.textContent.includes("Repertoire"));
    expect(/40 games/.test(card.textContent) && /Updated just now/.test(card.textContent), card.textContent);
    card.click();
    await until(() => document.querySelector(".pv-header"), "the preview");
    await shot("library");
    // Picked again, what is here can't be downloaded twice.
    button("+ New database").click();
    await until(() => text().includes("From ChessBase cloud"), "the chooser again");
    button("From ChessBase cloud", dialog()).click();
    await until(() => text().split("Already here").length === 3, () => "two here already: " + text());
    await shot("already-here");
    button("Cancel", dialog()).click();
    await log("library part passed");
    await api.openEditorWindow(db.recent.find((r) => r.name === "Repertoire").path);
  };

  const editor = async () => {
    await until(() => db.info, "a database", 400);
    if (db.info.name === "Mine") return upload();
    await until(() => db.info?.name === "Repertoire", "the database in its window", 400);
    // It updates on opening; the stand-in changed game 1 and added one.
    await until(() => db.info.games === 41 && db.syncInfo?.lastResult?.includes("updated"), () =>
      "the update: " + db.info.games + " " + db.syncInfo?.lastResult, 400);
    expect(db.syncInfo.lastResult === "Repertoire: 1 new game, 1 updated", db.syncInfo.lastResult);
    await shot("updated");
    // Nothing more there: another update says so.
    await db.update();
    expect(db.syncInfo.lastResult === "Repertoire: nothing new", db.syncInfo.lastResult);
    const keep = document.querySelector(".ribbon > .groups [aria-label^='Keep up to date']");
    expect(keep, "the ribbon's Keep up to date…");
    keep.click();
    await until(() => text().includes("Logged in to ChessBase as Tester"), () => "the login there: " + text());
    expect(text().includes("Repertoire in ChessBase's cloud"), text());
    await until(() => text().includes("ChessBase has the games as they are here."), () => "nothing to send: " + text());
    expect(button("Send to ChessBase", dialog()).disabled, "no sending of nothing");
    await shot("keep-up-to-date");
    button("Cancel", dialog()).click();

    // One edited, one new: sent from the same dialog.
    const handle = db.info.handle;
    const opened = await api.openGame(handle, 1, 1);
    await api.setComment(opened.session, opened.cursorPath.at(-1), "after", "edited here");
    await api.saveGame(opened.session, "replace");
    const made = await api.newGame();
    await api.playMove(made.session, "b2", "b3");
    await api.saveGame(made.session, "new", handle);
    await db.refresh();
    keep.click();
    await until(() => text().includes("Not in ChessBase yet: 1 new game and 1 edited here."), () => "the counts: " + text());
    await until(() => !button("Send to ChessBase", dialog()).disabled, "the login, for Send");
    await shot("to-send");
    button("Send to ChessBase", dialog()).click();
    const sent = "Repertoire: sent 1 new game, sent 1 edited here";
    await until(() => db.syncInfo?.lastResult === sent, () => "sent: " + db.syncInfo?.lastResult, 400);
    expect(db.info.games === 42, "no game twice: " + db.info.games);
    await shot("sent");
    keep.click();
    await until(() => text().includes("ChessBase has the games as they are here."), () => "all sent: " + text());
    button("Cancel", dialog()).click();

    const mine = await api.createDb("__OUT__/Mine.chessdb");
    await api.saveGame(made.session, "new", mine.handle);
    await log("sending part passed");
    await api.openEditorWindow("__OUT__/Mine.chessdb");
  };

  const upload = async () => {
    // Three windows side by side: the ribbon's Database group is a menu.
    const keep = () =>
      [...document.querySelectorAll("button")].find(
        (b) => b.checkVisibility() && (b.getAttribute("aria-label") ?? b.textContent).trim().startsWith("Keep up to date"),
      );
    if (!keep()) button("Database", document.querySelector(".ribbon > .groups")).click();
    await until(() => keep() && !keep().disabled, "the ribbon's Keep up to date…");
    keep().click();
    await until(() => text().includes("Add a source"), "the sources");
    [...dialog().querySelectorAll(".kinds label")].find((l) => l.textContent.includes("ChessBase cloud")).click();
    await until(() => button("Make it in ChessBase and send", dialog()), () => "the upload: " + text());
    await shot("upload");
    button("Make it in ChessBase and send", dialog()).click();
    await until(() => db.syncInfo?.lastResult === "Mine: sent 1 new game", () => "uploaded: " + db.syncInfo?.lastResult, 400);
    await shot("uploaded");
    await db.update();
    expect(db.syncInfo.lastResult === "Mine: nothing new" && db.info.games === 1, db.syncInfo.lastResult);
    const again = await api.chessbaseDatabases();
    expect(again.filter((d) => d.name === "Mine").length === 1, "one Mine in the cloud");
    await log("done");
  };

  try {
    await until(() => document.querySelector(".home") || document.querySelector(".ribbon"), "a shell", 400);
    await (document.querySelector(".home") ? library() : editor());
  } catch (e) {
    await shot("failed");
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
