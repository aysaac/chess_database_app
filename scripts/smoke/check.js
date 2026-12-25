// Smoke-test driver for checking and repairing a database (DB-12): the
// ribbon's Check database… on a sound one, on one with a temporary file left
// in it and Repair deleting that; then a database whose games.blob is
// overwritten while it's closed, which no longer opens: checked from the
// database manager, the files' error with nothing changed, Repair writing
// the header again and marking the games as deleted, all listed, and the
// database opening again. Light mode for the last dialog.
//
// The damage is made with what a page can do: a PGN export to a path inside
// the database's folder. Runs in an editor window the library opens (DB-07).
(async () => {
  const ROOT = "__ROOT__";
  const OUT = "__OUT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { db, game, api, invoke, appearance, jobs } = window.__chessdb;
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
  const until = async (cond, what, ms = 20000) => {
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

  const dialog = () => document.querySelector('[role="dialog"][aria-label="Check database"]');
  const text = (selector) => dialog()?.querySelector(selector)?.textContent.replace(/\s+/g, " ").trim() ?? "";
  const findings = () => [...(dialog()?.querySelectorAll(".finding .what") ?? [])].map((e) => e.textContent.trim());
  const button = (label) =>
    [...(dialog()?.querySelectorAll(".actions button") ?? [])].find((b) => b.textContent.trim() === label);
  const finished = (what) => until(() => button("Check again") && text(".summary"), what);
  const ribbonButton = (label) => document.querySelector(`.ribbon > .groups button[aria-label="${label}"]`);
  const damage = async (file) => {
    const job = await jobs.waitFor(await api.exportPgn(db.info.handle, file));
    expect(job.state === "done", "the export to " + file);
  };

  try {
    await log("start");
    // The one to damage, closed again.
    const victim = OUT + "/victim.chessdb";
    await db.createAt(victim);
    await db.importFrom(ROOT + "/testdata/pgn/variations.pgn");
    const victimGames = db.info.games;
    await db.ensureIndex();
    await wait(1000);
    await db.close();

    await db.createAt(OUT + "/smoke.chessdb");
    await db.importFrom(ROOT + "/testdata/pgn/variations.pgn");
    const b = ribbonButton("Check database…");
    expect(b && !b.disabled, "the ribbon's Check database… button, enabled");
    b.click();
    await finished("the check of a sound database");
    expect(text(".summary") === "smoke is sound", "a sound database: " + text(".summary") + findings());
    expect(!button("Repair"), "nothing to repair");
    await shot("01-sound");

    await damage(OUT + "/smoke.chessdb/games.ids.tmp");
    button("Check again").click();
    await until(() => findings().length === 1, "the leftover file");
    expect(findings()[0].startsWith("Warning 1 temporary file"), "a warning: " + findings());
    await shot("02-leftover");
    button("Repair").click();
    await until(() => text(".done").includes("Deleted 1 leftover file"), "what the repair changed");
    expect(text(".summary") === "smoke is sound" && !button("Repair"), "sound after the repair");
    await shot("03-repaired");
    button("Close").click();
    await until(() => !dialog(), "the dialog closed");

    // A closed database that doesn't open any more.
    await damage(victim + "/games.blob");
    ribbonButton("Database manager").click();
    const card = () => [...document.querySelectorAll(".browser .card")].find((c) => c.textContent.includes("victim"));
    await until(card, "the damaged database's card");
    card().click();
    const preview = () => document.querySelector(".browser .preview");
    await until(() => preview().textContent.includes("Couldn't read this database"), "it doesn't open");
    expect(!preview().textContent.includes("[object"), "a readable reason: " + preview().textContent);
    [...preview().querySelectorAll("button")].find((e) => e.textContent.trim() === "Check…").click();
    await finished("the check of its files");
    expect(text(".summary") === "victim is damaged", "damaged: " + text(".summary"));
    expect(findings().length === 1 && findings()[0].includes("games.blob"), "the blob file's error: " + findings());
    await shot("04-damaged");

    appearance.theme = "light";
    button("Repair").click();
    await until(() => text(".done").includes("Wrote the header of games.blob again"), "the header repaired");
    expect(
      text(".done").includes(`${victimGames} games marked as deleted`),
      "every game marked as deleted: " + text(".done"),
    );
    expect(text(".summary") === "victim has no errors, but 1 warning", "the warning that stays: " + text(".summary"));
    expect(!button("Repair"), "nothing more to repair: " + findings());
    dialog().querySelector(".done details").open = true;
    await shot("05-damaged-repaired");
    appearance.theme = "system";
    button("Close").click();
    await until(() => !dialog() && !preview().textContent.includes("Couldn't read"), "the preview opening it again");
    await shot("06-manager");
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e && e.stack ? e.stack : e));
  }
})();
