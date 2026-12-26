import { getCurrentWebview, type DragDropEvent } from "@tauri-apps/api/webview";
import { save } from "@tauri-apps/plugin-dialog";
import { api, errorMessage, isAppError } from "../api";
import type { DroppedFileDto } from "../bindings/DroppedFileDto";
import { dropLabel, filePaths, type ImportOutcome, importSummary, newDbName, planDrop } from "../fileDrop";
import { db } from "./db.svelte";
import { notices } from "./notify.svelte";

/**
 * Files dropped on the window from the file manager (IO-09): databases
 * open, PGN files and ChessBase databases are imported after asking where.
 * The drags come as Tauri's drag-drop events, which carry the paths. They
 * replace HTML5 drag and drop on Windows, so nothing in the app uses that:
 * drags inside the app are pointer events (drag.svelte.ts, dock.svelte.ts).
 */
class FileDrop {
  /** What the overlay says while files are over the window (null: none are). */
  over = $state<{ title: string; detail: string } | null>(null);
  /** The dropped files to ask or tell about (FileDropDialog.svelte). */
  dialog = $state<{ imports: DroppedFileDto[]; problems: DroppedFileDto[] } | null>(null);
  /** Where a new database for the files goes. */
  target = $state("");
  error = $state("");
  busy = $state(false);

  /** In the library window, which has no list of its own. */
  library = false;
  /** Bumped by each drag event that changes what's over the window. */
  #seq = 0;
  /** The files of the drag, to skip a repeated enter (Linux). */
  #dragged = "";
  /** Imports, one drop after the other. */
  #queue: Promise<unknown> = Promise.resolve();

  /** Listens for files over this window; resolves with how to stop. */
  watch(library: boolean) {
    this.library = library;
    return getCurrentWebview().onDragDropEvent((e) => void this.#on(e.payload));
  }

  #blocked() {
    return !!document.querySelector("[aria-modal='true']");
  }

  async #on(e: DragDropEvent) {
    if (e.type === "over") return;
    const paths = e.type === "leave" ? [] : filePaths(e.paths);
    if (e.type === "enter" && this.over && paths.join("\n") === this.#dragged) return;
    const seq = ++this.#seq;
    this.#dragged = paths.join("\n");
    this.over = null;
    if (!paths.length) return;
    if (e.type === "drop") {
      if (!this.#blocked()) await this.dropped(paths);
      return;
    }
    if (this.#blocked()) {
      this.over = { title: "Close the dialog first", detail: "Then drop the files again" };
      return;
    }
    this.over = { title: "Drop to import", detail: "" };
    try {
      const label = dropLabel(planDrop(await api.inspectFiles(paths)));
      if (seq === this.#seq) this.over = label;
    } catch (err) {
      console.error("couldn't look at the dragged files", err);
    }
  }

  /** Opens the databases among `paths`, then asks where to import the games. */
  async dropped(paths: string[]) {
    try {
      const { databases, imports, problems } = planDrop(await api.inspectFiles(paths));
      for (const { path } of databases) {
        // As the database manager's Open: a window of its own, unless this
        // one is an editor still without a database.
        if (this.library || db.info) await api.openEditorWindow(path);
        else await db.openAt(path);
      }
      if (this.library && databases.length) await db.loadRecent();
      if (!imports.length && !problems.length) return;
      this.error = "";
      this.target = "";
      if (imports.length) {
        try {
          this.target = await api.suggestDbPath(newDbName(imports));
        } catch (e) {
          this.error = `Couldn't find a folder for a new database (${errorMessage(e)}). Pick one with Change…`;
        }
      }
      this.dialog = { imports, problems };
    } catch (e) {
      notices.error(e);
    }
  }

  close() {
    if (!this.busy) this.dialog = null;
  }

  async chooseTarget() {
    const path = await save({ title: "Save the new database as", defaultPath: this.target || "My games.chessdb" });
    if (path) this.target = path;
  }

  /** Imports the dialog's files into the open database, or a new one at `target`. */
  async confirm(into: "open" | "new") {
    const files = this.dialog?.imports.map((f) => f.path);
    if (!files?.length || this.busy) return;
    if (into === "open") {
      this.dialog = null;
      void this.importAll(files);
      return;
    }
    this.busy = true;
    this.error = "";
    try {
      if (this.library || db.info) {
        // The new database gets its own window, which imports the files, so
        // the progress, Cancel and the warnings are next to the games.
        await api.createDb(this.target);
        await api.openEditorWindow(this.target, files);
        if (this.library) void db.loadRecent();
      } else {
        await db.create(this.target);
        void this.importAll(files);
      }
      this.dialog = null;
    } catch (e) {
      this.error =
        isAppError(e) && e.code === "alreadyExists"
          ? "There's already a database with that name in that folder. Pick another with Change…"
          : `Couldn't create the database: ${errorMessage(e)}. Pick another folder with Change…`;
    } finally {
      this.busy = false;
    }
  }

  /** Imports `files` into the open database, in order, one job each. */
  importAll(files: string[]): Promise<void> {
    const handle = db.info?.handle;
    if (handle === undefined) return Promise.resolve();
    const run = this.#queue.then(() => this.#import(handle, files));
    this.#queue = run.catch((e) => notices.error(e));
    return run;
  }

  async #import(handle: number, files: string[]) {
    const o: ImportOutcome = { total: files.length, done: 0, games: 0, warnings: 0, failed: [], stopped: false };
    let report = null;
    for (const path of files) {
      if (db.info?.handle !== handle) {
        o.stopped = true;
        break;
      }
      const before = db.info.games;
      const job = await db.importFile(path);
      if (db.info?.handle === handle) {
        o.games += db.info.games - before;
        o.warnings += db.importReport?.warningCount ?? 0;
        report = db.importReport ?? report;
      }
      if (job?.state === "done") o.done++;
      else if (job?.state === "cancelled") {
        o.stopped = true;
        break;
      } else {
        // The rest still go in: the summary names what failed.
        const name = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
        o.failed.push({ name, error: job?.error ?? "it couldn't be started" });
      }
    }
    // One file's job said how it went.
    if (files.length === 1) return;
    // Warnings of an earlier file stay to be read after a clean one.
    if (db.info?.handle === handle) db.importReport = report;
    const { text, error } = importSummary(o);
    notices.show(text, error ? "error" : "info");
  }
}

export const fileDrop = new FileDrop();
