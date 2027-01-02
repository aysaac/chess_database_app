import { flushSync, mount } from "svelte";
import { LogicalSize, getCurrentWindow } from "@tauri-apps/api/window";
import "@fontsource-variable/source-serif-4/opsz.css";
import "@fontsource-variable/source-serif-4/opsz-italic.css";
import "@fontsource/ibm-plex-sans-condensed/400.css";
import "@fontsource/ibm-plex-sans-condensed/500.css";
import "@fontsource/ibm-plex-sans-condensed/600.css";
import "@lichess-org/chessground/assets/chessground.base.css";
import "@lichess-org/chessground/assets/chessground.cburnett.css";
import "./app.css";
import "./app-colors.css";
import "./board-theme.css";
import "./board-background.css";
import App from "./App.svelte";
import LibraryHome from "./lib/components/LibraryHome.svelte";
import PlayZone from "./lib/components/play/PlayZone.svelte";
import { applyAppearance } from "./lib/stores/appearance.svelte";
import { prefs } from "./lib/stores/prefs.svelte";
import { handleClose } from "./lib/windowClose";

// The library (DB-07) is the app's main window; opening a database or
// starting a new game spawns a separate "editor-…" window for it
// (commands::window::open_editor_window), so several can be open side by
// side. The Play zone (PLAY-13) has a window of its own, "play". Any other
// window is an editor.
const SHELLS: Record<string, typeof App> = { main: LibraryHome, play: PlayZone };
const shell = SHELLS[getCurrentWindow().label] ?? App;

// Every window starts the same way, whichever shell it shows: the saved
// preferences first (kept in step with the other windows from then on), then
// the theme from them, then the shell. So no shell reads a default where a
// preference is saved, and no window flashes the wrong theme. If the read
// fails or doesn't answer, `init` gives up waiting after two seconds and
// the window shows anyway; the preferences fill in when a later read
// succeeds (prefsLedger.ts). Closing any window saves its last changes
// (windowClose.ts).
async function start() {
  void handleClose().catch((e) => console.error("couldn't watch for this window closing:", e));
  await prefs.init();
  applyAppearance();
  mount(shell, { target: document.getElementById("app")! });
  if (import.meta.env.DEV) await exposeStores();
}

// Dev builds expose the stores so smoke-test scripts can drive the UI
// (see CHESSDB_SMOKE in src-tauri/src/lib.rs). Only once the shell is
// mounted: drivers look at the page as soon as they find these.
async function exposeStores() {
  const [
    { db },
    { cross },
    { game },
    { jobs },
    { analysis },
    { tree },
    { panels },
    { dock },
    { reference },
    { plans },
    { onboarding },
    { notices },
    { library },
    { appearance },
    { online },
    { lichess },
    { api },
    { invoke },
  ] = await Promise.all([
    import("./lib/stores/db.svelte"),
    import("./lib/stores/cross.svelte"),
    import("./lib/stores/game.svelte"),
    import("./lib/stores/jobs.svelte"),
    import("./lib/stores/analysis.svelte"),
    import("./lib/stores/tree.svelte"),
    import("./lib/stores/panels.svelte"),
    import("./lib/stores/dock.svelte"),
    import("./lib/stores/reference.svelte"),
    import("./lib/stores/plans.svelte"),
    import("./lib/stores/onboarding.svelte"),
    import("./lib/stores/notify.svelte"),
    import("./lib/stores/library.svelte"),
    import("./lib/stores/appearance.svelte"),
    import("./lib/stores/online.svelte"),
    import("./lib/stores/lichess.svelte"),
    import("./lib/api"),
    import("@tauri-apps/api/core"),
  ]);
  Object.assign(window, {
    __chessdb: {
      db, game, jobs, analysis, prefs, tree, panels, dock, reference, plans, onboarding, notices, library, appearance,
      online, lichess, api, invoke,
      win: getCurrentWindow(),
      LogicalSize,
    },
  });
  // The opening book (IO-06).
  const { book } = await import("./lib/stores/book.svelte");
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { book });
  // The online tablebase (NET-07).
  const { tablebase } = await import("./lib/stores/tablebase.svelte");
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { tablebase });
  // Files dropped on the window (IO-09).
  const { fileDrop } = await import("./lib/stores/fileDrop.svelte");
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { fileDrop });
  // The online trees (OPEN-02).
  const { explorer } = await import("./lib/stores/explorer.svelte");
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { explorer });
  // The search across databases (SRCH-13), and courses (TRN-07).
  const { course } = await import("./lib/stores/course.svelte");
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { cross, course });
  // The clip database (DB-14).
  const { clip } = await import("./lib/stores/clip.svelte");
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { clip });
  // A player's dossier (REF-01).
  const { dossier } = await import("./lib/stores/dossier.svelte");
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { dossier });
  // The ribbon (UI-20), and any of its buttons by its aria-label (or a test
  // of it), on the page showing or else on the first page that has it, which
  // then shows. Undefined when no page does.
  const { ribbon, RIBBON_PAGES } = await import("./lib/stores/ribbon.svelte");
  const ribbonButton = (label: string | ((label: string) => boolean)) => {
    const is = typeof label === "string" ? (l: string) => l === label : label;
    const find = () =>
      [...document.querySelectorAll<HTMLButtonElement>(".ribbon > .groups button")].find((b) =>
        is(b.getAttribute("aria-label") ?? ""),
      );
    if (!ribbon.open) flushSync(() => (ribbon.open = true));
    const here = ribbon.page;
    let button = find();
    for (const { id } of RIBBON_PAGES) {
      if (button) return button;
      flushSync(() => (ribbon.page = id));
      button = find();
      // A narrow window: it may be in a collapsed group, whose menu then stays open.
      for (const group of button ? [] : document.querySelectorAll<HTMLButtonElement>(".ribbon > .groups .group > .group-menu > button")) {
        flushSync(() => group.click());
        if ((button = find())) break;
        flushSync(() => group.click());
      }
    }
    if (!button) flushSync(() => (ribbon.page = here));
    return button;
  };
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { ribbon, ribbonButton });
  // Assisted analysis (ENG-10).
  const { assist } = await import("./lib/stores/assist.svelte");
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { assist });
  // App updates (INF-05).
  const { appUpdate } = await import("./lib/stores/appUpdate.svelte");
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { appUpdate });
  // The Play zone (PLAY-*).
  const { play } = await import("./lib/stores/play.svelte");
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { play });
  // Replay training (TRN-03).
  const { training } = await import("./lib/stores/training.svelte");
  Object.assign((window as unknown as { __chessdb: object }).__chessdb, { training });
}

void start();
