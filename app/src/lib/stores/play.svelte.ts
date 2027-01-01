// The Play zone (PLAY-13): one game against the engine, whichever style
// shows it. Rust has the game and its clocks (app/src-tauri/src/play.rs);
// this has what's only on screen: the move looked at, the arrows, and the
// new game being set up.
import type { DrawShape } from "@lichess-org/chessground/draw";
import type { Key } from "@lichess-org/chessground/types";
import { untrack } from "svelte";
import { save as saveDialog, open as openDialog } from "@tauri-apps/plugin-dialog";
import { api, errorMessage, onPlay, onPlayLines, onPlayStart } from "../api";
import type { AnalysisDto } from "../bindings/AnalysisDto";
import type { EditorTaskDto } from "../bindings/EditorTaskDto";
import type { EngineDto } from "../bindings/EngineDto";
import type { MedalDto } from "../bindings/MedalDto";
import type { PlayCalculationDto } from "../bindings/PlayCalculationDto";
import type { PlayDetailsDto } from "../bindings/PlayDetailsDto";
import type { PlayDto } from "../bindings/PlayDto";
import type { PlayModeDto } from "../bindings/PlayModeDto";
import type { PlayNoteDto } from "../bindings/PlayNoteDto";
import type { PlayOpponentDto } from "../bindings/PlayOpponentDto";
import type { PlayPaceDto } from "../bindings/PlayPaceDto";
import type { PlayRatingDto } from "../bindings/PlayRatingDto";
import type { PlayRatingsDto } from "../bindings/PlayRatingsDto";
import type { PlaySetupDto } from "../bindings/PlaySetupDto";
import type { PlaySourceDto } from "../bindings/PlaySourceDto";
import type { PlayStartDto } from "../bindings/PlayStartDto";
import { knownBoardBackground, knownBoardTheme } from "../boardThemes";
import {
  clockPace,
  opponentOf,
  other,
  pgnDate,
  promotes,
  readPace,
  speedOf,
  START_DESTS,
  START_FEN,
  toggleNag,
  turnOf,
  type Side,
} from "../play";
import { inDocuments, PGN_FILTER } from "./db.svelte";
import { notices } from "./notify.svelte";
import { prefs } from "./prefs.svelte";

export type PlayStyle = "modern" | "classic";
export type PlayColour = Side | "random";
export type PlayDialog =
  | "new" | "opponent" | "blitz" | "long" | "time" | "depth" | "hint" | "position" | "theme" | "details" | "book"
  | "text-before" | "text-after" | "engines" | "add-engine" | "options" | "about" | "build-book"
  | "rated" | "ratings";
/** Dialogs that belong to the game going on: its clocks don't wait for them. */
const IN_GAME: PlayDialog[] = ["hint"];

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
  /** The dialog this one was opened from, to go back to. */
  #under = $state<PlayDialog | null>(null);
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
  /** The first square of a calculated move. */
  picked = $state<string | null>(null);
  /** While calculating: the position the line leads to is on the board. */
  peeking = $state(false);
  /** What the hint said there. */
  calcMessage = $state("");
  /** Raised to put the board back as the game has it (a move that wasn't played). */
  redraw = $state(0);
  /** Modern's setup: a game, or practice. */
  tab = $state<"play" | "practice">("play");
  /** The tab in Classic's notation pane. */
  notationTab = $state<NotationTab>("notation");
  /** Theme blitz: every new game starts here. */
  theme = $state.raw<{ start: PlayStartDto; change: boolean } | null>(null);
  /** The next Theme blitz changes sides after each game. */
  changeSides = $state(false);
  /** What the engine thinks, or thought last (see `thoughts`). */
  #lines = $state.raw<AnalysisDto | null>(null);
  /** The engines there are; undefined until they're known. */
  engines = $state.raw<EngineDto[] | undefined>(undefined);
  /** The one new games are played against: the one chosen, else the default. */
  get engine(): EngineDto | null | undefined {
    const [all, id] = [this.engines, prefs.get("playEngine", "")];
    return all && (all.find((e) => e.id === id) ?? all.find((e) => e.isDefault) ?? all[0] ?? null);
  }
  /** Null: the default one, whichever that is. */
  chooseEngine(id: string | null) {
    prefs.set("playEngine", id ?? "");
  }

  /** The player's ratings (PLAY-06); null until they're read. */
  ratings = $state.raw<PlayRatingsDto | null>(null);
  ratingsError = $state("");
  /** The game that was cancelled: an event about it can still be on its way. */
  #gone: number | null = null;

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
  /** Counts the changes of the start asked for: only the last one's answer counts. */
  #starts = 0;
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
  /** The opponent's playing style (PLAY-05); null: the engine as it is. */
  get opponent(): PlayOpponentDto | null {
    return this.hasStyles ? opponentOf(prefs.get("playOpponent", "")).id : null;
  }
  set opponent(o: PlayOpponentDto | null) {
    prefs.set("playOpponent", o ?? "");
  }
  /** Who the game set up is against: a rated one is against the engine itself. */
  get nextOpponent(): PlayOpponentDto | null {
    return this.rated ? null : this.opponent;
  }
  /** Whether the engine shows enough lines for a style to choose from, as `shows_lines` in play.rs. */
  get hasStyles(): boolean {
    const lines = this.engine?.declared.find((o) => o.name.toLowerCase() === "multipv");
    return lines?.type === "spin" && lines.max >= 10;
  }
  /** Who the engine plays as in this game or the one set up: "Attacker", "Stockfish 19". */
  get foe(): string {
    const g = this.settingUp ? null : this.game;
    const style = g ? g.opponent : this.nextOpponent;
    return style ? opponentOf(style).name : ((g ? g.engine : this.engine?.name) ?? "No engine");
  }
  // ---- rated games (PLAY-06) ---------------------------------------------------

  /** The engine can be held to a rating, so a game against it can be rated. */
  get canRate(): boolean {
    return !!this.eloRange;
  }
  /** The next game counts: it needs clocks and the usual position, and isn't for practice. */
  get rated(): boolean {
    // Classic's own New game is casual: there it's chosen in the dialog.
    const asked = this.style === "modern" ? this.settingUp : this.dialog === "new" || this.#under === "new";
    return asked && prefs.get("playRated", false) && this.canRate && !this.start && this.pace.kind === "clock" && !this.settingTheme;
  }
  set rated(on: boolean) {
    prefs.set("playRated", on);
    if (!on) return;
    if (this.start) this.resetStart();
    this.#needClock();
  }
  /** The times being chosen are a rated game's. */
  get settingRated(): boolean {
    return this.rated || this.#under === "rated";
  }
  #needClock() {
    if (this.pace.kind !== "clock") this.pace = clockPace(5, 0);
  }
  /** The opponent's rating in a rated game, which full strength isn't. */
  get ratedElo(): number | null {
    return this.elo ?? this.eloRange?.max ?? null;
  }
  /** In a rated game, the engine takes less of its time. */
  get fast(): boolean {
    return prefs.get("playFast", true);
  }
  set fast(on: boolean) {
    prefs.set("playFast", on);
  }
  /** The player's rating at the time set. */
  get myRating(): PlayRatingDto | null {
    const speed = speedOf(this.pace);
    return this.ratings?.speeds.find((s) => s.speed === speed) ?? null;
  }
  /** A rated game is going on: no help, and nothing else until it's over. */
  get serious(): boolean {
    return !!this.game?.rated && !this.game.outcome;
  }
  /** Says so, when something would leave it. */
  #finishFirst(): boolean {
    if (this.serious) notices.show("Finish your rated game first, or resign it.", "error");
    return this.serious;
  }
  async loadRatings() {
    try {
      this.ratings = await api.playRatings();
      this.ratingsError = "";
    } catch (e) {
      this.ratingsError = errorMessage(e);
    }
  }
  /** The Rated game command: Classic's dialog, or Modern's setup with Rated chosen. */
  openRated() {
    if (this.#finishFirst()) return;
    if (this.style === "modern") {
      this.prepare();
      this.rated = true;
    } else {
      this.#needClock();
      this.dialog = "rated";
    }
  }
  async beginRated(colour: PlayColour = this.colour) {
    const mine = colour !== "random" ? colour : Math.random() < 0.5 ? "white" : "black";
    const setup = { ...this.#setup(mine), elo: this.ratedElo, opponent: null, coach: false, rated: true, fast: this.fast };
    if (await this.#begin(setup)) this.theme = null;
  }
  /** Leaves a rated game that doesn't count yet. */
  async cancel() {
    const g = this.game;
    if (!g) return;
    try {
      await api.playCancel();
    } catch (e) {
      return notices.error(e);
    }
    this.#gone = g.game;
    this.game = this.at = this.dialog = null;
    this.setup = true;
    this.tab = "play";
    this.#face();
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
  /** The game is what's on the board. */
  get inGame(): boolean {
    return !!this.game && !this.settingUp;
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
    if (this.settingUp || !g) return this.startFen;
    if (g.ask && this.live) return g.ask.fen;
    return this.ply ? g.moves[this.ply - 1].fen : g.startFen;
  }
  get lastMove(): string | null {
    const g = this.game;
    if (this.settingUp || !g) return this.start?.moves.at(-1) ?? null;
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
    return this.playing && this.inGame && !this.held && !this.calc;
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
    return this.settingUp ? this.canBegin && !this.dialog && !this.rated : this.against && !this.serious;
  }
  get canTakeBack(): boolean {
    return this.inGame && !this.held && !this.calc && !this.serious && !!this.game?.moves.length;
  }
  /** The lines being calculated (TRN-08). */
  get calc(): PlayCalculationDto | null {
    return (this.inGame && this.game!.calculations.find((c) => c.open)) || null;
  }
  /** Its options: a look at the position, and Score now before the game is over. */
  get calcLook(): boolean {
    return prefs.get("playCalcLook", true);
  }
  set calcLook(on: boolean) {
    if (!on) this.peeking = false;
    prefs.set("playCalcLook", on);
  }
  get calcScoreInGame(): boolean {
    return prefs.get("playCalcScoreInGame", true);
  }
  set calcScoreInGame(on: boolean) {
    prefs.set("playCalcScoreInGame", on);
  }
  get canCalculate(): boolean {
    return this.inGame && !this.held && !this.calc && !this.serious && !!this.engine;
  }
  /** A hint, a suggestion or the threat can be asked for. */
  get canAsk(): boolean {
    return this.myTurn && !this.asking && !this.serious;
  }
  get canReplay(): boolean {
    return this.open && !!this.game?.canReplay;
  }
  /** The moves that can be made: the game's, or either side's that lead to where the next one starts. */
  get dests(): Partial<Record<string, string[]>> {
    if (this.settingUp) return this.starting ? {} : this.startDests;
    return this.open && this.live ? this.game!.dests : {};
  }
  /** The position the next game starts from, and what can be moved there. */
  get startFen(): string {
    return this.start?.position ?? START_FEN;
  }
  get startDests(): Partial<Record<string, string[]>> {
    return this.start ? this.start.dests : START_DESTS;
  }
  /** The side the player will have, as far as it's known. */
  get startSide(): Side {
    return this.colour === "random" ? turnOf(this.startFen) : this.colour;
  }
  /** A game can start there: it isn't mate or stalemate. */
  get canBegin(): boolean {
    return !!this.engine && !this.starting && !!Object.keys(this.startDests).length;
  }
  /** Theme blitz is being set up. */
  get settingTheme(): boolean {
    return this.dialog === "theme" || this.#under === "theme" || (this.style === "modern" && this.settingUp && this.tab === "practice");
  }
  get check(): boolean {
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
    return this.isMe(side) ? this.name.trim() || "You" : this.foe;
  }
  /** While a colour is drawn at random, you're at the bottom. */
  isMe(side: Side): boolean {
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
    if (!setup && this.game!.loaded) return null;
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
        if (g.mode !== "play" || g.rated) return; // a rated game waits for nobody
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
      void this.loadRatings();
      await this.#takeStart();
      await this.loadEngine();
    })();
    return () => {
      clearInterval(timer);
      stopPausing();
      for (const stop of stops) void stop.then((f) => f());
    };
  }

  /** `choose`: plays against one that wasn't there before. */
  async loadEngine(choose = false) {
    try {
      const before = this.engines ?? [];
      this.engines = await api.listEngines();
      const added = this.engines.find((e) => !before.some((b) => b.id === e.id));
      if (choose && added) this.chooseEngine(added.id);
    } catch (e) {
      this.engines = [];
      notices.error(e);
    }
  }

  async #takeStart() {
    const start = await api.takePlayStart().catch(() => null);
    if (start) this.prepare(start);
  }

  /** Sets up a new game, from `start` if given. The one going on stays until it starts. */
  prepare(start: PlayStartDto | null = null) {
    if (this.#finishFirst()) return;
    if (this.inGame) this.#facing = this.orientation;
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
    this.dialog = this.#under = null;
    this.start = null;
    if (this.game) {
      if (!this.inGame) this.orientation = this.#facing;
      this.setup = false;
    } else {
      this.#face();
    }
  }
  /** Opens a dialog over the new game's, which is there again after it. */
  openOver(dialog: PlayDialog) {
    this.#under = this.dialog;
    this.dialog = dialog;
  }
  closeOver() {
    this.dialog = this.#under;
    this.#under = null;
  }

  // ---- where a new game starts ---------------------------------------------------

  /** Another start: `moves` from `fen` (null: the usual position). */
  async startAt(fen: string | null, moves: string[], title = "") {
    const asked = ++this.#starts;
    try {
      const { start } = await api.playLine(fen, moves);
      if (asked === this.#starts) this.#startWith({ ...start, title });
    } catch (e) {
      this.redraw++;
      notices.error(e);
    }
  }
  /** The board isn't turned round while moves are made for both sides, so the player's side is settled. */
  #startWith(start: PlayStartDto) {
    if (!start.fen && !start.moves.length) return this.resetStart();
    const side = this.colour !== "random" ? this.colour : this.settingUp ? this.orientation : this.startSide;
    this.start = start;
    this.#startColour = side;
  }
  resetStart() {
    this.#starts++;
    this.start = null;
    if (this.settingUp) this.#face();
  }
  /** One move further from the start chosen, for whoever is to move. */
  step(uci: string) {
    const { fen, moves, title } = this.start ?? { fen: null, moves: [], title: "" };
    return this.startAt(fen, [...moves, uci], title);
  }
  stepBack() {
    if (this.start?.moves.length) return this.startAt(this.start.fen, this.start.moves.slice(0, -1), this.start.title);
  }
  /** The same by moving a piece. */
  place(orig: string, dest: string) {
    if (promotes(this.startFen, orig, dest)) this.promotion = { orig, dest };
    else return this.step(orig + dest);
  }
  promoteStart(role: string | null) {
    const p = this.promotion;
    this.promotion = null;
    if (p && role) void this.step(p.orig + p.dest + role);
    else this.redraw++;
  }

  /** The side at the bottom while a game is set up: the one chosen, or to move. */
  #face() {
    if (this.colour !== "random") this.orientation = this.colour;
    else this.orientation = turnOf(this.startFen);
  }
  choose(colour: PlayColour) {
    this.colour = colour;
    if (this.settingUp) this.#face();
  }

  #take(g: PlayDto) {
    const old = this.game;
    // Answers and events can overtake each other.
    if (g.game === this.#gone || (old && g.seq < old.seq)) return;
    if (g.rated?.recorded && !(old?.game === g.game && old.rated?.recorded)) void this.loadRatings();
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
      // A calculated promotion is still to be chosen when the engine moves.
      const calc = g.game === old?.game ? this.calc?.id : undefined;
      if (!g.calculations.some((c) => c.open && c.id === calc)) this.promotion = null;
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
  async begin(side?: Side, bonusMs = 0): Promise<boolean> {
    const start = this.start;
    // "Random" from a position plays the side to move.
    const toMove = turnOf(this.startFen);
    const colour = side ?? this.colour;
    const mine = colour !== "random" ? colour : start ? toMove : Math.random() < 0.5 ? "white" : "black";
    if (!(await this.#begin({ ...this.#setup(mine), start, bonusMs }))) return false;
    this.theme = null;
    return true;
  }
  #setup(mine: Side): PlaySetupDto {
    return { start: null, white: mine === "white", pace: this.pace, elo: this.elo, engine: this.engine?.id ?? null, opponent: this.opponent, bonusMs: 0, rated: false, fast: false, ...this.#about() };
  }
  /** Another game at once, against someone else: with the same colour, or as it's set up. */
  beginAgainst(opponent: PlayOpponentDto | null, elo: number | null) {
    if (this.#finishFirst()) return;
    // What this engine can't do stays as it was, for one that can.
    if (this.hasStyles) this.opponent = opponent;
    if (this.eloRange) this.elo = elo;
    const g = this.inGame ? this.game! : null;
    if (!g) return this.begin();
    this.start = null;
    return this.begin(g.loaded ? undefined : (g.player as Side));
  }
  /** Another game as this one, as New game does in Fritz: at once, with the other colour. Modern sets it up. */
  another() {
    if (this.#finishFirst()) return;
    const [g, theme] = [this.game, this.theme];
    if (theme) {
      const side = !g || g.loaded ? turnOf(theme.start.position) : theme.change ? other(g.player as Side) : (g.player as Side);
      return this.#begin({ ...this.#setup(side), start: theme.start });
    }
    if (this.style === "modern") return this.prepare();
    // Classic's first game starts where the board is.
    if (!g && this.start) return this.begin();
    this.start = null;
    const played = g && !g.loaded && g.moves.length;
    const side = played ? other(g.player as Side) : g ? (g.player as Side) : undefined;
    return this.begin(side);
  }
  /** Theme blitz's setup, from its own start, the position shown or the start being chosen. */
  openTheme() {
    if (this.#finishFirst()) return;
    const g = this.inGame ? this.game! : null;
    if (g) this.#facing = this.orientation;
    const start = this.theme?.start ?? (g ? null : this.start);
    const side = g && !g.loaded ? (g.player as Side) : null;
    if (this.style === "modern") {
      this.setup = true;
      this.tab = "practice";
    } else {
      this.dialog = "theme";
    }
    if (start || !g) {
      this.start = start;
      if (side) this.#startColour = side;
      if (this.settingUp) this.#face();
      return;
    }
    this.start = null;
    if (this.settingUp) this.orientation = side ?? this.#facing;
    const from = g.startFen === START_FEN ? null : g.startFen;
    const moves = g.moves.slice(0, this.ply).map((m) => m.uci);
    return this.startAt(from, moves).then(() => {
      if (side && this.start) this.#startColour = side;
    });
  }
  /** Theme blitz: this game and the next ones start from the position chosen. */
  async beginTheme() {
    const { start, changeSides: change } = this;
    if (!start || !(await this.begin())) return;
    this.theme = { start, change };
    this.notationTab = "training";
  }
  /** The same game again with the other colour. */
  rematch() {
    const g = this.game;
    if (!g) return;
    // After a reload of the page, how it began is read off the game.
    const start = g.startFen === START_FEN ? null : { fen: g.startFen, moves: [], position: g.startFen, title: "", dests: {} };
    const same = this.#begun ?? { start, pace: g.pace, elo: g.elo, engine: this.engine?.id ?? null, opponent: g.opponent, bonusMs: 0, rated: !!g.rated, fast: !!g.rated && this.fast };
    // A rated game that was taken back went on as a casual one.
    const rated = !!g.rated;
    return this.#begin({ ...same, rated, fast: rated && same.fast, opponent: rated ? null : same.opponent, white: g.player !== "white", ...this.#about() });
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
      this.dialog = this.#under = null;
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
    // On a new game's board both sides' moves lead to where it starts; Play starts it.
    if (this.settingUp) return promotion ? this.step(orig + dest + promotion[0].replace("k", "n")) : this.place(orig, dest);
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
    if (this.calc) return this.#promoteCalc(role);
    if (this.settingUp) return this.promoteStart(role);
    const p = this.promotion;
    this.promotion = null;
    if (p && role) void this.move(p.orig, p.dest, role);
    else this.redraw++;
  }
  answer = (keep: boolean) => this.#do(() => api.playAnswer(keep));
  takeBack = async () => {
    const rated = !!this.game?.rated;
    await this.#do(api.playTakeBack);
    // What's played on from a rated game is casual, so the coach is back.
    if (rated && this.game && !this.game.rated && this.coach) await this.#do(() => api.playCoach(true));
  };
  /** In a rated game only on the player's turn. */
  get canOfferDraw(): boolean {
    const g = this.game;
    return this.against && !!g?.started && (!this.serious || g.turn === g.player);
  }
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
    if (!this.inGame || !this.game || this.calc) return;
    const end = this.game.moves.length;
    const to = Math.max(0, Math.min(end, ply));
    this.at = to === end ? null : to;
  }

  // ---- assisted calculation (TRN-08) ------------------------------------------------

  /** Works lines out from the position shown; the game goes on. */
  async calculate() {
    if (!this.canCalculate) return;
    // The panel is one of Classic's panes.
    if (this.style === "classic") this.show("notation", true);
    this.#still();
    this.shapes = [];
    this.message = "";
    await this.#do(() => api.playCalculate(this.ply));
  }
  /** Nothing picked, shown or said. */
  #still() {
    this.picked = null;
    this.peeking = false;
    this.calcMessage = "";
    this.#calcHint = null;
  }
  async calcMove(orig: string, dest: string, promotion: string | null = null) {
    this.#still();
    try {
      const answer = await api.playCalcMove(orig, dest, promotion);
      if (answer.kind === "needsPromotion") this.promotion = { orig, dest };
      else if (answer.kind === "played") this.#take(answer.state);
    } catch (e) {
      notices.error(e);
    }
  }
  #promoteCalc(role: string | null) {
    const p = this.promotion;
    this.promotion = null;
    if (p && role) void this.calcMove(p.orig, p.dest, role);
  }
  calcGoto(step: number) {
    this.#still();
    return this.#do(() => api.playCalcGoto(step));
  }
  /** One move back (-1) or on (1) along the lines. */
  calcStep(way: -1 | 1) {
    const c = this.calc;
    if (!c) return;
    const to = way < 0 ? c.steps.find((s) => s.id === c.at)?.parent : c.steps.find((s) => s.parent === c.at)?.id;
    if (to !== undefined) return this.calcGoto(to);
  }
  calcUndo() {
    this.#still();
    return this.#do(api.playCalcUndo);
  }
  calcDone(minimize = false) {
    this.#still();
    this.promotion = null;
    return this.#do(() => api.playCalcDone(minimize));
  }
  /** Goes on with a calculation that was put away. */
  async calcResume(ply: number) {
    await this.goTo(ply);
    await this.calculate();
  }
  calcScore = (id: number) => this.#do(() => api.playCalcScore(id));
  calcDelete = (id: number) => this.#do(() => api.playCalcDelete(id));
  /** Shows the position the line leads to, for as long as it's held. */
  peek(on: boolean) {
    const looks = on && this.calcLook && !!this.calc?.at;
    if (looks && !this.peeking) void this.#do(api.playCalcPeek);
    this.peeking = looks;
  }
  #calcHint: { piece: string; uci: string } | null = null;
  /** A good move that isn't entered yet: first the piece, then the move. */
  async calcHint() {
    const known = this.#calcHint;
    if (known) return void (this.calcMessage = `${known.uci} is a good move here.`);
    const c = this.calc;
    if (!c || this.asking) return;
    this.asking = true;
    try {
      const h = await api.playCalcHint();
      const now = this.calc;
      if (now?.id !== c.id || now.at !== c.at || now.steps.length !== c.steps.length) return;
      this.#calcHint = h;
      const more = c.steps.some((s) => s.parent === c.at) ? "There’s another good move here. " : "";
      this.calcMessage = h ? `${more}Look at the ${h.piece}. Press Hint again for the move.` : "You have the good moves here.";
    } catch (e) {
      this.calcMessage = errorMessage(e);
    } finally {
      this.asking = false;
    }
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
    if (this.#finishFirst()) return;
    if (this.starting) return;
    this.starting = true;
    try {
      this.#take(await api.playLoad(source, this.#setup("white")));
      this.#begun = null;
      this.theme = this.start = this.dialog = null;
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
  /** The position the piece editor begins with. */
  get editFen(): string {
    return this.#under ? this.startFen : this.fen;
  }
  /** A new game from a position that was set up: the one being set up, or another. */
  async useFen(fen: string) {
    if (this.#finishFirst()) return;
    try {
      const { start } = await api.playLine(fen, []);
      if (!this.dialog && !(this.style === "modern" && this.settingUp)) return this.prepare(start.fen ? start : null);
      this.#starts++;
      this.start = start.fen ? start : null;
      this.#startColour = "random";
      if (this.settingUp) this.#face();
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
    if (this.#finishFirst()) return;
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
