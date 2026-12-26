import { api, errorMessage, isAppError } from "../api";
import type { TablebaseDto } from "../bindings/TablebaseDto";
import { Lookup, type LookupFailure } from "../tablebase";
import { game } from "./game.svelte";
import { panels } from "./panels.svelte";

/**
 * The online tablebase's answer (NET-07) for the position on the board, in
 * the Tablebase panel tab. Only the newest question counts (`Lookup`): an
 * answer that comes after the board has moved on is dropped, and `current`
 * is only an answer for the position the board shows. The app's side keeps
 * the answers per position and the wait after a 429, so asking again is
 * cheap.
 */
class TablebaseStore {
  /** Bumped when the lookup changes, for the getters below to follow. */
  #tick = $state(0);
  #session = 0;
  #lookup = new Lookup<TablebaseDto>(
    () => api.tablebaseLookup(this.#session),
    () => this.#tick++,
    (e) => ({ message: errorMessage(e), code: isAppError(e) ? String(e.code) : null }),
  );

  /** Whether a lookup is waiting for the server. */
  get loading(): boolean {
    void this.#tick;
    return this.#lookup.loading;
  }

  /** The answer for the position on the board, once it's there. */
  get current(): TablebaseDto | null {
    void this.#tick;
    const data = this.#lookup.data;
    return data && data.fen === game.view?.fen ? data : null;
  }

  /** What went wrong for the position on the board, if anything. */
  get failure(): LookupFailure | null {
    void this.#tick;
    const f = this.#lookup.failed;
    return f && f.fen === game.view?.fen ? f : null;
  }

  /** Whether the failure is worth a Try again. */
  get canRetry(): boolean {
    const f = this.failure;
    return !!f && Lookup.retryable(f);
  }

  /** Looks the position on the board up, while the tab is showing. */
  async refresh() {
    if (!panels.isShowing("tablebase")) return;
    const session = game.view?.session;
    const fen = game.view?.fen;
    if (session === undefined || fen === undefined) return;
    this.#session = session;
    await this.#lookup.refresh(fen);
  }

  /** Asks again after a failure (a 429's wait is over, the connection is back). */
  retry() {
    this.#lookup.clearFailure();
    void this.refresh();
  }

  /** Plays a tablebase move on the board (the usual variation choice applies). */
  play(uci: string) {
    return game.playUci(uci);
  }
}

export const tablebase = new TablebaseStore();
