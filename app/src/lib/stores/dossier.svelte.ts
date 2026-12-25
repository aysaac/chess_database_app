import { api, errorMessage } from "../api";
import type { DossierDto } from "../bindings/DossierDto";
import type { DossierTreeDto } from "../bindings/DossierTreeDto";
import type { TopGameDto } from "../bindings/TopGameDto";
import { game } from "./game.svelte";
import { jobs } from "./jobs.svelte";
import { notices } from "./notify.svelte";
import { gameTitle, type GamesSource, type MiniHome, type MiniLine, type MiniSource } from "./reference.svelte";

export type DossierView = "overview" | "openings" | "best";
type Target = { handle: number; name: string };

const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/**
 * The dossier of one player (REF-01), shown over the window
 * (DossierDialog.svelte): results, years and opponents, their openings with
 * each colour as a tree of its own, and their best games. Its tree and mini
 * board never change the main board. Closing it keeps where it was, so
 * opening the same player again (after looking at one of the games) goes on
 * from there.
 */
class DossierStore implements MiniSource, GamesSource {
  target = $state.raw<Target | null>(null);
  open = $state(false);
  data = $state.raw<DossierDto | null>(null);
  error = $state<string | null>(null);
  /** The job finding the player's games in a big database, while it runs. */
  job = $state<number | null>(null);
  view = $state<DossierView>("overview");
  white = $state(true);
  /** The moves of the tree on screen, as last loaded. */
  tree = $state.raw<DossierTreeDto | null>(null);
  treeLoading = $state(false);
  treeError = $state<string | null>(null);
  selected = $state<number | null>(null);
  mini = $state.raw<MiniLine | null>(null);
  /** The players this one was reached from, through their opponents. */
  back = $state.raw<Target[]>([]);
  #moves: string[] = [];
  #seq = 0;
  #treeSeq = 0;
  #miniSeq = 0;

  /** Opens the dossier of `name`, as database `handle` spells it. */
  show(handle: number, name: string) {
    this.back = [];
    this.#go({ handle, name });
  }

  /** From this player's dossier to an opponent's. */
  showOpponent(name: string) {
    const from = this.target;
    if (!from) return;
    this.#go({ handle: from.handle, name });
    this.back = [...this.back, from];
  }

  goBack() {
    const to = this.back.at(-1);
    if (!to) return;
    this.back = this.back.slice(0, -1);
    this.#go(to);
  }

  close() {
    this.#stop();
    this.open = false;
  }

  /** Tries again after an error or a cancelled job, or once the database changed. */
  reload() {
    this.#stop();
    // A compaction renumbers the games, so nothing opens the old ones.
    this.data = null;
    this.reset();
    if (this.view !== "openings") this.tree = null;
    void this.#load();
  }

  #go(target: Target) {
    this.#stop();
    const same = this.target?.handle === target.handle && this.target.name === target.name;
    this.target = target;
    this.open = true;
    if (!same) {
      this.data = null;
      this.view = "overview";
      this.white = true;
      this.tree = null;
      this.#moves = [];
      this.reset();
    } else if (this.view !== "openings") {
      // Their games may have changed: loaded again when it's shown.
      this.tree = null;
    }
    void this.#load();
  }

  /** Drops what's being loaded. */
  #stop() {
    this.#seq++;
    this.#treeSeq++;
    this.#miniSeq++;
    this.treeLoading = false;
    if (this.job !== null) void jobs.cancel(this.job);
    this.job = null;
  }

  async #load() {
    const target = this.target;
    if (!target) return;
    const seq = ++this.#seq;
    this.error = null;
    let retries = 2;
    try {
      for (;;) {
        const r = await api.playerDossier(target.handle, target.name);
        if (seq !== this.#seq) {
          // Closed before the job was known here.
          if (r.kind === "job") void jobs.cancel(r.job);
          return;
        }
        if (r.kind === "ready") {
          this.data = r.dossier;
          if (this.view === "openings") void this.#loadTree(this.#moves, this.white);
          return;
        }
        this.job = r.job;
        const done = await jobs.waitFor(r.job);
        if (seq !== this.#seq) return;
        this.job = null;
        if (done.state === "done" && retries-- > 0) continue;
        this.#fail(
          done.state === "cancelled"
            ? "Finding the player's games was cancelled."
            : done.state === "done"
              ? "The database kept changing while the player's games were being found."
              : (done.error ?? "Finding the player's games failed."),
        );
        return;
      }
    } catch (e) {
      if (seq === this.#seq) this.#fail(errorMessage(e));
    }
  }

  #fail(message: string) {
    this.data = null;
    this.error = message;
  }

  setView(view: DossierView) {
    if (view === this.view) return;
    this.view = view;
    this.reset();
    if (view === "openings" && !this.tree) void this.#loadTree(this.#moves, this.white);
  }

  setWhite(white: boolean) {
    if (white !== this.white) void this.#loadTree(this.#moves, white);
  }

  /** Plays a move of the tree, on the dossier's own board. */
  play(uci: string) {
    // The rows on screen are for the position shown, so nothing is played
    // while another is on its way.
    if (!this.treeLoading) void this.#loadTree([...this.#moves, uci], this.white);
  }

  /** Back to the position after the first `ply` moves of the line. */
  goTo(ply: number) {
    void this.#loadTree(this.#moves.slice(0, ply), this.white);
  }

  /** Again after an error. */
  retryTree() {
    void this.#loadTree(this.#moves, this.white);
  }

  /** The line and colour change once their tree is here; the last one stays, dimmed. */
  async #loadTree(moves: string[], white: boolean) {
    const target = this.target;
    if (!target) return;
    const seq = ++this.#treeSeq;
    this.treeLoading = true;
    this.treeError = null;
    try {
      const tree = await api.dossierTree(target.handle, target.name, white, moves);
      if (seq !== this.#treeSeq) return;
      this.reset();
      this.#moves = moves;
      this.white = white;
      this.tree = tree;
    } catch (e) {
      if (seq !== this.#treeSeq) return;
      if (this.tree) notices.error(e);
      this.treeError = errorMessage(e);
    } finally {
      if (seq === this.#treeSeq) this.treeLoading = false;
    }
  }

  // ---- the mini board -------------------------------------------------

  get home(): MiniHome {
    const best = this.view === "best";
    const at = best ? undefined : this.tree?.path.at(-1);
    // Seen from the player's side.
    const white = best ? !this.mini?.game || this.mini.game.white === this.target?.name : this.white;
    return {
      fen: at?.fen ?? START,
      lastMove: at?.uci ? [at.uci.slice(0, 2), at.uci.slice(2, 4)] : null,
      orientation: white ? "white" : "black",
      caption: best ? "Pick a game to step through it" : "The position of the moves above",
      start: best ? "Start" : "The position above",
      back: best ? "Put the game away" : "Back to the position",
      backTitle: best ? "Put the game away" : "Back to the position of the moves above",
    };
  }

  async selectGame(g: TopGameDto) {
    const target = this.target;
    if (!target) return;
    this.selected = g.id;
    const seq = ++this.#miniSeq;
    const fen = this.home.fen;
    try {
      const line = await api.dossierGameLine(target.handle, g.id, this.view === "best" ? [] : this.#moves);
      if (seq !== this.#miniSeq) return;
      this.mini = {
        kind: "game",
        key: `game:${g.id}`,
        positions: line.positions,
        start: line.start,
        index: line.start,
        title: gameTitle(line),
        game: g,
        fen,
      };
    } catch (e) {
      if (seq === this.#miniSeq) notices.error(e);
    }
  }

  step(dir: "start" | "back" | "forward" | "end") {
    const mini = this.mini;
    if (!mini) return;
    const last = mini.positions.length - 1;
    const to = { start: 0, back: mini.index - 1, forward: mini.index + 1, end: last }[dir];
    this.mini = { ...mini, index: Math.max(0, Math.min(last, to)) };
  }

  reset() {
    this.#miniSeq++;
    this.mini = null;
    this.selected = null;
  }

  /**
   * Closes the dossier and opens a game on the main board: at the position
   * its mini board shows, else where it reaches the tree's position.
   */
  async openGame(g: TopGameDto, newTab = false) {
    const target = this.target;
    if (!target) return;
    const mini = this.mini;
    const ply = mini?.game?.id === g.id ? mini.positions[mini.index].ply : g.ply;
    this.close();
    await game.open(target.handle, g.id, null, newTab ? "tab" : "auto", ply);
  }
}

export const dossier = new DossierStore();
