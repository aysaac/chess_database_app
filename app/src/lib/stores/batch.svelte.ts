import { api, isAppError } from "../api";
import type { BatchGamesDto } from "../bindings/BatchGamesDto";
import type { BatchOptionsDto } from "../bindings/BatchOptionsDto";
import type { Ranges } from "../selection";
import { analysis } from "./analysis.svelte";
import { db } from "./db.svelte";
import { game } from "./game.svelte";
import { jobs } from "./jobs.svelte";
import { notices } from "./notify.svelte";

/** The batch analysis (ANL-03): its dialog, and what every window does as one runs. */
class BatchStore {
  /** The "Analyse games" dialog is open: for these rows, or (null) the list's games. */
  dialog = $state<{ ranges: Ranges | null } | null>(null);
  /** The job this window has seen running, whichever window started it. */
  #seen = 0;

  constructor() {
    jobs.onProgress((job) => {
      if (job.kind !== "batch" || job.id === this.#seen) return;
      this.#seen = job.id;
      // Starting it stopped the engine pane's analysis, in any window.
      if (analysis.status.running) void analysis.syncStatus();
      void jobs.waitFor(job.id).then(() => this.#stored());
    });
  }

  /** The games have their evaluations now: the list's flags and the open tabs show them. */
  async #stored() {
    await db.refresh();
    await game.refreshAll();
  }

  /** Starts analysing; resolves with whether it did. */
  async start(games: BatchGamesDto, options: BatchOptionsDto): Promise<boolean> {
    const handle = db.info?.handle;
    if (handle === undefined) return false;
    try {
      try {
        await api.analyseGames(handle, games, options);
      } catch (e) {
        // A game saved meanwhile dropped the list's sort order, which the
        // selected rows are in.
        if (games.kind !== "selection" || !isAppError(e) || e.code !== "notSorted") throw e;
        await db.setSort(games.selection.sort, true);
        await api.analyseGames(handle, games, options);
      }
      return true;
    } catch (e) {
      notices.error(e);
      return false;
    }
  }
}

export const batch = new BatchStore();
