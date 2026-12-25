// Smoke-test driver for files dropped on a window (IO-09). A driver can't
// drag files from a file manager, so it sends the events Tauri sends for one
// (tauri://drag-enter, drag-over, drag-leave, drag-drop, with paths): all
// but the OS and webview part of a drop runs as for a real one.
// - The library window: the overlay (import, open, can't open), a drag that
//   leaves, drags without files, a file it can't open, and two PGN files
//   into a new database, which opens in a window that imports them.
// - That editor window: the overlay over an open dialog, files into the open
//   database in order (one that fails not stopping the rest, a file named
//   twice, one that can't be opened), a name that's taken and then a new
//   database in a window of its own, a database folder in another window.
// - A blank editor window: a database folder opens in it.
// The script runs in every window; the `smokeStep` pref says which part.
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.fileDrop) await wait(100);
  const { db, game, api, invoke, fileDrop, jobs, win } = window.__chessdb;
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
    expect(await cond(), typeof what === "function" ? what() : what);
  };
  window.addEventListener("error", (e) => log("window error: " + e.message));
  window.addEventListener("unhandledrejection", (e) =>
    log("unhandled rejection: " + (e.reason?.message ?? JSON.stringify(e.reason))),
  );

  const drag = (type, paths) =>
    invoke("plugin:event|emit_to", {
      target: { kind: "Webview", label: win.label },
      event: "tauri://drag-" + type,
      payload: type === "leave" ? null : { paths, position: { x: 400, y: 300 } },
    });
  const overlay = () => document.querySelector(".overlay strong")?.textContent;
  const dialog = () => document.querySelector("[role='dialog']");
  const button = (label) => [...dialog().querySelectorAll("button")].find((b) => b.textContent.trim() === label);
  /** Drags `paths` over the window, checks the overlay, and drops them. */
  const drop = async (paths, title) => {
    await drag("enter", paths);
    await drag("over", paths);
    await until(() => overlay() === title, () => `the overlay "${title}", got ` + overlay());
    await drag("drop", paths);
    await until(() => !overlay(), "no overlay after the drop");
  };
  const fixture = (name) => ROOT + "/testdata/pgn/" + name;
  const notice = () => document.querySelector("footer .notice")?.textContent.trim() ?? "";
  const windows = async () => (await api.listWindows()).length;
  const step = (name) => api.setUiPref("smokeStep", name);

  try {
    const part = (await api.uiPrefs()).values.smokeStep ?? "library";
    if (document.querySelector(".home")) {
      await log("library window");
      await drag("enter", [fixture("variations.pgn")]);
      await until(() => overlay() === "Drop to import", "the overlay");
      await shot("01-overlay-library");
      await drag("leave");
      await until(() => !overlay(), "no overlay once the drag leaves");
      // Drags within the page: a link (Linux), text (Windows: no paths).
      await drag("enter", ["https://lichess.org/"]);
      await drag("drop", []);
      await wait(300);
      expect(!overlay() && !dialog(), "nothing for a drag without files");

      await drop([ROOT + "/README.md", ROOT + "/testdata"], "Can't open these files");
      await until(() => dialog()?.textContent.includes("not a database"), "why each can't be opened");
      await shot("02-cant-open");
      button("Close").click();
      await until(() => !dialog(), "the dialog closed");

      await drop([fixture("lichess.pgn"), fixture("setup.pgn")], "Drop to import");
      await until(dialog, "the import dialog");
      expect(!dialog().querySelector("input[type=radio]"), "no open database to choose here");
      expect(/lichess( \d+)?\.chessdb$/.test(fileDrop.target), "a database named after the first file, got " + fileDrop.target);
      fileDrop.target = OUT + "/dropped.chessdb";
      await shot("03-library-dialog");
      await step("editor");
      button("Import").click();
      await until(() => !dialog(), "the dialog closed");
      return;
    }

    if (part === "editor") {
      await step("idle");
      await until(() => db.info?.name === "dropped", "the new database open here");
      await until(() => notice().includes("from 2 files"), () => "a summary, got " + notice());
      const first = db.info.games;
      await log(first + " games from two files: " + notice());
      expect(first === 4, "1 + 3 games");

      // Files for the failures: a .cbh that isn't one, and a compressed file.
      await jobs.waitFor(await api.exportPgn(db.info.handle, OUT + "/broken.cbh"));
      await jobs.waitFor(await api.exportPgn(db.info.handle, OUT + "/games.pgn.zst"));

      // Over a dialog: the overlay says to close it, and a drop does nothing.
      await drop([OUT + "/broken.cbh"], "Drop to import");
      await until(dialog, "the import dialog");
      await drop([fixture("reference.pgn")], "Close the dialog first");
      expect(dialog().textContent.includes("broken.cbh") && !dialog().textContent.includes("reference"), "the same dialog");
      button("Cancel").click();
      await until(() => !dialog(), "the dialog closed");

      const files = [fixture("variations.pgn"), OUT + "/broken.cbh", OUT + "/games.pgn.zst", fixture("setup.pgn"), fixture("setup.pgn")];
      const labels = [];
      const stop = jobs.onProgress((j) => j.kind === "import" && labels.at(-1) !== j.label && labels.push(j.label));
      await drop(files, "Drop to import");
      await until(dialog, "the import dialog");
      expect(dialog().textContent.includes("compressed"), "the compressed file explained");
      expect(dialog().querySelector("input[value=open]").checked, "the open database first");
      await shot("04-editor-dialog");
      button("Import").click();
      await until(() => notice().includes("Couldn't import broken.cbh"), () => "the failed file named, got " + notice());
      stop();
      await log("jobs: " + labels.join(", ") + "; " + notice());
      expect(notice().includes("from 2 of 3 files"), "the other two imported");
      expect(db.info.games === first + 5, "2 + 3 more games, got " + db.info.games);
      await shot("05-imported");

      // A new database: a name that's taken, then a window of its own.
      await drop([fixture("variations.pgn")], "Drop to import");
      await until(dialog, "the import dialog");
      dialog().querySelector("input[value=new]").click();
      fileDrop.target = OUT + "/dropped.chessdb";
      await wait(50);
      button("Import").click();
      await until(() => dialog().querySelector(".error")?.textContent.includes("already a database"), "the name is taken");
      await shot("06-name-taken");
      fileDrop.target = OUT + "/second.chessdb";
      const before = await windows();
      button("Import").click();
      await until(async () => (await windows()) === before + 1, "a window for the new database");
      await until(async () => (await api.peekDatabase(OUT + "/second.chessdb", 1)).total > 0, "its games imported");
      expect(db.info.name === "dropped", "this window keeps its database");

      await drop([OUT + "/second.chessdb"], "Drop to open");
      await until(async () => (await windows()) === before + 2, "a window for the dropped database");
      expect(!dialog() && db.info.name === "dropped", "no questions, and this window keeps its database");
      await wait(1500);
      await step("blank");
      await api.openEditorWindow(null);
      return;
    }

    if (part === "blank") {
      expect(!db.info, "no database here");
      const before = await windows();
      await drop([OUT + "/second.chessdb"], "Drop to open");
      await until(() => db.info?.name === "second", "the database opened here");
      expect((await windows()) === before, "no new window");
      await log("done");
    }
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)));
  }
})();
