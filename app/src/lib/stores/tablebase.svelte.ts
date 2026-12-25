import { api, errorMessage } from "../api";
import type { TablebaseDto } from "../bindings/TablebaseDto";
import { game } from "./game.svelte";
import { panels } from "./panels.svelte";

/**
 * The online tablebase's answer (NET-07) for the position on the board, in
 * the Tablebase panel tab. Only the newest question counts: an answer that
 * comes after the board has moved on is dropped, and `current` is only an
 * answer for the position the board shows. The app's side keeps the answers
 * per position and the wait after a 429, so asking again is cheap.
 */
class TablebaseStore {
  /** The last answer, which may be for another position (see `current`). */
  #data = $state.raw<TablebaseDto | null>(null);
  /** Why the last lookup failed, and the position it was for. */
  #failed = $state<{ fen: string; message: string } | null>(null);
  /** Whether a lookup is waiting for the server. */
  loading = $state(false);
  #seq = 0;

  /** The answer for the position on the board, once it's there. */
  get current(): TablebaseDto | null {
    return this.#data && this.#data.fen === game.view?.fen ? this.#data : null;
  }

  /** What went wrong for the position on the board, if anything. */
  get error(): string | null {
    return this.#failed && this.#failed.fen === game.view?.fen ? this.#failed.message : null;
  }

  /** Looks the position on the board up, while the tab is showing. */
  async refresh() {
    if (!panels.isShowing("tablebase")) return;
    const session = game.view?.session;
    const fen = game.view?.fen;
    if (session === undefined || fen === undefined) return;
    if (this.#data?.fen === fen) return;
    const seq = ++this.#seq;
    this.loading = true;
    try {
      const data = await api.tablebaseLookup(session);
      if (seq !== this.#seq) return;
      this.#data = data;
      this.#failed = null;
    } catch (e) {
      // In the panel, not a notice: it would come back at every move.
      if (seq === this.#seq) this.#failed = { fen, message: errorMessage(e) };
    } finally {
      if (seq === this.#seq) this.loading = false;
    }
  }

  /** Asks again after a failure (a 429's wait is over, the connection is back). */
  retry() {
    this.#failed = null;
    void this.refresh();
  }

  /** Plays a tablebase move on the board (the usual variation choice applies). */
  play(uci: string) {
    return game.playUci(uci);
  }
}

export const tablebase = new TablebaseStore();
