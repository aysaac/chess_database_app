// Smoke-test driver for courses (TRN-07), on the made-up course in
// testdata/course/sample-course: adding it in the library, finding it again,
// a folder that isn't one, its row in the library; then in its editor window
// the panel and a text, game links opening the right games with their
// comments, a database link, a position set up on the board, and closing it.
// Also what went wrong in review: following a link keeps the keyboard focus,
// an edited game saves into its own database after a link went to another
// one, and databases switched while one is slow to close or open end on the
// last one asked for.
// With a real ChessBase course linked at
// testdata/large/courses/DemchenkoSilenceTheSicilian, every one of its links
// into the app is followed in a window of its own.
(async () => {
  const ROOT = "__ROOT__";

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  while (!window.__chessdb?.course) await wait(100);
  const { db, game, api, invoke, jobs, course } = window.__chessdb;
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
  const until = async (cond, what, seconds = 10) => {
    for (let i = 0; i < seconds * 20 && !(await cond()); i++) await wait(50);
    expect(await cond(), what);
  };
  window.addEventListener("error", (e) => log("window error: " + e.message));
  window.addEventListener("unhandledrejection", (e) =>
    log("unhandled rejection: " + (e.reason?.message ?? JSON.stringify(e.reason))),
  );
  const $ = (s) => document.querySelector(s);
  const $$ = (s) => [...document.querySelectorAll(s)];
  const link = (title) => {
    const b = $$(".course button.link").find((x) => x.textContent.trim() === title);
    expect(b, "a link " + title);
    return b;
  };
  const section = async (title) => {
    const b = $$(".course .section").find((x) => x.textContent.trim() === title);
    expect(b, "the section " + title);
    if (b.getAttribute("aria-expanded") !== "true") b.click();
    await until(() => b.getAttribute("aria-expanded") === "true", title + " unfolded");
  };
  const shown = (text) => $("#app").textContent.includes(text);
  const noError = () => !shown("not found");
  const realDone = async () => (await api.uiPrefs()).values.smokeRealCourse === true;

  async function library() {
    if (!sessionStorage.getItem("course-added")) {
      await log("library: adding the course");
      const buttons = $$(".home header button").map((b) => b.textContent.trim());
      expect(buttons.includes("Open course…"), "an Open course… button, got " + buttons);
      const add = async (path) => {
        const added = await api.addCourse(path);
        if (added.job !== null) {
          const done = await jobs.waitFor(added.job);
          expect(done.state === "done", "the course added, got " + JSON.stringify(done));
        }
        return added;
      };
      const sample = ROOT + "/testdata/course/sample-course";
      const first = await add(sample);
      expect(first.job !== null, "a job adding it");
      const again = await add(sample);
      expect(again.job === null && again.path === first.path, "the same course found again");
      const refused = await api.addCourse(ROOT + "/testdata/pgn").then(
        () => "nothing",
        (e) => e.message,
      );
      expect(refused.includes("isn't a course"), "another folder refused, got " + refused);
      await add(ROOT + "/testdata/large/courses/DemchenkoSilenceTheSicilian").catch((e) =>
        log("no real course: " + e.message),
      );
      sessionStorage.setItem("course-added", "1");
      location.reload();
      return;
    }
    await until(() => $$(".mini-row").some((r) => r.textContent.includes("Sample course")), "the course's row");
    await shot("01-library");
    for (const row of $$(".mini-row")) {
      row.click();
      await wait(500);
    }
  }



  async function realCourse() {
    let games = 0;
    let others = 0;
    for (const [i, s] of course.info.sections.entries()) {
      course.section = i;
      for (const l of s.items.flatMap((x) => x.links)) {
        if (l.target.kind === "web") continue;
        await course.follow(l);
        expect(course.opened === l, `the link ${s.title} / ${l.title} to open`);
        if (l.target.kind === "game") games++;
        else others++;
      }
    }
    await section(course.info.sections[1].title);
    $(".course .link").click();
    await until(() => !course.busy && game.view?.source, "the first lesson's game");
    await shot("10-real");
    expect(noError(), "no error from the databases switched away from");
    await log(`real course: ${games} games and ${others} databases and positions open`);
    await api.setUiPref("smokeRealCourse", true);
  }

  async function sampleCourse() {
    expect($(".course h2").textContent === "Sample course: the Alapin", "the title");
    expect($(".course header .soft").textContent === "Sample Author", "the author");
    const text = $(".course article.text").textContent;
    expect(text.includes("Welcome to the sample & more"), "the text, got " + text);
    expect(!text.includes("alert"), "no script in the text");
    expect($(".course .bold").textContent === "Welcome", "bold text");
    const board = $(".board-square").getBoundingClientRect();
    expect(board.left >= $(".course").getBoundingClientRect().right, "the board clear of the course");
    expect(document.documentElement.scrollWidth <= innerWidth, "no sideways scroll");
    await shot("02-course");

    await section("Chapter 1 - 2...d5");
    const analyses = $$(".course .link").filter((b) => b.textContent.trim() === "Analysis");
    expect(analyses.length === 2, "two games linked, got " + analyses.length);
    analyses[0].click();
    await until(() => shown("Black hits the centre."), "the lesson's game with its comments");
    await until(() => analyses[0].getAttribute("aria-current") === "true", "the link marked");
    analyses[1].click();
    await until(() => shown("another round"), "the model game, of round 4");
    await until(() => !course.busy, "the link followed");
    await shot("03-game");

    // An edited game goes back to its own database.
    analyses[0].focus();
    analyses[0].click();
    await until(() => shown("Black hits the centre.") && !course.busy, "the lesson's game again");
    expect(document.activeElement === analyses[0], "the focus still on the link");
    const edited = game.session;
    await game.setHeaders({ ...game.view.headers, event: "Edited here" });
    await section("Practice");
    link("Tactics").click();
    await until(() => db.info?.name === "Tactics" && !course.busy, "Tactics in the list");
    expect(game.session === edited && game.view.dirty, "the edited game still on the board");
    const tactics = db.info.games;
    await game.save();
    expect(!game.view.dirty && db.info.games === tactics, "saved, and not into Tactics");
    await section("Chapter 1 - 2...d5");
    $$(".course .link")[0].click();
    await until(() => db.info?.name === "Analysis" && !course.busy, "Analysis back");
    expect(game.session === edited && db.info.games === 3, "the same tab, and no copy of its game");
    expect(game.view.source.db === db.info.handle, "the tab is the open database's game");
    const { rows } = await api.listGames(db.info.handle, { key: "id", descending: false }, 0, 10);
    expect(rows[game.view.source.game].event === "Edited here", "the edit in Analysis");

    // Switching back and forth while one is slow to close, and to open.
    const [a, t] = course.info.databases.map((d) => d.path);
    const { closeDb, openDb } = api;
    api.closeDb = (h) => wait(400).then(() => closeDb(h));
    api.openDb = (p) => wait(p === a ? 300 : 0).then(() => openDb(p));
    await Promise.all([db.open(t), db.open(a), db.open(t), db.open(a)]);
    expect(db.info.path === a, "the last one asked for, got " + db.info.name);
    await api.dbInfo(db.info.handle);
    Object.assign(api, { closeDb, openDb });

    // A move made while the tabs' databases are looked up isn't taken back.
    const { gameView } = api;
    let asked = false;
    api.gameView = async (s) => {
      const view = await gameView(s);
      asked = true;
      await wait(400);
      return view;
    };
    const first = game.notation.moves[0].id;
    const switched = db.open(t);
    await until(() => asked, "the tab looked up");
    await game.goto(first);
    await switched;
    expect(game.view.cursor === first, "still at the move gone to, got " + game.view.cursor);
    api.gameView = gameView;

    await section("Practice");
    link("Tactics").click();
    await until(() => db.info?.name === "Tactics" && !course.busy, "Tactics in the list");
    link("Play it out").click();
    await until(() => game.view && !game.view.source && !course.busy, "the position on the board");
    await shot("04-position");

    if ((await api.listCourses()).length > 1) await until(realDone, "the real course's window to finish", 60);
    $(".course .close").click();
    await until(() => !$(".course"), "the course closed");
    expect(db.info?.name === "Tactics", "its database still open");
    expect(noError(), "no error shown");
    await log("done");
  }

  try {
    if ($(".home")) return await library();
    await until(() => course.info && db.info && !course.busy && $(".course"), "the course and a database open");
    await (course.info.title.startsWith("Sample") ? sampleCourse() : realCourse());
  } catch (e) {
    await log("FAILED: " + (e?.message ?? JSON.stringify(e)) + "\n" + (e?.stack ?? ""));
  }
})();
