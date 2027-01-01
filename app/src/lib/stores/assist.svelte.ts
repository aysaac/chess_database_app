import { api, onMoveScores } from "../api";
import { deepest, gradeMoves, type GradedMove } from "../assist";
import type { MoveScoresDto } from "../bindings/MoveScoresDto";
import { analysis } from "./analysis.svelte";
import { game } from "./game.svelte";
import { notices } from "./notify.svelte";
import { prefs } from "./prefs.svelte";
import { training } from "./training.svelte";

/** How long the board rests before its moves are scanned: stepping through a game scans nothing. */
const REST_MS = 150;
/** A scan asked for this long ago has ended, or another window's took its place. */
const SCAN_MS = 2500;

/**
 * Assisted analysis (ENG-10): while it's on, as it is at first, the squares
 * a picked-up piece can go to are coloured by how good the move is. A short
 * scan scores every move when the board comes to rest; the running engine's
 * lines count over it. `start` runs it, in an editor window.
 */
class AssistStore {
  #scan = $state.raw<MoveScoresDto | null>(null);
  /** Its engine failed: nothing is scanned until it's turned off and on. */
  #failed = $state(false);
  #askedAt = -Infinity;

  /** On unless it was turned off. */
  get on(): boolean {
    return prefs.get("assistedAnalysis", true);
  }

  /** An app preference: every window follows it. */
  set on(on: boolean) {
    this.#chosen = on;
    prefs.set("assistedAnalysis", on);
  }

  /** Turned on by hand in this window, not only on at first. */
  #chosen = false;

  /** On, and the board is the game's: in a training it would give the move away. */
  get #active(): boolean {
    return this.on && !training.active;
  }

  /** The moves of the position on the board, graded as far as they're scored. */
  readonly moves: ReadonlyMap<string, GradedMove> = $derived.by(() => {
    const view = game.view;
    if (!this.#active || !view) return new Map();
    const s = this.#scan;
    const scanned = s && s.session === view.session && s.fen === view.fen ? s.moves : [];
    const lines = (analysis.current?.lines ?? []).map((l) => ({ uci: l.moves[0].uci, eval: l.eval }));
    return gradeMoves(scanned, lines, view.turn !== "black");
  });

  /** Follows the board from now on. Call while a component initialises. */
  start() {
    void onMoveScores((s) => {
      if (s.session !== game.view?.session) return;
      if (s.error) this.#fail(`Assisted analysis stopped: ${s.error}. Turn it off and on to retry.`);
      else {
        const old = this.#scan;
        const again = old && old.session === s.session && old.fen === s.fen;
        this.#scan = again ? { ...s, moves: deepest(old.moves, s.moves) } : s;
      }
    });
    // In every window, whichever it was turned off in.
    const on = $derived(this.on);
    $effect(() => {
      if (!on) return;
      return () => {
        this.#failed = false;
        void api.stopMoveScan().catch((e) => notices.error(e));
      };
    });
    // By value, so a new view of the same position scans nothing.
    const at = $derived(this.#active && !this.#failed && game.view ? `${game.view.session} ${game.view.fen}` : null);
    $effect(() => {
      if (at === null) return;
      const session = Number(at.split(" ", 1)[0]);
      const timer = setTimeout(() => void this.#ask(session), REST_MS);
      return () => clearTimeout(timer);
    });
  }

  /**
   * A piece was picked up. The app has one scan, so another window's may
   * have cut this board's short: it's asked for again then.
   */
  pickedUp() {
    const view = game.view;
    if (!this.#active || this.#failed || !view || performance.now() - this.#askedAt < SCAN_MS) return;
    const s = this.#scan;
    if (s?.finished && s.session === view.session && s.fen === view.fen) return;
    void this.#ask(view.session);
  }

  async #ask(session: number) {
    try {
      // The first look at the engines finds the bundled one.
      if (!analysis.engines.length) await analysis.loadEngines();
      if (!this.#active || game.view?.session !== session) return;
      // Nobody asked for it yet, so without an engine it says nothing. The
      // next position, or piece picked up, looks for one again.
      if (!analysis.engines.length && !this.#chosen) return;
      this.#askedAt = performance.now();
      await api.scanMoves(session);
    } catch (e) {
      // Not for a tab closed meanwhile.
      if (this.#active && game.view?.session === session) {
        const why = (e as { message?: string })?.message ?? String(e);
        this.#fail(`Assisted analysis couldn't start: ${why}. Turn it off and on to retry.`);
      }
    }
  }

  #fail(message: string) {
    if (this.#failed) return;
    this.#failed = true;
    notices.show(message, "error");
  }
}

export const assist = new AssistStore();
