// The Play zone (PLAY-13): one game against the engine, whichever style
// shows it. Rust has the game and its clocks (app/src-tauri/src/play.rs);
// this has what's only on screen: the move looked at, the arrows, and the
// new game being set up.
import type { DrawShape } from "@lichess-org/chessground/draw";
import type { Key } from "@lichess-org/chessground/types";
import { untrack } from "svelte";
import { api, onPlay, onPlayStart } from "../api";
import type { EngineDto } from "../bindings/EngineDto";
import type { PlayDto } from "../bindings/PlayDto";
import type { PlayPaceDto } from "../bindings/PlayPaceDto";
import type { PlaySetupDto } from "../bindings/PlaySetupDto";
import type { PlayStartDto } from "../bindings/PlayStartDto";
import { clockPace, other, pgnDate, readPace, type Side } from "../play";
import { notices } from "./notify.svelte";
import { prefs } from "./prefs.svelte";

const START_FEN = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
export type PlayStyle = "modern" | "classic";
export type PlayColour = Side | "random";
export type PlayDialog = "new" | "blitz" | "long" | "time" | "depth" | "resign";

const arrow = (uci: string, brush: string): DrawShape => ({
  orig: uci.slice(0, 2) as Key,
  dest: uci.slice(2, 4) as Key,
  brush,
});

class PlayStore {
  game = $state.raw<PlayDto | null>(null);
  /** The Modern panel sets up a new game (a game going on waits behind it, its clocks stopped). */
  setup = $state(true);
  dialog = $state<PlayDialog | null>(null);
  /** Where the next game starts; null: the usual position. */
  start = $state.raw<PlayStartDto | null>(null);
  /** The ply looked at; null: the game's end. */
  at = $state<number | null>(null);
  orientation = $state<Side>("white");
  shapes = $state.raw<DrawShape[]>([]);
  /** What the coach last said. */
  message = $state("");
  promotion = $state.raw<{ orig: string; dest: string } | null>(null);
  /** Waiting for a hint or a threat. */
  asking = $state(false);
  starting = $state(false);
  /** Raised to put the board back as the game has it (a move that wasn't played). */
  redraw = $state(0);
  /** The default engine; undefined until it's known. */
  engine = $state.raw<EngineDto | null | undefined>(undefined);

  /** When `game` came, by the page's clock, and that clock now. */
  #came = 0;
  #now = $state(0);
  /** The game whose clocks were stopped while something covers it. */
  #paused: number | null = null;
  /** The side at the bottom before a new game was set up. */
  #facing: Side = "white";
  /** The side the player was last told they have. */
  #side: string | null = null;
  /** What the game was started with, for a rematch. */
  #begun: PlaySetupDto | null = null;
  #hint: { uci: string; san: string; piece: string } | null = null;

  // ---- how it looks and what a new game is, remembered ---------------------

  get style(): PlayStyle {
    return prefs.get<string>("playStyle", "modern") === "classic" ? "classic" : "modern";
  }
  set style(s: PlayStyle) {
    // Classic has no setup beside the board: the game comes back.
    if (this.game && this.setup) this.back();
    prefs.set("playStyle", s);
  }
  /** Classic: the clocks at the board, as in Modern, not in their own pane. */
  get clocksAtBoard(): boolean {
    return prefs.get("playClocksAtBoard", false);
  }
  set clocksAtBoard(on: boolean) {
    prefs.set("playClocksAtBoard", on);
  }
  /** Modern folds its ribbon, Classic keeps it open. */
  get ribbonOpen(): boolean {
    return prefs.get(`playRibbon-${this.style}`, this.style === "classic");
  }
  set ribbonOpen(on: boolean) {
    prefs.set(`playRibbon-${this.style}`, on);
  }
  shows(what: "clocks" | "captured" | "notation" | "status"): boolean {
    return prefs.get(`playShow-${what}`, true);
  }
  show(what: "clocks" | "captured" | "notation" | "status", on: boolean) {
    prefs.set(`playShow-${what}`, on);
  }

  get pace(): PlayPaceDto {
    return this.#pace;
  }
  set pace(p: PlayPaceDto) {
    prefs.set("playPace", JSON.stringify(p));
  }
  // Preferences are plain values, so the pace is saved as text.
  #pace = $derived(readPace(prefs.get("playPace", "")) ?? clockPace(5, 0));
  /** From a position, the side to move unless chosen; that choice isn't kept. */
  #startColour = $state<PlayColour>("random");
  get colour(): PlayColour {
    if (this.start) return this.#startColour;
    const c = prefs.get<string>("playColour", "random");
    return c === "white" || c === "black" ? c : "random";
  }
  set colour(c: PlayColour) {
    if (this.start) this.#startColour = c;
    else prefs.set("playColour", c);
  }
  /** The opponent's rating; null: full strength. */
  get elo(): number | null {
    const range = this.eloRange;
    const elo = prefs.get("playElo", 1500);
    return range && elo ? Math.max(range.min, Math.min(range.max, elo)) : null;
  }
  set elo(elo: number | null) {
    prefs.set("playElo", elo ?? 0); // 0: full strength
  }
  get coach(): boolean {
    return prefs.get("playCoach", true);
  }
  get name(): string {
    return prefs.get("playName", "");
  }
  set name(name: string) {
    prefs.set("playName", name);
  }

  /** The ratings the engine can play at; null if it only plays its best. */
  get eloRange(): { min: number; max: number } | null {
    const declared = this.engine?.declared ?? [];
    if (!declared.some((o) => o.name.toLowerCase() === "uci_limitstrength")) return null;
    const elo = declared.find((o) => o.name.toLowerCase() === "uci_elo");
    return elo?.type === "spin" ? { min: elo.min, max: elo.max } : null;
  }

  // ---- the game as it's shown ----------------------------------------------

  /** The setup covers the game (Modern), or there's none yet. */
  get settingUp(): boolean {
    return !this.game || (this.style === "modern" && this.setup);
  }
  get ply(): number {
    const end = this.game?.moves.length ?? 0;
    return Math.min(this.at ?? end, end);
  }
  /** The board shows the game's end, not an earlier move. */
  get live(): boolean {
    return !this.settingUp && this.ply === (this.game?.moves.length ?? 0);
  }
  get fen(): string {
    const g = this.game;
    if (this.settingUp || !g) return this.start?.position ?? START_FEN;
    if (g.ask && this.live) return g.ask.fen;
    return this.ply ? g.moves[this.ply - 1].fen : g.startFen;
  }
  get lastMove(): string | null {
    const g = this.game;
    if (this.settingUp || !g) return null;
    if (g.ask && this.live) return g.ask.uci;
    return this.ply ? g.moves[this.ply - 1].uci : null;
  }
  get playing(): boolean {
    return !!this.game && !this.game.outcome;
  }
  /** The coach waits for an answer, or looks at a move. */
  get held(): boolean {
    return !!this.game?.ask || !!this.game?.checking;
  }
  /** Commands on the game work: it's on the board and nothing is asked. */
  get open(): boolean {
    return this.playing && !this.settingUp && !this.held;
  }
  get canMove(): boolean {
    return this.open && this.live;
  }
  get myTurn(): boolean {
    return this.open && this.game?.turn === this.game?.player;
  }

  /** What a side's clock shows now; null: the game has none. */
  clock(side: Side): number | null {
    const setup = this.settingUp;
    const pace = setup ? this.pace : this.game!.pace;
    if (pace.kind !== "clock") return null;
    if (setup) return pace.stages[0]?.timeMs ?? null;
    const g = this.game!;
    const left = side === "white" ? g.clocks.whiteMs : g.clocks.blackMs;
    return Math.max(0, left - (side === g.turn ? this.#passed : 0));
  }
  /** How long the side to move has thought about its move. */
  get thinking(): number {
    return this.game ? this.game.clocks.thinkingMs + this.#passed : 0;
  }
  get #passed(): number {
    return this.game?.clocks.running ? Math.max(0, this.#now - this.#came) : 0;
  }

  // ---- keeping up with Rust --------------------------------------------------

  /** Starts listening; returns what stops it. */
  init(): () => void {
    const stops = [onPlay((g) => this.#take(g)), onPlayStart(() => void this.#takeStart())];
    const timer = setInterval(() => {
      if (this.game?.clocks.running) this.#now = performance.now();
    }, 50);
    // A game behind the new game's setup or a dialog waits.
    const stopPausing = $effect.root(() => {
      $effect(() => {
        const g = this.game;
        if (!g || g.outcome || this.starting) return;
        const covered = this.settingUp || (!!this.dialog && this.dialog !== "resign");
        if (covered && g.clocks.running && !this.held) {
          this.#paused = g.game;
          void untrack(() => this.stopClocks(true));
        } else if (!covered && this.#paused === g.game) {
          this.#paused = null;
          if (g.clocks.stopped) void untrack(() => this.stopClocks(false));
        }
      });
    });
    void (async () => {
      // A page loaded again finds its game.
      const g = await api.playState().catch(() => null);
      if (g) {
        this.#take(g);
        this.orientation = g.player as Side;
        this.setup = false;
      }
      await this.#takeStart();
      await this.loadEngine();
    })();
    return () => {
      clearInterval(timer);
      stopPausing();
      for (const stop of stops) void stop.then((f) => f());
    };
  }

  async loadEngine() {
    try {
      const all = await api.listEngines();
      this.engine = all.find((e) => e.isDefault) ?? all[0] ?? null;
    } catch (e) {
      this.engine = null;
      notices.error(e);
    }
  }

  async #takeStart() {
    const start = await api.takePlayStart().catch(() => null);
    if (start) this.prepare(start);
  }

  /** Sets up a new game, from `start` if given. The one going on stays until it starts. */
  prepare(start: PlayStartDto | null = null) {
    if (!this.settingUp) this.#facing = this.orientation;
    this.start = start;
    this.#startColour = "random";
    this.setup = true;
    if (this.style === "classic") this.dialog = "new";
    if (this.settingUp) this.#face();
  }

  /** Leaves the setup or its dialog: the game, if there is one, goes on. */
  back() {
    this.dialog = null;
    this.start = null;
    if (this.game) {
      if (this.settingUp) this.orientation = this.#facing;
      this.setup = false;
    } else this.#face();
  }
  /** Closes a level's dialog; in Modern the setup may be behind it. */
  closeLevel() {
    if (this.style === "classic") this.back();
    else this.dialog = null;
  }

  /** The side at the bottom while a game is set up: the one chosen, or to move. */
  #face() {
    if (this.colour !== "random") this.orientation = this.colour;
    else this.orientation = this.start && this.start.position.split(" ")[1] === "b" ? "black" : "white";
  }
  choose(colour: PlayColour) {
    this.colour = colour;
    if (this.settingUp) this.#face();
  }

  #take(g: PlayDto) {
    const old = this.game;
    // Answers and events can overtake each other.
    if (old && g.seq < old.seq) return;
    if (g.game !== old?.game) this.#side = g.player;
    else if (g.player !== this.#side && !g.ask && !g.checking) {
      this.#side = g.player;
      notices.show(`You play ${g.player === "white" ? "White" : "Black"} now`);
    }
    if (g.moves.length !== old?.moves.length || g.game !== old.game) {
      this.shapes = [];
      this.message = "";
      this.#hint = null;
      this.at = null;
      this.promotion = null;
    }
    this.#came = this.#now = performance.now();
    this.game = g;
  }

  async #do(f: () => Promise<PlayDto>) {
    try {
      this.#take(await f());
    } catch (e) {
      notices.error(e);
    }
  }

  // ---- commands ---------------------------------------------------------------

  /** Starts a game as it's set up. */
  begin(side?: Side) {
    const start = this.start;
    // "Random" from a position plays the side to move.
    const toMove: Side = start?.position.split(" ")[1] === "b" ? "black" : "white";
    const colour = side ?? this.colour;
    const mine = colour !== "random" ? colour : start ? toMove : Math.random() < 0.5 ? "white" : "black";
    return this.#begin({ start, white: mine === "white", pace: this.pace, elo: this.elo, ...this.#about() });
  }
  /** The same game again with the other colour. */
  rematch() {
    const g = this.game;
    if (!g) return;
    // After a reload of the page, how it began is read off the game.
    const start = g.startFen === START_FEN ? null : { fen: g.startFen, moves: [], position: g.startFen, title: "" };
    const same = this.#begun ?? { start, pace: g.pace, elo: g.elo };
    return this.#begin({ ...same, white: g.player !== "white", ...this.#about() });
  }
  #about() {
    return { coach: this.coach, name: this.name.trim() || "You", date: pgnDate(new Date()) };
  }
  async #begin(setup: PlaySetupDto) {
    if (this.starting) return;
    this.starting = true;
    try {
      const g = await api.playNew(setup);
      this.#begun = setup;
      this.#take(g);
      this.setup = false;
      this.dialog = null;
      this.start = null;
      this.orientation = setup.white ? "white" : "black";
    } catch (e) {
      notices.error(e);
    } finally {
      this.starting = false;
    }
  }

  async move(orig: string, dest: string, promotion: string | null = null) {
    try {
      const answer = await api.playZoneMove(orig, dest, promotion);
      if (answer.kind === "needsPromotion") this.promotion = { orig, dest };
      else if (answer.kind === "illegal") this.redraw++;
      else this.#take(answer.state);
    } catch (e) {
      this.redraw++;
      notices.error(e);
    }
  }
  promote(role: string | null) {
    const p = this.promotion;
    this.promotion = null;
    if (p && role) void this.move(p.orig, p.dest, role);
    else this.redraw++;
  }
  answer = (keep: boolean) => this.#do(() => api.playAnswer(keep));
  takeBack = () => this.#do(api.playTakeBack);
  replay = () => this.#do(api.playReplay);
  resign = () => this.#do(api.playResign);
  stopClocks = (stop: boolean) => this.#do(() => api.playStopClocks(stop));
  async moveNow() {
    this.at = null;
    await this.#do(api.playMoveNow);
  }
  async offerDraw() {
    try {
      const [agreed, g] = await api.playOfferDraw();
      this.#take(g);
      if (!agreed) this.message = "Your opponent declines the draw.";
    } catch (e) {
      notices.error(e);
    }
  }
  async setCoach(on: boolean) {
    prefs.set("playCoach", on);
    if (this.game) await this.#do(() => api.playCoach(on));
  }

  get #end(): string | undefined {
    return this.game?.moves.at(-1)?.fen ?? this.game?.startFen;
  }
  /** Asks for something about the position; dropped if the game moved on meanwhile. */
  async #ask<T>(f: () => Promise<T>, then: (answer: T) => void) {
    if (this.asking || !this.game) return;
    const { game } = this.game;
    const fen = this.#end;
    this.asking = true;
    this.at = null;
    try {
      const answer = await f();
      if (this.game?.game === game && this.#end === fen) then(answer);
    } catch (e) {
      notices.error(e);
    } finally {
      this.asking = false;
    }
  }
  /** First the piece, then the move. */
  hint() {
    const known = this.#hint;
    if (known) return this.#suggest(known);
    return this.#ask(api.playHint, (h) => {
      this.#hint = h;
      this.shapes = [{ orig: h.uci.slice(0, 2) as Key, brush: "green" }];
      this.message = `Look at your ${h.piece}. Press Hint again for the move.`;
    });
  }
  /** The move at once. */
  suggest() {
    if (this.#hint) return this.#suggest(this.#hint);
    return this.#ask(api.playHint, (h) => {
      this.#hint = h;
      this.#suggest(h);
    });
  }
  #suggest(h: { uci: string; san: string }) {
    this.at = null;
    this.shapes = [arrow(h.uci, "green")];
    this.message = `${h.san} is a good move.`;
  }
  threat() {
    return this.#ask(api.playThreat, (t) => {
      this.shapes = t ? [arrow(t.uci, "red")] : [];
      this.message = t ? `They want to play ${t.san}.` : "There's no threat to show here.";
    });
  }

  flip() {
    this.orientation = other(this.orientation);
  }
  goTo(ply: number) {
    if (this.settingUp || !this.game) return;
    const end = this.game.moves.length;
    const to = Math.max(0, Math.min(end, ply));
    this.at = to === end ? null : to;
  }

  /** The position on the clipboard, as the start of a new game. */
  async pastePosition() {
    try {
      const start = await api.playStartOf((await api.clipboardText()) ?? "");
      if (start) this.prepare(start);
      else notices.show("There's no FEN on the clipboard. Copy a position's FEN and try again.", "error");
    } catch (e) {
      notices.error(e);
    }
  }
  async copyPosition() {
    try {
      await api.copyText(this.fen);
      notices.show("Position copied");
    } catch (e) {
      notices.error(e);
    }
  }
  async analyse() {
    try {
      await api.playOpenGame();
    } catch (e) {
      notices.error(e);
    }
  }
}

export const play = new PlayStore();
