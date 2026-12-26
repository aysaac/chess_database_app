import { untrack } from "svelte";
import { api } from "../api";
import type { GameViewDto } from "../bindings/GameViewDto";
import type { StepDto } from "../bindings/StepDto";
import type { TrainingBoardDto } from "../bindings/TrainingBoardDto";
import type { TrainingDto } from "../bindings/TrainingDto";
import type { TrainingModeDto } from "../bindings/TrainingModeDto";
import type { TrainingOptionsDto } from "../bindings/TrainingOptionsDto";
import type { TrainingStepDto } from "../bindings/TrainingStepDto";
import { defaultSides } from "../trainingText";
import { analysis } from "./analysis.svelte";
import { game } from "./game.svelte";
import { notices } from "./notify.svelte";
import { panels, type PanelId } from "./panels.svelte";
import { prefs } from "./prefs.svelte";

/** Before the other side's move is played. */
const REPLY_MS = 700;
/** A good guess stays on the board this long before the game's move replaces it. */
const REPLACE_MS = 700;
/** Without a move for this long, the Hints option gives another hint. */
const IDLE_MS = 30_000;

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

/**
 * Replay training (TRN-03): guessing the moves of the game on the board.
 * Rust keeps each game's training; this has the last state of each and
 * takes the board's moves and the arrow keys while the tab shows
 * (`game.trainer`). It starts by itself with a game that has moves. With
 * another tab in its place the training waits, and
 * the board and the notation work as always.
 */
class TrainingStore {
  #states = $state.raw<Record<number, TrainingDto>>({});
  /** The engine is starting. */
  starting = $state(false);
  /** The games with a guess being compared. */
  #busy = $state.raw<number[]>([]);
  /** A hint was asked for; it can wait for the engine. */
  hinting = $state(false);
  /** The game whose moves the user is entering, with the tab showing: not one to guess. */
  entering = $state<number | null>(null);
  /** Games seen without moves, or that couldn't start, while the tab showed. */
  #empty = new Set<number>();
  #failed = new Set<number>();
  /** While calculating: the position the moves lead to shows on the board. */
  peek = $state(false);
  /** While calculating: the first of a move's two squares. */
  selected = $state<string | null>(null);
  /** The radar board as last switched; null: on in the opening only. */
  #radar = $state<boolean | null>(null);
  /** The options chosen before starting, for a session. */
  #draft = $state.raw<{ session: number; options: TrainingOptionsDto } | null>(null);

  /** The training of the game on the board, if it was started. */
  get state(): TrainingDto | null {
    const session = game.session;
    return session === null ? null : (this.#states[session] ?? null);
  }

  /** A guess is being compared: the board keeps the piece where it was put. */
  get busy(): boolean {
    return game.session !== null && this.#busy.includes(game.session);
  }

  /** Whether the board and the keys work for the training, or will once it has started. */
  get active(): boolean {
    return (this.state !== null || this.starting) && panels.isShowing("training");
  }

  /** The analysis's board, which replaces the game's position. */
  get board(): TrainingBoardDto | null {
    return this.active ? (this.state?.board ?? null) : null;
  }

  get analysing(): boolean {
    return this.state?.mode === "analysis" || this.state?.mode === "calculation";
  }

  /** Whether the user can move on the board now. */
  get canMove(): boolean {
    const s = this.state;
    return !!s && !this.busy && (s.yourTurn || s.board !== null);
  }

  /** Whether `panel` would show the moves to guess: it's covered. */
  covers(panel: PanelId): boolean {
    const lines = panel === "analysis" && (analysis.status.running || analysis.starting);
    const spoils = ["notation", "tree", "reference", "plans", "book", "tablebase"].includes(panel) || lines;
    return spoils && this.active && this.state?.mode !== "read" && panels.isShowing(panel);
  }

  get options(): TrainingOptionsDto {
    const state = this.state;
    if (state) return state.options;
    const draft = this.#draft;
    if (draft && draft.session === game.session) return draft.options;
    const sides = defaultSides(game.view?.headers ?? { result: "*" });
    return { ...sides, hints: prefs.get("trainingHints", false), repertoire: false };
  }

  async setOptions(change: Partial<TrainingOptionsDto>) {
    const session = game.session;
    if (session === null) return;
    const options = { ...this.options, ...change };
    // One side at least.
    if (!options.white && !options.black) return;
    if (change.hints !== undefined) prefs.set("trainingHints", change.hints);
    if (!this.state) this.#draft = { session, options };
    else await this.#run((s) => api.trainingOptions(s, options));
    if (change.white !== undefined || change.black !== undefined) this.#turnBoard(options);
  }

  /** Seen from the guessed side; the saved orientation stays. */
  #turnBoard({ white, black }: TrainingOptionsDto) {
    if (white !== black) game.orientation = white ? "white" : "black";
  }

  get radarOn(): boolean {
    return this.#radar ?? this.state?.inTheory ?? false;
  }

  toggleRadar() {
    this.#radar = !this.radarOn;
  }

  #apply(session: number, next: TrainingDto | null) {
    const old = this.#states[session];
    if (next && old && next.seq < old.seq) return;
    const states = { ...this.#states };
    if (next) states[session] = next;
    else delete states[session];
    // Games closed meanwhile.
    for (const id of Object.keys(states)) if (!game.tabs.some((t) => t.session === +id)) delete states[+id];
    this.#states = states;
  }

  /** The view a tab shows, to tell whether another one came meanwhile. */
  #viewOf(session: number) {
    return game.tabs.find((t) => t.session === session)?.view;
  }

  /**
   * Shows how a command left the training and its game. `before`: the view
   * as the command was sent. If that was replaced meanwhile (an undo, a
   * save), the command's own may be the older one, so it's read again.
   */
  async #take(session: number, step: TrainingStepDto, before: GameViewDto | undefined) {
    this.#apply(session, step.training);
    let view = step.view;
    while (this.#viewOf(session) !== before) {
      before = this.#viewOf(session);
      if (!before) return;
      view = await api.gameView(session);
    }
    game.show(view);
  }

  /** Says what went wrong, unless the game was closed meanwhile. */
  #error(session: number, e: unknown) {
    if (this.#viewOf(session)) notices.error(e);
  }

  /** The session got another game (a paste): its training is gone. */
  replaced(session: number) {
    this.#apply(session, null);
    this.#empty.delete(session);
    this.#failed.delete(session);
  }

  async #run(f: (session: number) => Promise<TrainingStepDto>) {
    const session = game.session;
    if (session === null) return;
    this.selected = null;
    try {
      const before = this.#viewOf(session);
      await this.#take(session, await f(session), before);
    } catch (e) {
      this.#error(session, e);
    }
  }

  /** Starts training the game on the board, where it stands; from the start if that's its end. */
  async #start(session: number) {
    this.starting = true;
    const options = this.options;
    const before = this.#viewOf(session);
    try {
      let step = await api.trainingStart(session, options);
      if (step.training?.finished) step = await api.trainingRestart(session);
      await this.#take(session, step, before);
      this.#radar = null;
      if (session === game.session) this.#turnBoard(options);
    } catch (e) {
      this.#failed.add(session);
      this.#error(session, e);
    } finally {
      this.starting = false;
    }
  }

  restart() {
    return this.#run((s) => api.trainingRestart(s));
  }

  /** The repertoire's next line, from the start. */
  nextLine() {
    return game.stepGame("start");
  }

  showMove() {
    return this.#run((s) => api.trainingShow(s));
  }

  async hint() {
    if (this.hinting) return;
    this.hinting = true;
    try {
      await this.#run((s) => api.trainingHint(s));
    } finally {
      this.hinting = false;
    }
  }

  /** Gets the training its engine again, after that changed or stopped. */
  async checkEngine() {
    const session = game.session;
    if (session === null) return;
    try {
      this.#apply(session, await api.trainingEngine(session));
    } catch (e) {
      this.#error(session, e);
    }
  }

  save() {
    return this.#run((s) => api.trainingSave(s));
  }

  /** Switches to `mode`, or back to guessing when it's on. */
  toggleMode(mode: TrainingModeDto) {
    this.peek = false;
    return this.#run((s) => api.trainingMode(s, this.state?.mode === mode ? "guess" : mode));
  }

  gotoLine(node: number) {
    return this.#run((s) => api.trainingGotoLine(s, node));
  }

  deleteLine() {
    return this.#run((s) => api.trainingDeleteLine(s));
  }

  /** Goes back to where a guess was made. */
  goto(node: number) {
    return node === 0 ? game.stepGame("start") : game.goto(node);
  }

  /** A square clicked while calculating: the first or second of a move. */
  clickSquare(key: string) {
    const board = this.board;
    if (!board?.frozen || this.peek) return;
    const from = this.selected;
    if (from && board.dests[from]?.includes(key)) {
      this.selected = null;
      void this.play(from, key, null);
    } else {
      this.selected = key !== from && board.dests[key] ? key : null;
    }
  }

  /** A move from the board or the keyboard (`game.play` hands it over). */
  async play(orig: string, dest: string, promotion: string | null) {
    const session = game.session;
    if (session === null) return;
    if (!this.canMove) {
      game.boardVersion++;
      return;
    }
    const guess = !this.analysing;
    if (guess) this.#busy = [...this.#busy, session];
    const before = this.#viewOf(session);
    try {
      const result = await api.trainingMove(session, orig, dest, promotion);
      if (result.kind === "needsPromotion") {
        if (session !== game.session) return;
        const turn = this.board?.turn ?? game.view?.turn;
        game.pendingPromotion = { orig, dest, color: turn === "black" ? "black" : "white" };
      } else if (result.kind === "done") {
        const { step } = result;
        // Another good move: said first, then the game's replaces it.
        const moved = step.view.cursor !== before?.cursor;
        const other = guess && moved && step.training?.feedback?.verdict !== "game";
        if (other) {
          this.#apply(session, step.training);
          await wait(REPLACE_MS);
        }
        await this.#take(session, step, before);
      } else {
        // The board was behind: how it really stands.
        this.#apply(session, await api.trainingState(session));
      }
    } catch (e) {
      this.#error(session, e);
    } finally {
      this.#busy = this.#busy.filter((id) => id !== session);
      game.boardVersion++;
    }
  }

  /** The arrow keys and the buttons under the board. */
  async step(dir: StepDto) {
    if (this.busy) return;
    if (this.analysing) return this.#run((s) => api.trainingStepLine(s, dir));
    await game.stepGame(dir);
    // Back to a move that was guessed, not to one the training plays again.
    if (dir === "back" && this.state?.mode === "guess") {
      const { white, black } = this.options;
      const view = game.view;
      if (view && view.cursorPath.length && !(view.turn === "white" ? white : black)) await game.stepGame("back");
    }
  }

  /**
   * What the training does next depends on this. Derived, so that a new
   * state that changes none of it doesn't start the effect below over.
   */
  #situation = $derived.by((): string | null => {
    const view = game.view;
    const s = this.state;
    if (!this.active || !view || !s || this.busy) return null;
    const { white, black, repertoire } = s.options;
    return [view.session, view.cursor, view.revision, s.mode, white, black, repertoire, s.engine].join();
  });

  /**
   * Keeps the training in step with the board while the tab shows: the
   * engine looks at the position to guess in, and the other side's moves
   * are played. The panel calls it as it's set up.
   */
  run() {
    // Being on the tab is training: there's no button to start it.
    $effect(() => {
      const session = game.session;
      const showing = panels.isShowing("training");
      const hasMoves = !!game.notation?.moves.length;
      const canUndo = !!game.view?.canUndo;
      if (this.state || this.starting) return;
      untrack(() => {
        if (!showing || session === null) {
          this.entering = null;
          this.#empty.clear();
          this.#failed.clear();
          return;
        }
        // A bare board that got its moves one by one is a game being
        // entered. A pasted or opened one has nothing to undo.
        if (!hasMoves) this.#empty.add(session);
        this.entering = hasMoves && canUndo && this.#empty.has(session) ? session : null;
        if (hasMoves && this.entering === null && !this.#failed.has(session)) void this.#start(session);
      });
    });
    // An engine added, changed or stopped since the training last showed.
    $effect(() => {
      void analysis.engines;
      if (game.session === null || !panels.isShowing("training")) return;
      untrack(() => this.state && void this.checkEngine());
    });
    // An open next-move picker would show the moves to guess.
    $effect(() => {
      if (this.active && game.branch) game.chooseBranch(null);
    });
    $effect(() => {
      if (!this.#situation) return;
      const session = game.session!;
      let timer: ReturnType<typeof setTimeout> | undefined;
      let left = false;
      void (async () => {
        try {
          const s = await api.trainingState(session);
          if (left) return;
          this.#apply(session, s);
          if (!s || s.mode !== "guess" || s.finished) return;
          if (s.yourTurn) {
            this.#apply(session, await api.trainingThink(session));
          } else {
            timer = setTimeout(() => void this.#run(() => api.trainingReply(session, s.cursor)), REPLY_MS);
          }
        } catch (e) {
          if (!left) this.#error(session, e);
        }
      })();
      return () => {
        left = true;
        clearTimeout(timer);
      };
    });
    // Another hint when nothing happens for a while.
    $effect(() => {
      const s = this.state;
      if (!this.active || !s?.yourTurn || !s.options.hints || !s.moreHints || s.tacticalMoment || this.busy) return;
      const timer = setTimeout(() => void this.hint(), IDLE_MS);
      return () => clearTimeout(timer);
    });
  }
}

export const training = new TrainingStore();
game.trainer = training;
