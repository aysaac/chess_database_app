import { api, errorMessage } from "../api";
import type { PlanDto } from "../bindings/PlanDto";
import type { PlansDto } from "../bindings/PlansDto";
import type { TopGameDto } from "../bindings/TopGameDto";
import {
  arrows,
  DEFAULT_MOVES,
  DEFAULT_THRESHOLD,
  filterPlans,
  findPlan,
  MAX_MOVES,
  MAX_THRESHOLD,
  planRows,
  routes,
  wholeNumber,
} from "../plans";
import { game } from "./game.svelte";
import { jobs } from "./jobs.svelte";
import { MiniStore } from "./mini.svelte";
import { notices } from "./notify.svelte";
import { panels } from "./panels.svelte";
import { prefs } from "./prefs.svelte";
import { tree, type TreeTarget } from "./tree.svelte";

/** Whose plans the tab shows: the side to move's (as ChessBase does), or always one side's. */
export type PlanSide = "move" | "white" | "black";

/** The tree and routes' share of the tab's height; the games take the rest. */
export const DEFAULT_SHARE = 0.55;

/** How long a plan stays chosen before its games are looked up, in ms. */
const LIST_DELAY = 120;

/**
 * The Plan Explorer (OPEN-16) for the position on the board: where each
 * side's pieces go in the games that reach it, the strongest games with the
 * plan chosen, and the mini board. It reads what the Reference tab reads:
 * the reference database (DB-13), or the open one when none is set.
 */
class PlansStore extends MiniStore {
  /** The last plans loaded, which may be for another position (see `current`). */
  data = $state.raw<PlansDto | null>(null);
  #dataHandle = $state<number | null>(null);
  /** The database's state they were asked for in (`tree.referenceStamp`). */
  #dataStamp = $state("");
  loading = $state(false);
  /** The job reading the games of a common position, while it runs. */
  job = $state<{ id: number; games: number } | null>(null);
  /** Why there are no plans for the position (cancelled, failed). */
  error = $state<string | null>(null);
  /** The plan chosen (its key). */
  chosen = $state<number | null>(null);
  /** The strongest games with it, once found. */
  games = $state.raw<TopGameDto[] | null>(null);
  gamesError = $state<string | null>(null);
  /** Every plan is open but those in `#flipped`, or closed but those. */
  allOpen = $state(false);
  #flipped = $state.raw<ReadonlySet<number>>(new Set());
  #seq = 0;
  #gamesSeq = 0;
  #gamesTimer: ReturnType<typeof setTimeout> | undefined;
  #lookingUp = false;
  /** What the plans were read from when the games were asked for (`#source`). */
  #gamesSource = "";

  /** Whether the tab is showing: it queries only then. */
  get showing(): boolean {
    return panels.isShowing("plans");
  }

  get target(): TreeTarget | null {
    return tree.referenceTarget;
  }

  // ---- what to show ----------------------------------------------------

  /** How many moves of each side to look ahead. */
  get moves(): number {
    return wholeNumber(prefs.raw("planMoves"), MAX_MOVES) ?? DEFAULT_MOVES;
  }

  set moves(n: number) {
    prefs.set("planMoves", n);
  }

  /** The games a plan needs, in percent of the most played plan's. */
  get threshold(): number {
    return wholeNumber(prefs.raw("planThreshold"), MAX_THRESHOLD) ?? DEFAULT_THRESHOLD;
  }

  set threshold(n: number) {
    prefs.set("planThreshold", n);
  }

  get side(): PlanSide {
    const raw = prefs.raw("planSide");
    return raw === "white" || raw === "black" ? raw : "move";
  }

  set side(side: PlanSide) {
    prefs.set("planSide", side);
  }

  get share(): number {
    const raw = prefs.raw("planShare");
    return typeof raw === "number" && raw >= 0.2 && raw <= 0.85 ? raw : DEFAULT_SHARE;
  }

  set share(n: number) {
    prefs.set("planShare", Math.round(Math.max(0.2, Math.min(0.85, n)) * 1000) / 1000);
  }

  // ---- the plans -------------------------------------------------------

  /** The plans of the position on the board in the database the tab reads, once loaded. */
  get current(): PlansDto | null {
    const data = this.data;
    return data &&
      data.fen === game.view?.fen &&
      data.moves === this.moves &&
      this.#dataStamp === tree.referenceStamp
      ? data
      : null;
  }

  /** Until they arrive, the last ones of the same database, shown dimmed (not while a job counts). */
  get stale(): PlansDto | null {
    const quick = !this.job && !this.error;
    return quick && !this.current && this.data && this.#dataHandle === this.target?.handle ? this.data : null;
  }

  /** Whether the plans shown are White's. */
  readonly white = $derived.by(() => {
    if (this.side !== "move") return this.side === "white";
    return (this.current ?? this.stale)?.whiteToMove ?? game.view?.fen.split(" ")[1] !== "b";
  });

  /** The plans over the threshold. */
  readonly shown: PlanDto[] = $derived.by(() => {
    const data = this.current ?? this.stale;
    return data ? filterPlans(this.white ? data.white : data.black, this.threshold) : [];
  });

  readonly rows = $derived(planRows(this.shown, (key) => this.isOpen(key)));
  readonly routes: PlanDto[] = $derived(routes(this.shown));

  /** The plan chosen, while it's among those shown for the board's position. */
  readonly plan: PlanDto | null = $derived(
    this.current && this.chosen !== null ? findPlan(this.shown, this.chosen) : null,
  );

  /** The chosen plan's arrows for the main board, while the tab shows. */
  get arrows(): [string, string][] {
    return this.showing && this.plan ? arrows(this.plan) : [];
  }

  isOpen(key: number): boolean {
    return this.allOpen !== this.#flipped.has(key);
  }

  toggle(key: number) {
    const flipped = new Set(this.#flipped);
    if (!flipped.delete(key)) flipped.add(key);
    this.#flipped = flipped;
  }

  /** Opens every plan, or closes them all. */
  toggleAll() {
    this.allOpen = !this.allOpen;
    this.#flipped = new Set();
  }

  /** Loads the plans of the position on the board while the tab is showing. */
  async refresh() {
    if (!this.showing) return;
    const view = game.view;
    const target = this.target;
    this.#stop();
    // Whatever is still on its way is for before.
    const seq = ++this.#seq;
    if (!view || !target) {
      this.data = null;
      return;
    }
    const moves = this.moves;
    const stamp = tree.referenceStamp;
    this.loading = true;
    let retries = 2;
    try {
      for (;;) {
        const r = await api.planExplorer(target.handle, view.session, moves);
        if (seq !== this.#seq) {
          if (r.kind === "job") void jobs.leave(r.job);
          return;
        }
        if (r.kind === "ready") {
          this.data = r.plans;
          this.#dataHandle = target.handle;
          this.#dataStamp = stamp;
          this.#plansRead(r.plans);
          return;
        }
        // A common position: a job reads its games (progress and Cancel in
        // the status bar); ask again when it's done, for the cached result.
        this.job = { id: r.job, games: r.games };
        const done = await jobs.waitFor(r.job);
        if (seq !== this.#seq) return;
        this.job = null;
        if (done.state === "done" && retries-- > 0) continue;
        this.error =
          done.state === "cancelled"
            ? "Finding the plans was cancelled."
            : done.state === "done"
              ? "The database changed while the plans were being found."
              : `Finding the plans failed: ${done.error ?? "unknown error"}.`;
        return;
      }
    } catch (e) {
      if (seq === this.#seq) this.error = `Can't find the plans: ${errorMessage(e)}`;
    } finally {
      if (seq === this.#seq) this.loading = false;
    }
  }

  /** The tab was hidden: nothing it asked for is needed any more. */
  hide() {
    this.#seq++;
    this.#stop();
  }

  /** Forgets what was asked for, and gives up its job (another window may wait for it too). */
  #stop() {
    const job = this.job;
    this.job = null;
    this.loading = false;
    this.error = null;
    if (job) void jobs.leave(job.id);
  }

  // ---- the plan chosen -------------------------------------------------

  /** Chooses a plan: its arrows show on the board, and its strongest games are listed. */
  choose(key: number) {
    if (!this.current || (key === this.chosen && !this.gamesError)) return;
    this.chosen = key;
    // ↓ held down goes through many plans: only where it stops counts.
    this.#listGames(LIST_DELAY);
  }

  /** No plan is chosen any more (the board, the side or the look-ahead changed). */
  clear() {
    this.chosen = null;
    this.#listGames();
  }

  /**
   * The database's state the plans were read from, as Rust saw it. The page's
   * `tree.referenceStamp` can miss a change, or go back to an older one when
   * the open database, which is the reference too, closes.
   */
  get #source(): string {
    const data = this.data;
    return data ? `${this.#dataHandle}:${data.generation}:${data.total.games}` : "";
  }

  /** The plans were read again: the games listed may have other ids now, or be gone. */
  #plansRead(data: PlansDto) {
    const listed = this.games || this.gamesError || this.#gamesTimer !== undefined || this.#lookingUp;
    if (this.chosen === null || (listed && this.#gamesSource === this.#source)) return;
    if (findPlan([...data.white, ...data.black], this.chosen)) this.#listGames();
    else this.clear();
  }

  /** Drops the games listed, and lists the chosen plan's after `delay` ms. */
  #listGames(delay = 0) {
    this.#gamesSeq++;
    this.reset();
    this.games = null;
    this.gamesError = null;
    this.#gamesSource = this.#source;
    clearTimeout(this.#gamesTimer);
    this.#gamesTimer = undefined;
    if (this.chosen === null) return;
    this.#gamesTimer = setTimeout(() => {
      this.#gamesTimer = undefined;
      void this.#lookUpGames();
    }, delay);
  }

  /**
   * One lookup at a time: at a common position each reads every game's
   * rating, and they can't be cancelled. One that's running when another
   * plan is chosen looks that up next.
   */
  async #lookUpGames() {
    if (this.#lookingUp) return;
    this.#lookingUp = true;
    try {
      for (;;) {
        const [view, target, data, key] = [game.view, this.target, this.current, this.chosen];
        if (!view || !target || !data || key === null) return;
        const seq = this.#gamesSeq;
        try {
          const games = await api.planGames(target.handle, view.session, data.moves, key);
          if (seq === this.#gamesSeq) this.games = games;
        } catch (e) {
          if (seq === this.#gamesSeq) {
            this.gamesError = `Can't list the games: ${errorMessage(e)}`;
            notices.error(e);
          }
        }
        // Done, or another plan's delay isn't over and will look it up.
        if (seq === this.#gamesSeq || this.#gamesTimer !== undefined) return;
      }
    } finally {
      this.#lookingUp = false;
    }
  }
}

export const plans = new PlansStore();
