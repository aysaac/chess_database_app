import { api, errorMessage, isAppError } from "../api";
import type { DossierDto } from "../bindings/DossierDto";
import type { DossierTreeDto } from "../bindings/DossierTreeDto";
import type { TopGameDto } from "../bindings/TopGameDto";
import { hasDossier } from "../dossier";
import { game } from "./game.svelte";
import { jobs } from "./jobs.svelte";
import { notices } from "./notify.svelte";
import { gameTitle, START_FEN, type GamesSource, type MiniHome, type MiniLine, type MiniSource } from "./mini.svelte";

export type DossierView = "overview" | "openings" | "best";
type Target = { handle: number; name: string };
/** A line of the tree and the player's colour in it. */
type Place = { moves: string[]; white: boolean };
/** A player on the way back from their opponents, and where their dossier was. */
type Left = { target: Target; view: DossierView; place: Place };

/** Between two looks at a database that keeps changing (an import). */
const REFRESH_MS = 1000;

const samePlace = (a: Place, b: Place) => a.white === b.white && a.moves.join() === b.moves.join();
const isChanged = (e: unknown) => isAppError(e) && e.code === "changed";

/**
 * The dossier of one player (REF-01), shown over the window
 * (DossierDialog.svelte): results, years and opponents, their openings with
 * each colour as a tree of its own, and their best games. Its tree and mini
 * board never change the main board. Closing it keeps where it was, so
 * opening the same player again (after looking at one of the games) goes on
 * from there.
 *
 * Every game id in it is from after `data.compactions` compactions. Another
 * window can compact without this one hearing of it, so the ids are sent
 * with that number, and a "changed" answer has the dossier made again.
 */
class DossierStore implements MiniSource, GamesSource {
  target = $state.raw<Target | null>(null);
  open = $state(false);
  data = $state.raw<DossierDto | null>(null);
  error = $state<string | null>(null);
  /** Opened again with what it had last time, until that's checked: nothing in it can be clicked. */
  settling = $state(false);
  /** Looking at it again was cancelled: it may be from before a change. */
  outdated = $state(false);
  /** The job finding the player's games in a big database, while it runs. */
  job = $state<number | null>(null);
  view = $state<DossierView>("overview");
  /** The tree on screen, as last loaded, and its colour. */
  white = $state(true);
  tree = $state.raw<DossierTreeDto | null>(null);
  treeLoading = $state(false);
  treeError = $state<string | null>(null);
  selected = $state<number | null>(null);
  mini = $state.raw<MiniLine | null>(null);
  /** The players this one was reached from, through their opponents. */
  back = $state.raw<Left[]>([]);
  #moves: string[] = [];
  /** Where the tree was asked to go last: where it is, unless it's loading. */
  #wanted: Place = { moves: [], white: true };
  /** A tree was refused as "changed": asked for again with the new dossier. */
  #treeDue = false;
  #loading = false;
  /** The database changed while the dossier was being loaded. */
  #again = false;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #nextRefresh = 0;
  #opening = false;
  #seq = 0;
  #treeSeq = 0;
  #miniSeq = 0;

  /**
   * Each tab's players as saved, noted by GameDialogs.svelte: a name typed in
   * but not saved yet isn't in the database, or is someone else there, so it
   * has no dossier.
   */
  savedPlayers = $state.raw<Record<number, string[]>>({});

  /** Whether `name`, a player of the open game, has a dossier in the game's database. */
  has(name: string): boolean {
    const view = game.view;
    return !!view?.source && hasDossier(name) && !!this.savedPlayers[view.session]?.includes(name);
  }

  /** Opens the dossier of `name`, as database `handle` spells it. */
  show(handle: number, name: string) {
    this.back = [];
    this.#go({ handle, name });
  }

  /** From this player's dossier to an opponent's. */
  showOpponent(name: string) {
    const from = this.target;
    if (!from) return;
    const left: Left = { target: from, view: this.view, place: this.#wanted };
    this.#go({ handle: from.handle, name });
    this.back = [...this.back, left];
  }

  /** Back to the player before, where their dossier was. */
  goBack() {
    const to = this.back.at(-1);
    if (!to) return;
    this.back = this.back.slice(0, -1);
    this.#go(to.target, to);
  }

  close() {
    this.#stop();
    this.open = false;
  }

  /** Tries again after an error or a cancelled job; what's on screen stays. */
  reload() {
    this.#stop();
    this.error = null;
    void this.#load();
  }

  /**
   * The database may have changed: what's on screen stays until the new
   * dossier is here. An import says so several times a second, so it's
   * loaded once at a time, and at most once in REFRESH_MS.
   */
  refresh() {
    if (!this.open) return;
    if (this.#loading) this.#again = true;
    else
      this.#timer ??= setTimeout(() => void this.#load(), Math.max(0, this.#nextRefresh - performance.now()));
  }

  #go(target: Target, at: { view: DossierView; place: Place } | null = null) {
    this.#stop();
    const same = this.target?.handle === target.handle && this.target.name === target.name;
    this.target = target;
    this.open = true;
    this.error = null;
    this.outdated = false;
    if (same) {
      this.settling = !!this.data;
    } else {
      this.data = null;
      this.view = at?.view ?? "overview";
      this.#wanted = at?.place ?? { moves: [], white: true };
      this.white = this.#wanted.white;
      this.#moves = this.#wanted.moves;
      this.tree = null;
      this.treeError = null;
      this.reset();
    }
    void this.#load();
  }

  /** Drops what's being loaded. */
  #stop() {
    this.#seq++;
    this.#treeSeq++;
    this.#miniSeq++;
    clearTimeout(this.#timer);
    this.#timer = undefined;
    this.#loading = false;
    this.#again = false;
    this.settling = false;
    this.treeLoading = false;
    this.#treeDue = false;
    this.#wanted = { moves: this.#moves, white: this.white };
    if (this.job !== null) void jobs.cancel(this.job);
    this.job = null;
  }

  async #load() {
    const target = this.target;
    if (!target) return;
    clearTimeout(this.#timer);
    this.#timer = undefined;
    const seq = ++this.#seq;
    this.#loading = true;
    this.#again = false;
    try {
      const data = await this.#find(target, seq);
      if (seq !== this.#seq) return;
      if (data) this.#take(data);
      else this.outdated = true;
    } catch (e) {
      if (seq !== this.#seq) return;
      this.data = null;
      this.tree = null;
      this.reset();
      this.error = errorMessage(e);
    }
    this.#loading = false;
    this.settling = false;
    this.#nextRefresh = performance.now() + REFRESH_MS;
    if (this.#again) this.refresh();
  }

  /** The player's dossier, by a job if it takes one. Null if superseded, or cancelled with one on screen. */
  async #find(target: Target, seq: number): Promise<DossierDto | null> {
    for (let tries = 0; ; tries++) {
      const r = await api.playerDossier(target.handle, target.name, tries === 0);
      if (seq !== this.#seq) {
        // Closed before the job was known here.
        if (r.kind === "job") void jobs.cancel(r.job);
        return null;
      }
      if (r.kind === "ready") return r.dossier;
      if (tries === 3) {
        void jobs.cancel(r.job);
        throw "The database kept changing while the player's games were being found.";
      }
      this.job = r.job;
      const done = await jobs.waitFor(r.job);
      if (seq !== this.#seq) return null;
      this.job = null;
      if (done.state === "cancelled") {
        if (this.data) return null;
        throw "Finding the player's games was cancelled.";
      }
      if (done.state !== "done") throw done.error ?? "Finding the player's games failed.";
    }
  }

  #take(data: DossierDto) {
    const old = this.data;
    const due = this.#treeDue;
    this.#treeDue = false;
    this.data = data;
    this.error = null;
    this.outdated = false;
    if (old && old.compactions !== data.compactions) {
      // The games have other ids now.
      this.#treeSeq++;
      this.treeLoading = false;
      this.tree = null;
      this.reset();
    } else if (old && old.generation !== data.generation && this.view !== "openings") {
      // Loaded again when it's shown.
      this.#treeSeq++;
      this.treeLoading = false;
      this.tree = null;
    }
    const { moves, white } = this.#wanted;
    if (this.view === "openings" && (due || !this.tree || old?.generation !== data.generation))
      void this.#loadTree(moves, white, true, due);
  }

  /** The database was compacted: said, and everything is loaded again. */
  #outdated(e: unknown) {
    notices.show(errorMessage(e));
    this.reset();
    if (this.#loading) this.#again = true;
    else void this.#load();
  }

  setView(view: DossierView) {
    if (view === this.view) return;
    this.view = view;
    this.reset();
    if (view === "openings" && !this.tree) void this.#loadTree(this.#wanted.moves, this.#wanted.white);
  }

  setWhite(white: boolean) {
    // The colour asked for last, which may still be on its way.
    if (white !== this.#wanted.white) void this.#loadTree(this.#wanted.moves, white);
  }

  /** Plays a move of the tree, on the dossier's own board. */
  play(uci: string) {
    // The rows on screen are for the position shown, so nothing is played
    // while another is on its way.
    if (!this.treeLoading) void this.#loadTree([...this.#moves, uci], this.white);
  }

  /** Back to the position after the first `ply` moves of the line. */
  goTo(ply: number) {
    void this.#loadTree(this.#moves.slice(0, ply), this.#wanted.white);
  }

  /** Again after an error. */
  retryTree() {
    void this.#loadTree(this.#wanted.moves, this.#wanted.white);
  }

  /**
   * The line and colour change once their tree is here; the last one stays,
   * dimmed. `refresh`: the same place, for games that changed, which leaves
   * the mini board and the clicks alone. `retried`: it was refused as
   * "changed" before.
   */
  async #loadTree(moves: string[], white: boolean, refresh = false, retried = false) {
    const { target, data } = this;
    if (!target || !data) return;
    const seq = ++this.#treeSeq;
    const shown: Place = { moves: this.#moves, white: this.white };
    this.#wanted = { moves, white };
    if (!refresh || !samePlace(this.#wanted, shown)) this.treeLoading = true;
    this.treeError = null;
    try {
      const tree = await api.dossierTree(target.handle, target.name, data.compactions, white, moves);
      if (seq !== this.#treeSeq) return;
      if (!refresh || !samePlace({ moves, white }, shown)) this.reset();
      this.#moves = moves;
      this.white = white;
      this.tree = tree;
    } catch (e) {
      if (seq !== this.#treeSeq) return;
      if (isChanged(e) && !retried) {
        // Compacted, or not kept any more: the new dossier asks again.
        this.#treeDue = true;
        if (this.#loading) this.#again = true;
        else void this.#load();
      } else {
        if (this.tree) {
          this.#wanted = shown;
          notices.error(e);
        }
        this.treeError = errorMessage(e);
      }
    }
    this.treeLoading = false;
  }

  // ---- the mini board -------------------------------------------------

  get home(): MiniHome {
    const best = this.view === "best";
    const at = best ? undefined : this.tree?.path.at(-1);
    // Seen from the player's side.
    const white = best ? !this.mini?.game || this.mini.game.white === this.target?.name : this.white;
    return {
      fen: at?.fen ?? START_FEN,
      lastMove: at?.uci ? [at.uci.slice(0, 2), at.uci.slice(2, 4)] : null,
      orientation: white ? "white" : "black",
      caption: best ? "Pick a game to step through it" : "The position of the moves above",
      start: best ? "Start" : "The position above",
      back: best ? "Put the game away" : "Back to the position",
      backTitle: best ? "Put the game away" : "Back to the position of the moves above",
    };
  }

  async selectGame(g: TopGameDto) {
    const { target, data } = this;
    if (!target || !data) return;
    this.selected = g.id;
    const seq = ++this.#miniSeq;
    const fen = this.home.fen;
    const moves = this.view === "best" ? [] : this.#moves;
    try {
      const line = await api.dossierGameLine(target.handle, g.id, data.compactions, moves);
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
      if (seq !== this.#miniSeq) return;
      if (isChanged(e)) this.#outdated(e);
      else notices.error(e);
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
   * Opens a game on the main board and closes the dossier: at the position
   * its mini board shows, else where it reaches the tree's position.
   */
  async openGame(g: TopGameDto, newTab = false) {
    const { target, data, mini } = this;
    if (!target || !data || this.settling || this.#opening) return;
    const ply = mini?.game?.id === g.id ? mini.positions[mini.index].ply : g.ply;
    this.#opening = true;
    try {
      await game.openFromDossier(target.handle, g.id, data.compactions, ply, newTab);
      if (this.target === target) this.close();
    } catch (e) {
      if (isChanged(e) && this.open && this.target === target) this.#outdated(e);
      else notices.error(e);
    } finally {
      this.#opening = false;
    }
  }
}

export const dossier = new DossierStore();
