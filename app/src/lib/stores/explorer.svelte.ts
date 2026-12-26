import { api, errorMessage, isAppError } from "../api";
import type { ExplorerDto } from "../bindings/ExplorerDto";
import type { ExplorerGameDto } from "../bindings/ExplorerGameDto";
import type { ExplorerQueryDto } from "../bindings/ExplorerQueryDto";
import { type ExplorerFilters, parseFilters, parseSource, type ReferenceSource } from "../explorer";
import { game } from "./game.svelte";
import { lichess } from "./lichess.svelte";
import { gameTitle } from "./mini.svelte";
import { notices } from "./notify.svelte";
import { panels } from "./panels.svelte";
import { prefs } from "./prefs.svelte";
import { reference } from "./reference.svelte";

/** Why there's no tree for the position on the board. */
export type ExplorerProblem =
  | { kind: "login" }
  /** Lichess had too many requests; asked again in `seconds` (counted down). */
  | { kind: "wait"; seconds: number }
  /** `hold`: moving on the board doesn't ask again (a locked keyring would ask to be unlocked each time). */
  | { kind: "error"; message: string; hold: boolean };

/**
 * The online trees (OPEN-02): Lichess's opening explorer as a source of the
 * Reference tab. Rust keeps the answers, sends one request at a time and
 * gives up this window's lookup when it asks for another; this asks for the
 * position on the board while the tab shows one.
 */
class ExplorerStore {
  /** The last tree loaded, which may be for another position (see `current`). */
  #data = $state.raw<{ tree: ExplorerDto; asked: string } | null>(null);
  loading = $state(false);
  problem = $state<ExplorerProblem | null>(null);
  /** The game selected (its id). */
  selected = $state<string | null>(null);
  #seq = 0;
  #gameSeq = 0;
  #openSeq = 0;
  /** What was asked, and with which login, when an error was held. */
  #heldFor: { asked: string; account: object } | null = null;
  #countdown: ReturnType<typeof setInterval> | undefined;

  get source(): ReferenceSource {
    return parseSource(prefs.raw("referenceSource"));
  }

  set source(s: ReferenceSource) {
    this.#drop();
    prefs.set("referenceSource", s);
  }

  get filters(): ExplorerFilters {
    return parseFilters(prefs.raw("explorerFilters"));
  }

  set filters(f: ExplorerFilters) {
    prefs.set("explorerFilters", f);
  }

  /** Whether the Reference tab reads an online tree. */
  get online(): boolean {
    return this.source !== "database";
  }

  /** Whether it's on screen: it asks only then. */
  get showing(): boolean {
    return this.online && panels.isShowing("reference");
  }

  /** What's asked, but for the position; null when a database is read. */
  get #query(): ExplorerQueryDto | null {
    const source = this.source;
    if (source === "database") return null;
    return source === "lichess" ? { source, ...this.filters } : { source, speeds: [], ratings: [] };
  }

  /** The query as text, to tell answers to another one. */
  get asked(): string {
    return JSON.stringify(this.#query);
  }

  /** The tree of the position on the board, once it's there. */
  get current(): ExplorerDto | null {
    const data = this.#data;
    return data && data.asked === this.asked && data.tree.fen === game.view?.fen ? data.tree : null;
  }

  /** Until it is, the last one, shown dimmed; none when something's wrong. */
  get stale(): ExplorerDto | null {
    const data = this.#data;
    return !this.problem && data && data.asked === this.asked ? data.tree : null;
  }

  /** Asks for the position on the board, unless its tree is there. */
  async refresh(retry = false) {
    const session = game.view?.session;
    const query = this.#query;
    if (!this.showing || session === undefined || !query) return;
    const held = this.problem?.kind === "error" && this.problem.hold ? this.#heldFor : null;
    if (held && !retry && held.asked === this.asked && held.account === lichess.account) return;
    const seq = ++this.#seq;
    if (this.current) {
      // Back before another position's answer came: that one isn't wanted.
      if (this.loading) void api.explorerStop(true).catch(() => {});
      this.#settle(null);
      return;
    }
    const asked = this.asked;
    this.loading = true;
    try {
      const answer = await api.explorerTree(session, query);
      if (seq !== this.#seq) return;
      switch (answer.kind) {
        case "found":
          this.#data = { tree: answer.tree, asked };
          this.#settle(null);
          break;
        case "needsLogin":
          this.#settle({ kind: "login" });
          // Rust found out that the login is gone.
          if (lichess.username) void lichess.load(true);
          break;
        case "wait":
          this.#settle({ kind: "wait", seconds: answer.seconds });
          this.#countDown();
          break;
        case "superseded":
          // By a stop that got there late (the tab hidden and shown again).
          void this.refresh();
          break;
      }
    } catch (e) {
      if (seq !== this.#seq) return;
      this.#heldFor = { asked, account: lichess.account };
      this.#settle({ kind: "error", message: errorMessage(e), hold: isAppError(e) && e.code === "login" });
    }
  }

  #settle(problem: ExplorerProblem | null) {
    clearInterval(this.#countdown);
    this.loading = false;
    this.problem = problem;
  }

  /** Counts the wait down, then asks again. */
  #countDown() {
    const until = Date.now() + (this.problem?.kind === "wait" ? this.problem.seconds * 1000 : 0);
    this.#countdown = setInterval(() => {
      const seconds = Math.ceil((until - Date.now()) / 1000);
      if (seconds > 0) {
        this.problem = { kind: "wait", seconds };
      } else {
        clearInterval(this.#countdown);
        void this.refresh();
      }
    }, 500);
  }

  #drop() {
    this.#seq++;
    this.#settle(null);
    this.clearSelection();
  }

  /** The tab was hidden, or reads a database: what was asked isn't wanted any more. */
  hide() {
    this.#drop();
    void api.explorerStop().catch(() => {});
  }

  // ---- its games --------------------------------------------------------

  clearSelection() {
    this.#gameSeq++;
    this.selected = null;
  }

  /** Shows a game on the mini board, at the board's position. */
  async selectGame(g: ExplorerGameDto) {
    const view = game.view;
    const source = this.source;
    if (!view || source === "database") return;
    this.selected = g.id;
    const seq = ++this.#gameSeq;
    try {
      const line = await api.explorerGameLine(view.session, source, g.id);
      if (!line || seq !== this.#gameSeq || game.view?.fen !== view.fen) return;
      reference.mini = {
        kind: "game",
        key: `online:${g.id}`,
        positions: line.positions,
        start: line.start,
        index: line.start,
        title: gameTitle(line),
        game: null,
        fen: view.fen,
      };
    } catch (e) {
      if (seq === this.#gameSeq) notices.error(e);
    }
  }

  /**
   * Opens a game as a new unsaved one, as pasting it does, at the position
   * the mini board shows of it, or the board's.
   */
  async openGame(g: ExplorerGameDto) {
    const view = game.view;
    const source = this.source;
    if (!view || source === "database") return;
    const mini = reference.mini;
    const at = mini?.key === `online:${g.id}` && mini.fen === view.fen ? mini.positions[mini.index].fen : view.fen;
    const seq = ++this.#openSeq;
    try {
      const pgn = await api.explorerGamePgn(source, g.id);
      // Null when another one was opened meanwhile.
      if (pgn === null || seq !== this.#openSeq) return;
      const opened = await game.pasteGame(pgn);
      if (!opened) return;
      if (opened.kind !== "game") {
        notices.show("Can't open the game: Lichess sent one that can't be read.", "error");
        return;
      }
      // The board may show the same position as before, which resets nothing.
      this.clearSelection();
      reference.reset();
      const there = await api.gotoPosition(opened.view.session, at);
      if (there.kind === "inGame") await game.goto(there.view.cursor);
    } catch (e) {
      if (seq === this.#openSeq) notices.error(e);
    }
  }
}

export const explorer = new ExplorerStore();
