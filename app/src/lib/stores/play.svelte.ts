// The Play zone (PLAY-13): one game against the engine, whichever style
// shows it. Rust has the game and its clocks (app/src-tauri/src/play.rs);
// this has what's only on screen: the move looked at, the arrows, and the
// new game being set up.
import type { DrawShape } from "@lichess-org/chessground/draw";
import type { Key } from "@lichess-org/chessground/types";
import { untrack } from "svelte";
import { save as saveDialog, open as openDialog } from "@tauri-apps/plugin-dialog";
import { api, onPlay, onPlayLines, onPlayStart } from "../api";
import type { AnalysisDto } from "../bindings/AnalysisDto";
import type { EditorTaskDto } from "../bindings/EditorTaskDto";
import type { EngineDto } from "../bindings/EngineDto";
import type { MedalDto } from "../bindings/MedalDto";
import type { PlayDetailsDto } from "../bindings/PlayDetailsDto";
import type { PlayDto } from "../bindings/PlayDto";
import type { PlayModeDto } from "../bindings/PlayModeDto";
import type { PlayNoteDto } from "../bindings/PlayNoteDto";
import type { PlayPaceDto } from "../bindings/PlayPaceDto";
import type { PlaySetupDto } from "../bindings/PlaySetupDto";
import type { PlaySourceDto } from "../bindings/PlaySourceDto";
import type { PlayStartDto } from "../bindings/PlayStartDto";
import type { PuzzleDto } from "../bindings/PuzzleDto";
import { knownBoardBackground, knownBoardTheme } from "../boardThemes";
import {
  clockPace,
  other,
  pgnDate,
  readPace,
  START_DESTS,
  START_FEN,
  toggleNag,
  tryPuzzle,
  turnOf,
  type Side,
} from "../play";
import { inDocuments, PGN_FILTER } from "./db.svelte";
import { notices } from "./notify.svelte";
import { prefs } from "./prefs.svelte";

export type PlayStyle = "modern" | "classic";
export type PlayColour = Side | "random";
export type PlayDialog =
  | "new" | "blitz" | "long" | "time" | "depth" | "resign" | "hint" | "position" | "theme" | "details" | "book"
  | "text-before" | "text-after" | "engines" | "add-engine" | "options" | "about" | "build-book";
/** Dialogs that belong to the game going on: its clocks don't wait for them. */
const IN_GAME: PlayDialog[] = ["resign", "hint"];

/** What can be shown or not, and whether it is at first. */
const SHOWN = {
  clocks: true,
  captured: true,
  bar: true,
  notation: true,
  engine: true,
  profile: false,
  status: true,
  double: true,
  difference: false,
};
export type Shown = keyof typeof SHOWN;
/** Classic's layouts: how wide the panes are beside the board, and which is the big one. */
export type PlayLayout = "standard" | "notation" | "engine";
export type LayoutChoice = PlayLayout | "board" | "clock" | "all";
export type NotationTab = "notation" | "training" | "score" | "book";

/** A puzzle being solved (TRN-01): `step` moves of it are on the board. */
type Puzzle = { data: PuzzleDto; step: number; said: string; done: boolean };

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
  /** Modern's setup: a game, or practice. */
  tab = $state<"play" | "practice">("play");
  /** The tab in Classic's notation pane. */
  notationTab = $state<NotationTab>("notation");
  puzzle = $state.raw<Puzzle | null>(null);
  /** Theme blitz: every new game starts here. */
  theme = $state.raw<{ start: PlayStartDto; change: boolean } | null>(null);
  /** What the engine thinks, or thought last (see `thoughts`). */
  #lines = $state.raw<AnalysisDto | null>(null);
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
  shows(what: Shown): boolean {
    return prefs.get(`playShow-${what}`, SHOWN[what]);
  }
  show(what: Shown, on: boolean) {
    prefs.set(`playShow-${what}`, on);
  }

  /** Classic's layout. */
  get layout(): PlayLayout {
    const l = prefs.get<string>("playLayout", "standard");
    return l === "notation" || l === "engine" ? l : "standard";
  }
  setLayout(l: LayoutChoice) {
    prefs.set("playLayout", l === "notation" || l === "engine" ? l : "standard");
    this.clocksAtBoard = false;
    this.show("clocks", l !== "board" && l !== "engine");
    this.show("notation", l !== "board" && l !== "clock");
    this.show("engine", l === "standard" || l === "engine" || l === "all");
    this.show("profile", l === "all");
  }

  // Each style has a look of its own.
  get squares(): string {
    return knownBoardTheme(prefs.get(`playSquares-${this.style}`, this.style === "modern" ? "lichess-brown" : "fritz-green"));
  }
  set squares(id: string) {
    prefs.set(`playSquares-${this.style}`, id);
  }
  /** What the board lies on. */
  get table(): string {
    return knownBoardBackground(prefs.get(`playTable-${this.style}`, this.style === "modern" ? "plain" : "dark-green"));
  }
  set table(id: string) {
    prefs.set(`playTable-${this.style}`, id);
  }

  // The opening book (IO-06) is the one open in the database app.
  get book(): string | null {
    return prefs.get("openingBook", "") || null;
  }
  get engineUsesBook(): boolean {
    return prefs.get("playBook", true);
  }
  get bookUntil(): number {
    return prefs.get("playBookUntil", 12);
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
    return !this.puzzle && (!this.game || (this.style === "modern" && this.setup));
  }
  /** The game is what's on the board. */
  get inGame(): boolean {
    return !!this.game && !this.puzzle && !this.settingUp;
  }
  get mode(): PlayModeDto {
    return this.game?.mode ?? "play";
  }
  get analysing(): boolean {
    return this.inGame && this.mode === "analysis";
  }
  get ply(): number {
    const end = this.game?.moves.length ?? 0;
    return Math.min(this.at ?? end, end);
  }
  /** The board shows the game's end, not an earlier move. */
  get live(): boolean {
    return this.inGame && this.ply === (this.game?.moves.length ?? 0);
  }
  get fen(): string {
    const g = this.game;
    const p = this.puzzle;
    if (p) return p.data.steps[p.step]?.fen ?? p.data.end;
    if (this.settingUp || !g) return this.start?.position ?? START_FEN;
    if (g.ask && this.live) return g.ask.fen;
    return this.ply ? g.moves[this.ply - 1].fen : g.startFen;
  }
  get lastMove(): string | null {
    const g = this.game;
    const p = this.puzzle;
    if (p) return p.step ? p.data.steps[p.step - 1].uci : null;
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
  /** The game can be changed: it's on the board and nothing is asked. */
  get open(): boolean {
    return this.playing && this.inGame && !this.held;
  }
  /** The same, and the engine plays. */
  get against(): boolean {
    return this.open && this.mode === "play";
  }
  get canMove(): boolean {
    return !!Object.keys(this.dests).length;
  }
  get myTurn(): boolean {
    return this.against && this.game?.turn === this.game?.player;
  }
  get canMoveNow(): boolean {
    return this.settingUp ? !!this.engine && !this.starting && !this.dialog : this.against;
  }
  get canTakeBack(): boolean {
    return this.inGame && !this.held && !!this.game?.moves.length;
  }
  get canReplay(): boolean {
    return this.open && !!this.game?.canReplay;
  }
  /** The moves that can be made: a puzzle's, the game's, or one that starts a game. */
  get dests(): Partial<Record<string, string[]>> {
    const p = this.puzzle;
    if (p) return p.done || p.step % 2 === 0 ? {} : (p.data.steps[p.step]?.dests ?? {});
    if (this.settingUp) return this.engine && !this.starting ? (this.start ? this.start.dests : START_DESTS) : {};
    return this.open && this.live ? this.game!.dests : {};
  }
  get check(): boolean {
    const p = this.puzzle;
    if (p) return p.data.steps[p.step]?.check ?? p.data.endCheck;
    return this.inGame && !this.game!.ask && this.ply > 0 && this.game!.moves[this.ply - 1].check;
  }

  /** What the analysis is to look at; the same text while that stays. */
  #watched = $derived(this.analysing ? `${this.game!.game} ${this.ply} ${this.fen}` : null);
  /** The engine's lines: of the position shown while it analyses, else of its last move. */
  get thoughts(): AnalysisDto | null {
    if (this.mode === "analysis" && this.#lines?.fen !== this.fen && !this.#lines?.error) return null;
    return this.#lines;
  }

  /** Who has a side: the name to show. */
  who(side: Side): string {
    const g = this.game;
    if (this.inGame && g!.loaded) return g![side] || (side === "white" ? "White" : "Black");
    return this.isMe(side) ? this.name.trim() || "You" : (this.puzzle ? "Puzzle" : this.settingUp ? this.engine?.name : g!.engine) ?? "No engine";
  }
  /** While a colour is drawn at random, you're at the bottom. */
  isMe(side: Side): boolean {
    if (this.puzzle) return side === this.puzzle.data.player;
    if (this.settingUp) return side === this.orientation;
    return !this.game!.loaded && side === this.game!.player;
  }
  /** "You – Stockfish 19 (1500)". */
  get title(): string {
    const g = this.game;
    if (!g) return "";
    const name = (side: Side) => this.who(side) + (!g.loaded && side !== g.player && g.elo ? ` (${g.elo})` : "");
    return `${name("white")} – ${name("black")}`;
  }

  /** What a side's clock shows now; null: the game has none. It stands while the engine analyses. */
  clock(side: Side): number | null {
    const setup = this.settingUp || !this.game;
    if (this.puzzle || (!setup && this.game!.loaded)) return null;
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
    const stops = [
      onPlay((g) => this.#take(g)),
      onPlayStart(() => void this.#takeStart()),
      onPlayLines((l) => {
        // The last of a search that was dropped, or of another position.
        if (l.error || l.fen === this.fen || this.mode === "play") this.#lines = l;
      }),
    ];
    const timer = setInterval(() => {
      if (this.game?.clocks.running) this.#now = performance.now();
    }, 50);
    // A game behind the new game's setup or a dialog waits.
    const stopPausing = $effect.root(() => {
      $effect(() => {
        const g = this.game;
        if (!g || g.outcome || this.starting) return;
        if (g.mode !== "play") return;
        const covered = !this.inGame || (!!this.dialog && !IN_GAME.includes(this.dialog));
        if (covered && g.clocks.running && !this.held) {
          this.#paused = g.game;
          void untrack(() => this.stopClocks(true));
        } else if (!covered && this.#paused === g.game) {
          this.#paused = null;
          if (g.clocks.stopped) void untrack(() => this.stopClocks(false));
        }
      });
      // The analysis follows the board.
      $effect(() => {
        if (!this.#watched) return;
        const ply = untrack(() => this.ply);
        api.playAnalyse(ply).catch((e) => notices.error(e));
      });
      $effect(() => {
        const path = this.engineUsesBook ? this.book : null;
        api.playBook(path, this.bookUntil).catch((e) => console.error(e));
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
    if (this.inGame) this.#facing = this.orientation;
    this.puzzle = null;
    this.theme = null;
    this.start = start;
    this.#startColour = "random";
    this.setup = true;
    this.tab = "play";
    if (this.style === "classic") this.dialog = "new";
    if (this.settingUp) this.#face();
  }

  /** Leaves the setup or its dialog: the game, if there is one, goes on. */
  back() {
    this.dialog = null;
    this.start = null;
    if (this.game) {
      if (!this.inGame) this.orientation = this.#facing;
      this.setup = false;
      this.puzzle = null;
    } else {
      this.puzzle = null;
      this.#face();
    }
  }
  /** Closes a level's dialog; in Modern the setup may be behind it. */
  closeLevel() {
    if (this.style === "classic" && this.start) this.back();
    else this.dialog = null;
  }

  /** The side at the bottom while a game is set up: the one chosen, or to move. */
  #face() {
    if (this.colour !== "random") this.orientation = this.colour;
    else this.orientation = turnOf(this.start?.position ?? START_FEN);
  }
  choose(colour: PlayColour) {
    this.colour = colour;
    if (this.settingUp) this.#face();
  }

  #take(g: PlayDto) {
    const old = this.game;
    // Answers and events can overtake each other.
    if (old && g.seq < old.seq) return;
    if (g.game !== old?.game || g.loaded || old.loaded || g.mode !== "play") this.#side = g.player;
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
    if (g.game !== old?.game || g.mode !== old.mode) this.#lines = null;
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
  begin(side?: Side, bonusMs = 0) {
    const start = this.start;
    // "Random" from a position plays the side to move.
    const toMove = turnOf(start?.position ?? START_FEN);
    const colour = side ?? this.colour;
    const mine = colour !== "random" ? colour : start ? toMove : Math.random() < 0.5 ? "white" : "black";
    return this.#begin({ ...this.#setup(mine), start, bonusMs });
  }
  #setup(mine: Side): PlaySetupDto {
    return { start: null, white: mine === "white", pace: this.pace, elo: this.elo, bonusMs: 0, ...this.#about() };
  }
  /** Another game as this one, as New game does in Fritz: at once, with the other colour. Modern sets it up. */
  another() {
    const [g, theme] = [this.game, this.theme];
    this.puzzle = null;
    if (theme) {
      const side = !g || g.loaded ? turnOf(theme.start.position) : theme.change ? other(g.player as Side) : (g.player as Side);
      return this.#begin({ ...this.#setup(side), start: theme.start });
    }
    if (this.style === "modern") return this.prepare();
    this.start = null;
    const played = g && !g.loaded && g.moves.length;
    const side = played ? other(g.player as Side) : g ? (g.player as Side) : undefined;
    return this.begin(side);
  }
  /** Theme blitz: this game and the next ones start from the position shown. */
  async beginTheme(change: boolean) {
    const fen = this.fen;
    try {
      const start = await api.playStartOf(fen);
      if (!start) return;
      this.puzzle = null;
      this.theme = { start, change };
      this.notationTab = "training";
      await this.#begin({ ...this.#setup(turnOf(fen)), start });
    } catch (e) {
      notices.error(e);
    }
  }
  /** The same game again with the other colour. */
  rematch() {
    const g = this.game;
    if (!g) return;
    // After a reload of the page, how it began is read off the game.
    const start = g.startFen === START_FEN ? null : { fen: g.startFen, moves: [], position: g.startFen, title: "", dests: {} };
    const same = this.#begun ?? { start, pace: g.pace, elo: g.elo, bonusMs: 0 };
    return this.#begin({ ...same, white: g.player !== "white", ...this.#about() });
  }
  #about() {
    return { coach: this.coach, name: this.name.trim() || "You", date: pgnDate(new Date()) };
  }
  async #begin(setup: PlaySetupDto): Promise<boolean> {
    if (this.starting) return false;
    this.starting = true;
    try {
      const g = await api.playNew(setup);
      this.#begun = setup;
      this.#take(g);
      this.setup = false;
      this.dialog = null;
      this.start = null;
      this.orientation = setup.white ? "white" : "black";
      return true;
    } catch (e) {
      notices.error(e);
      return false;
    } finally {
      this.starting = false;
    }
  }

  async move(orig: string, dest: string, promotion: string | null = null) {
    if (this.puzzle) return this.#solve(orig, dest, promotion);
    // A move on the board of a new game starts it, for the side that made it.
    if (this.settingUp && !(await this.begin(turnOf(this.fen)))) return void this.redraw++;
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
    // A new game starts with the engine's move.
    if (this.settingUp) return void this.begin(other(turnOf(this.fen)));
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

  setMode = (mode: PlayModeDto) => this.#do(() => api.playMode(mode));
  /** Infinite analysis on or off; a game that was only opened stays without an opponent. */
  async toggleAnalysis() {
    if (this.analysing) return this.setMode(this.game!.loaded ? "off" : "play");
    if (this.settingUp && !(await this.begin(turnOf(this.fen)))) return;
    this.puzzle = null;
    this.show("engine", true);
    await this.setMode("analysis");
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
  /** First the piece, then the move; in a dialog in Classic. */
  hint() {
    if (this.style === "classic") return void (this.dialog = "hint");
    return this.hintInPanel();
  }
  hintInPanel() {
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
    if (!this.inGame || !this.game) return;
    const end = this.game.moves.length;
    const to = Math.max(0, Math.min(end, ply));
    this.at = to === end ? null : to;
  }

  // ---- puzzles (TRN-01) --------------------------------------------------------

  /** Shows the next puzzle; the game waits behind it. */
  async nextPuzzle() {
    try {
      const data = await api.playPuzzle(prefs.get("playPuzzle", 0));
      if (this.inGame) this.#facing = this.orientation;
      this.shapes = [];
      this.promotion = null;
      this.dialog = null;
      this.setup = true;
      this.notationTab = "training";
      this.show("notation", true);
      this.orientation = data.player as Side;
      const puzzle = { data, step: 0, said: "", done: false };
      this.puzzle = puzzle;
      this.#puzzleReply(puzzle, 700);
    } catch (e) {
      notices.error(e);
    }
  }
  /** Out of a puzzle, to what else there is to practise. */
  allPractice() {
    this.puzzle = null;
    if (this.style === "classic") return this.back();
    if (this.inGame) this.#facing = this.orientation;
    this.setup = true;
    this.tab = "practice";
    this.#face();
  }
  /** The opponent's move, after a moment. */
  #puzzleReply(at: Puzzle, ms: number) {
    setTimeout(() => {
      if (this.puzzle === at) this.puzzle = { ...at, step: at.step + 1 };
    }, ms);
  }
  #solve(orig: string, dest: string, promotion: string | null) {
    const p = this.puzzle;
    const step = p?.data.steps[p.step];
    if (!p || !step) return;
    const role = promotion ? (promotion === "knight" ? "n" : promotion[0]) : "";
    const verdict = tryPuzzle(step, orig + dest + role);
    if (verdict === "promotion") return void (this.promotion = { orig, dest });
    this.shapes = [];
    if (verdict === "wrong") {
      this.puzzle = { ...p, said: "That isn’t it. Try again." };
      this.redraw++;
      return;
    }
    const done = p.step + 1 >= p.data.steps.length || step.mates.includes(orig + dest + role);
    const next = { ...p, step: done ? p.data.steps.length : p.step + 1, said: "Right.", done };
    this.puzzle = next;
    if (done) prefs.set("playPuzzle", (p.data.index + 1) % p.data.count);
    else this.#puzzleReply(next, 450);
  }
  puzzleHint() {
    const p = this.puzzle;
    const step = p?.data.steps[p.step];
    if (step) this.shapes = [{ orig: step.uci.slice(0, 2) as Key, brush: "green" }];
  }

  // ---- what's written about the game -----------------------------------------------

  /** What's written about the move looked at. */
  get note(): PlayNoteDto {
    return (this.ply && this.game?.moves[this.ply - 1].note) || { text: "", nags: [] };
  }
  /** The text before the move looked at, which is the one after the move before it. */
  get textBefore(): string {
    const g = this.game;
    if (!g) return "";
    return this.ply > 1 ? g.moves[this.ply - 2].note.text : g.intro;
  }
  setText(slot: "before" | "after", text: string) {
    const g = this.game;
    if (!g) return;
    const ply = Math.max(0, slot === "after" ? this.ply : this.ply - 1);
    const nags = ply ? g.moves[ply - 1].note.nags : [];
    return this.#do(() => api.playNote(ply, { text, nags }));
  }
  mark(nag: number) {
    const [ply, note] = [this.ply, this.note];
    if (ply) return this.#do(() => api.playNote(ply, { ...note, nags: toggleNag(note.nags, nag) }));
  }
  medal(id: MedalDto) {
    const had = this.game?.medals ?? [];
    return this.#do(() => api.playMedals(had.includes(id) ? had.filter((m) => m !== id) : [...had, id]));
  }
  setDetails = (details: PlayDetailsDto) => this.#do(() => api.playDetails(details));

  // ---- files and the clipboard --------------------------------------------------------

  /** Puts a game on the board to look at. */
  async load(source: PlaySourceDto) {
    if (this.starting) return;
    this.starting = true;
    try {
      this.#take(await api.playLoad(source, this.#setup("white")));
      this.#begun = null;
      this.puzzle = this.theme = this.start = this.dialog = null;
      this.setup = false;
      this.orientation = "white";
    } catch (e) {
      notices.error(e);
    } finally {
      this.starting = false;
    }
  }
  async openFile() {
    const path = await openDialog({ title: "Open a game", filters: PGN_FILTER, defaultPath: await inDocuments() });
    if (typeof path === "string") await this.load({ kind: "file", path });
  }
  async save() {
    try {
      notices.show(`Saved in ${await api.playSave()}`);
    } catch (e) {
      notices.error(e);
    }
  }
  async saveAs() {
    const path = await saveDialog({
      title: "Save the game as",
      filters: PGN_FILTER,
      defaultPath: await inDocuments(`${this.title || "Game"}.pgn`),
    });
    if (!path) return;
    try {
      await api.playExport(path);
      notices.show("Game saved");
    } catch (e) {
      notices.error(e);
    }
  }
  async pasteGame() {
    try {
      const text = await api.clipboardText();
      if (text?.trim()) await this.load({ kind: "text", text });
      else notices.show("There’s no game on the clipboard. Copy a game’s PGN and try again.", "error");
    } catch (e) {
      notices.error(e);
    }
  }
  async copyGame() {
    try {
      await api.copyText(await api.playPgn());
      notices.show("Game copied");
    } catch (e) {
      notices.error(e);
    }
  }
  /** A new game from a position that was set up. */
  async prepareAt(fen: string) {
    try {
      const start = await api.playStartOf(fen);
      if (start) this.prepare(start);
    } catch (e) {
      notices.error(e);
    }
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
  /** To the database app: with the game, if there is one, at the move looked at. */
  async analyse(task: EditorTaskDto | null = null) {
    try {
      const g = this.inGame ? this.game : null;
      if (g?.moves.length) await api.playOpenGame(task === "blunderCheck" ? null : this.ply, task);
      else await api.openEditorWindow(null);
    } catch (e) {
      notices.error(e);
    }
  }
}

export const play = new PlayStore();
