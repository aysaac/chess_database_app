// Smoke-test driver for Send to study… with "Keep this database in sync"
// (NET-13), against chess-net's stand-in Lichess, never the real one:
//
//   cargo run -p chess-net --example lichess_standin -- 18431 &
//   CHESSDB_LICHESS_URL=http://127.0.0.1:18431 CHESSDB_BROWSER=approve \
//     scripts/smoke/run.sh scripts/smoke/send-sync.js
//
// (A fresh stand-in: it makes one new study.) A database of the six
// round-trip games: sending two of them offers no sync and says why;
// sending all has it ticked, and one click makes an unlisted study, sends
// them and links the database (the ribbon says Sync). The dialog then says
// it's in sync already and sending the linked games there again is refused;
// Open Sync finds nothing to do, then four games added here to send. A
// second database sent to a study there already goes through the Sync
// preview, its three chapters with moves coming here (its empty one doesn't).
//
// The main window is the library (DB-07): there the driver only opens an
// editor window, which runs the same script and does the checks.
(async () => {
  const OUT = "__OUT__";
  const ROOT = "__ROOT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb) await wait(100);
  const { db, game, api, invoke, lichess } = window.__chessdb;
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
  const until = async (cond, what, ms = 15000) => {
    const end = Date.now() + ms;
    while (!cond() && Date.now() < end) await wait(100);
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

  const ribbonButton = (label) =>
    [...document.querySelectorAll(".ribbon > .groups button")].find((b) => b.getAttribute("aria-label") === label);
  const sendDialog = () => document.querySelector('.dialog[aria-label="Send games to a Lichess study"]');
  const syncDialog = () =>
    document.querySelector('.dialog[aria-label="Link to a Lichess study"], .dialog[aria-label="Sync with a Lichess study"]');
  const text = (el) => el?.textContent.replace(/\s+/g, " ").trim() ?? "";
  const button = (dialog, label) => [...(dialog()?.querySelectorAll("button") ?? [])].find((b) => text(b) === label);
  const status = (dialog) => text(dialog()?.querySelector(".status"));
  const keep = () => sendDialog().querySelector('input[name="study-keep"]');
  const openSend = async () => {
    await until(() => ribbonButton("Send to study…") && !ribbonButton("Send to study…").disabled, "Send to study… in the ribbon");
    ribbonButton("Send to study…").click();
    await until(sendDialog, "the send dialog");
  };
  const close = async (dialog) => {
    // A preview with something to do has Cancel instead.
    (button(dialog, "Close") ?? button(dialog, "Cancel")).click();
    await until(() => !dialog(), "the dialog closed");
  };
  const pickStudy = async (name) => {
    sendDialog().querySelectorAll('input[name="study-to"]')[1].click();
    const row = () => [...sendDialog().querySelectorAll(".study")].find((b) => text(b).startsWith(name));
    await until(row, name + " among the user's studies");
    row().click();
    await wait(200);
  };
  const newDatabase = async (name) => {
    await db.createAt(OUT + "/" + name + ".chessdb");
    await until(() => db.info?.name === name, name + " made");
    expect(await db.importFrom(ROOT + "/testdata/pgn/study-roundtrip.pgn"), "the games imported");
    await until(() => db.info.games === 6, "6 games: " + db.info.games);
  };

  try {
    await log("start");
    await newDatabase("Sent games");

    // ---- Some of the games: no sync, and why ----------------------------------
    lichess.exportDialog = { rows: db.selectionOf([[0, 2]]) };
    await until(sendDialog, "the send dialog for two games");
    button(sendDialog, "Log in to Lichess…").click();
    await until(() => lichess.username === "SmokeUser", "logged in as SmokeUser: " + lichess.loginError, 20000);
    await wait(200);
    expect(keep().disabled && !keep().checked, "sync off for some of the games");
    expect(text(sendDialog()).includes("Only available when sending the whole database"), "and why: " + text(sendDialog()));
    expect(button(sendDialog, "Send 2 games"), "a plain send");
    await shot("01-subset");
    await close(sendDialog);

    // ---- All of them, to a new study, kept in sync ----------------------------
    await openSend();
    expect(keep().checked && !keep().disabled, "sync on by default for the whole database");
    keep().click();
    await until(() => button(sendDialog, "Send 6 games"), "unticked: a plain send");
    keep().click();
    await until(() => button(sendDialog, "Send 6 games and sync"), "ticked: the button says so");
    sendDialog().querySelectorAll('input[name="study-visibility"]')[1].click();
    await shot("02-send-and-sync");
    button(sendDialog, "Send 6 games and sync").click();
    await until(
      () => status(sendDialog).includes("Synced with Sent games, a new study on Lichess: 6 games sent as new chapters"),
      "sent and linked: " + status(sendDialog),
      30000,
    );
    await until(() => ribbonButton("Sync"), "the ribbon says Sync");
    expect(![...sendDialog().querySelectorAll("button")].some((b) => text(b).startsWith("Send ")), "nothing more to send");
    await shot("03-sent-and-linked");
    await close(sendDialog);

    // ---- Linked already -------------------------------------------------------
    await openSend();
    await until(() => text(sendDialog()).includes("in sync with Sent games already"), "says it's linked: " + text(sendDialog()));
    expect(!keep(), "no second link offered");
    await pickStudy("Sent games");
    button(sendDialog, "Send 6 games").click();
    await until(() => status(sendDialog).includes("in that study already"), "a second copy refused: " + status(sendDialog));
    await shot("04-linked-already");
    button(sendDialog, "Open Sync").click();
    await until(() => !sendDialog() && syncDialog(), "the Sync dialog instead");
    await until(() => status(syncDialog).includes("Nothing to do"), "in step after the send: " + status(syncDialog));
    await close(syncDialog);
    expect(await db.importFrom(ROOT + "/testdata/pgn/lichess-study.pgn"), "four more games");
    await until(() => db.info.games === 10, "10 games: " + db.info.games);
    ribbonButton("Sync").click();
    await until(syncDialog, "the Sync dialog");
    await until(() => status(syncDialog).includes("4 new games here to send"), "the new games: " + status(syncDialog));
    await close(syncDialog);

    // ---- Another database, to a study there already ----------------------------
    await newDatabase("Second games");
    await until(() => ribbonButton("Link to a study…"), "the second isn't linked");
    await openSend();
    await pickStudy("Fixture study");
    expect(text(sendDialog()).includes("The chapters the study has now come here as new games"), "says what comes here");
    await shot("05-existing-study");
    button(sendDialog, "Preview sync…").click();
    await until(() => !sendDialog() && syncDialog(), "handed to the Sync dialog");
    await until(
      () => status(syncDialog).includes("6 new games here to send") && status(syncDialog).includes("3 new chapters on Lichess"),
      "the preview: " + status(syncDialog),
    );
    expect(db.info.games === 6, "nothing changed yet");
    await shot("06-existing-preview");
    button(syncDialog, "Link and sync").click();
    await until(() => status(syncDialog).includes("Synced with Fixture study"), "linked: " + status(syncDialog), 30000);
    await until(() => db.info.games === 9, "its chapters came here: " + db.info.games);
    await until(() => ribbonButton("Sync"), "the ribbon says Sync");
    await shot("07-existing-linked");
    await close(syncDialog);
    await log("done");
  } catch (e) {
    await log("FAILED: " + (e?.message ?? e));
    await shot("failed");
  }
})();
