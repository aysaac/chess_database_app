import { ask, save } from "@tauri-apps/plugin-dialog";
import { api } from "../api";
import type { ClipDto } from "../bindings/ClipDto";
import { count, type Ranges } from "../selection";
import { db, inDocuments } from "./db.svelte";
import { game } from "./game.svelte";
import { jobs } from "./jobs.svelte";
import { notices } from "./notify.svelte";

/**
 * The clip database (DB-14): one scratch database that is always there, to
 * collect games from anywhere. The app keeps it in its data folder; what
 * comes in goes through the copy path, and a game already in it isn't added
 * again. The job's message says what happened (`jobs` shows it).
 */
class ClipStore {
  /** How many games it holds, as of the last change made here. */
  games = $state(0);
  #path: string | null = null;

  async refresh(): Promise<ClipDto | null> {
    try {
      const info = await api.clipInfo();
      this.#path = info.path;
      this.games = info.games;
      if (info.setAside) notices.show(info.setAside);
      return info;
    } catch (e) {
      notices.error(e);
      return null;
    }
  }

  async #run(start: () => Promise<number>, renumbers = false) {
    try {
      await jobs.waitFor(await start());
      await this.refresh();
      const shown = db.info && db.info.path === this.#path ? db.info.handle : null;
      // Seen in the list when it's the open database. (A second window
      // showing it doesn't hear of it until it reloads its list.)
      if (renumbers) await db.renumbered(shown);
      else if (shown !== null) await db.refresh();
    } catch (e) {
      notices.error(e);
    }
  }

  /** Adds the games of the selected rows of the open database. */
  addRows(ranges: Ranges) {
    const info = db.info;
    if (!info || !count(ranges)) return Promise.resolve();
    return this.#run(() => db.clipRows(ranges));
  }

  /** Adds the game on the board, as it is now. */
  addGame() {
    const session = game.session;
    if (session === null) return Promise.resolve();
    return this.#run(() => api.clipAddGame(session));
  }

  /** Opens it in the game list. */
  async open() {
    const info = await this.refresh();
    if (info) await db.openAt(info.path);
  }

  /** Removes every game, after asking what that loses. */
  async empty() {
    const info = await this.refresh();
    // The notice about a set-aside clip is showing: don't replace it.
    if (!info || info.setAside) return;
    if (info.games === 0) {
      notices.show("The clip is empty already");
      return;
    }
    const n = info.games === 1 ? "the game" : `all ${info.games} games`;
    const one = info.games === 1;
    let lost: string;
    if (info.onlyHere >= info.games) {
      lost = `${one ? "It is" : "They are"} not known to be in any other database, and will be lost.`;
    } else if (info.onlyHere === 0) {
      lost = `${one ? "It was" : "They were"} copied or moved from other databases, which may no longer have them. Changes made to ${one ? "it" : "them"} here are lost.`;
    } else {
      lost = `${info.onlyHere} of them ${info.onlyHere === 1 ? "is" : "are"} not known to be in any other database, and will be lost. The others were copied or moved from databases that may no longer have them, and changes made to them here are lost.`;
    }
    if (!(await ask(`Remove ${n} in the clip? ${lost} This can't be undone.`, {
      title: "Empty the clip",
      okLabel: "Empty",
      cancelLabel: "Cancel",
    }))) return;
    await this.emptyNow(info.total);
  }

  /** Empties the clip without asking, if it still holds `total` games. */
  emptyNow(total: number) {
    return this.#run(() => api.clipEmpty(total), true);
  }

  /** Asks for a name, then saves the clip's games as a new database. */
  async saveAs() {
    const info = await this.refresh();
    if (!info || info.setAside) return;
    if (info.games === 0) {
      notices.show("The clip is empty");
      return;
    }
    const path = await save({ title: "Save the clip as a database", defaultPath: await inDocuments("Clip.chessdb") });
    if (!path) return;
    await this.#run(() => api.clipSaveAs(path));
    void db.loadRecent();
  }
}

export const clip = new ClipStore();
