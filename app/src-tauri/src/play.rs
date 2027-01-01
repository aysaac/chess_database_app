//! The Play zone's game against the engine (PLAY-01, -02, -04, -14). The
//! rules, clocks and result are `chess_engine::play`; this adds the engines,
//! the coach and saving.
//!
//! **One game at a time**, as there is one Play zone window. The window
//! shows [`Zone::view`], and gets it again as the `play` event whenever it
//! changes by itself: the engine moved, or a clock ran out.
//!
//! **Two engine processes.** The opponent's strength is limited with options
//! of the process it runs in, so the coach (warnings, hints, threats) has a
//! process of its own at full strength ([`Trainer`]). It's the default engine,
//! whichever one plays ([`Engines`]). Each starts when it's
//! first needed, and both quit with the window.
//!
//! **Opponents with a style** (PLAY-05) are that same engine, asked for
//! several lines; `chess_engine::style` chooses the move among them.
//!
//! **What overtakes what.** Every change to the game raises `State::change`.
//! A search belongs to the change it was started at: once that's passed, it
//! stops and what it found is dropped. Searches run outside the state lock.
//! Lock order: `player`, `coach`, `watch` or `saving` before `state`.
//!
//! **Saving.** A game that ends, or is left after a few moves, is put in
//! `State::queue` in the same breath, and leaves it once it's in the
//! database. One that couldn't be saved is tried again with the next. The
//! player can also save it at any time: `Current::home` then says where, and
//! its end replaces it there. Notes made after that are saved at once.
//!
//! **Looking at a game** (`Zone::load`): it's the current game with the engine
//! off. While its moves are untouched, `Current::source` is the game as it
//! was, so saving it keeps its variations. Having the engine play makes it a
//! new game of the player's.
//!
//! **Rated games** (PLAY-06) are played without any help, and nothing that
//! gives some away is sent while one goes on: `Current::check_casual` guards
//! the commands, `Current::dto` and `search_move` keep the engine's scores
//! back. Its result is worked out the moment it ends and waits in
//! `State::results` until it's saved, like the game itself. Leaving one is
//! losing it, but for the first two moves or when the engine fails.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chess_core::game::{Game, GameResult, Headers, Nag, NodeId};
use chess_core::notation::{san, uci};
use chess_core::polyglot::Book;
use chess_core::position::{self, find_move, parse_uci};
use chess_core::shakmaty::{Chess, Color, Move, Position, Role, Square};
use chess_db::{MEDALS_TAG, Medals};
use chess_engine::play::{Ending, Outcome, Pace, PlayGame, Stage, elo_range, strength_options};
use chess_engine::rating::{Speed, after_game};
use chess_engine::style::{self, Style};
use chess_engine::training::{Evals, judge};
use chess_engine::{
    AnalysisRequest, AnalysisUpdate, Analyzer, AnalyzerEvent, Engine, EngineError, Info, Limits, Score,
    SearchPosition, threat,
};

use crate::dto::AnalysisDto;
use crate::dto::medal::medal_dtos;
use crate::dto::play::{
    PlayAnswerDto, PlayAskDto, PlayClocksDto, PlayDetailsDto, PlayDto, PlayHintDto, PlayModeDto, PlayMoveDto,
    PlayNoteDto, PlayOpponentDto, PlayOutcomeDto, PlayPaceDto, PlayRatedDto, PlayRatedGameDto, PlayScoreDto,
    PlaySetupDto, PlayStageDto, PlayStartDto,
};
use crate::engines::{Target, analysis_dto, eval_dto, usable_options};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::ratings;
use crate::settings::EngineConfig;
use crate::state::GameHome;
use crate::training::Trainer;
use crate::view::{color_name, dests};

#[path = "play_calculation.rs"]
mod calculation;

/// The engine doesn't answer faster than this, so its move can be seen,
/// unless its clock is short of time.
const ANSWER_AFTER: Duration = Duration::from_millis(500);
const SHORT_OF_TIME_MS: u64 = 15_000;
/// How long it still looks when it has to move now (PLAY-14).
const HURRIED: Duration = Duration::from_millis(150);
/// The coach's searches: for the best move, and of the move made.
const CHECK_MS: u64 = 250;
const HINT_MS: u64 = 600;
/// An unfinished game is worth saving from this many moves by either side.
const WORTH_SAVING: usize = 4;
/// The engine agrees to a draw from this move on, if it isn't better.
const DRAW_FROM_MOVE: u32 = 30;
const NOT_BETTER_CP: i32 = 10;
/// Lines of an infinite analysis.
const ANALYSIS_LINES: u32 = 3;
/// A rated game counts from this many moves by either side (PLAY-06).
const COUNTS_FROM: usize = 2;
/// After a refused draw in a rated game, the next can be offered so many half
/// moves later: each answer tells what the engine thinks.
const NEXT_OFFER: usize = 20;
/// How much less time an engine that plays fast takes.
const FAST: u64 = 3;
/// What the saved game's event is, if the player doesn't change it.
const EVENT: &str = "Play zone";
const RATED_EVENT: &str = "Rated game";
/// How often the opponent's thoughts are shown.
const TELL_EVERY: Duration = Duration::from_millis(200);

/// Saves a game and answers where: over the one it's given, or as another.
type SaveGame = dyn Fn(&Game, Option<&GameHome>) -> AppResult<GameHome> + Send + Sync;
/// Adds a rated game that's over (PLAY-06).
type SaveRating = dyn Fn(&PlayRatedGameDto) -> AppResult<()> + Send + Sync;

/// What the zone needs from the app.
pub struct Hooks {
    /// The game changed by itself.
    pub changed: Box<dyn Fn(PlayDto) + Send + Sync>,
    /// What the engine thinks: the opponent's of its move, or an analysis.
    pub lines: Arc<dyn Fn(AnalysisDto) + Send + Sync>,
    pub save: Box<SaveGame>,
    /// The rated games so far (PLAY-06).
    pub ratings: Box<dyn Fn() -> AppResult<Vec<PlayRatedGameDto>> + Send + Sync>,
    pub rate: Box<SaveRating>,
}

/// What a rated game counts for.
struct Rated {
    speed: Speed,
    /// The player's rating before it, and from how many games.
    rating: u16,
    games: usize,
    after: Option<u16>,
    recorded: bool,
    /// Why it isn't.
    error: Option<String>,
    /// The engine stopped, and hasn't moved since.
    failed: bool,
    /// Half moves played when the engine last refused a draw.
    refused: Option<usize>,
}

/// The coach's question, and the move it's about.
struct Ask {
    mv: Move,
    /// The player's side before it: a move of the engine's piece that's
    /// taken back leaves the engine its side.
    player: Color,
    dto: PlayAskDto,
}

struct Current {
    /// The engine that analyses and advises: the default one, whoever plays.
    helper: EngineConfig,
    id: u64,
    game: PlayGame,
    config: EngineConfig,
    elo: Option<u16>,
    opponent: Option<PlayOpponentDto>,
    /// None: a casual game.
    rated: Option<Rated>,
    fast: bool,
    coach: bool,
    mode: PlayModeDto,
    details: PlayDetailsDto,
    /// By ply; 0 is before the first move. Those of moves taken back stay,
    /// for a replay.
    notes: BTreeMap<usize, PlayNoteDto>,
    medals: Medals,
    /// Notes, medals or details no saved game has.
    renoted: bool,
    /// The headers of a game that was loaded.
    base: Option<Headers>,
    /// That game, while no other move is played.
    source: Option<Game>,
    /// Where the unfinished (or loaded) game is saved.
    home: Option<GameHome>,
    /// It was opened in the database app, which edits it from then on.
    handed_over: bool,
    checking: bool,
    ask: Option<Ask>,
    /// The lines the player calculated (TRN-08), the last of their numbers,
    /// and the one being entered.
    calcs: Vec<calculation::Calc>,
    calculated: u32,
    calculating: Option<u32>,
    /// The engine is to move at once.
    hurry: bool,
    /// Its last score, from its side.
    score: Option<Score>,
    /// Its scores after the moves it made, by ply, from White's side.
    evals: Vec<(usize, Score)>,
    name: String,
    date: String,
    /// Moves that no saved or queued game has.
    unsaved: bool,
    /// The game as it last ended, here or before a take back.
    ending: Option<Ended>,
    saved: Option<GameHome>,
    save_error: Option<String>,
    error: Option<String>,
}

/// A game that ended, to know it by when a replay ends it again.
struct Ended {
    moves: Vec<Move>,
    outcome: Outcome,
    player: Color,
    /// In the queue.
    record: u64,
    /// What it counted for and its event, while it's taken back.
    rated: Option<(Rated, String)>,
}

/// How saving went.
struct Tried {
    /// Why a game couldn't be saved.
    game: Option<String>,
    /// Why a rating couldn't.
    rating: Option<String>,
    /// Where games were, by their records.
    homes: Vec<(u64, GameHome)>,
}

/// A game to save.
struct Unsaved {
    record: u64,
    game: Game,
    /// Where it's to replace an earlier state of itself.
    update: Option<GameHome>,
}

#[derive(Default)]
struct State {
    seq: u64,
    change: u64,
    games: u64,
    current: Option<Current>,
    records: u64,
    queue: Vec<Unsaved>,
    /// Rated games that are over and not saved yet, by their `Current::id`.
    results: Vec<(u64, PlayRatedGameDto)>,
    book: Option<PlayBook>,
}

/// The opening book the engine plays from (IO-06), up to a move number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayBook {
    pub path: PathBuf,
    pub until: u32,
}

impl PlayBook {
    /// One of the book's moves, the heavier the likelier.
    fn pick(&self, pos: &Chess) -> Option<Move> {
        if pos.fullmoves().get() > self.until {
            return None;
        }
        let found = File::open(&self.path).and_then(Book::open).and_then(|mut b| b.moves(pos));
        let moves = found.map_err(|e| log::warn!("couldn't read the opening book: {e}")).ok()?;
        let total: u64 = moves.iter().map(|m| u64::from(m.weight)).sum();
        let mut at = chance() % total.max(1);
        moves.iter().filter(|m| m.weight > 0).find_map(|m| {
            let weight = u64::from(m.weight);
            if at < weight {
                return Some(m.mv);
            }
            at -= weight;
            None
        })
    }
}

impl State {
    /// Queues the game to be saved; its number.
    fn enqueue(&mut self, update: Option<GameHome>) -> Option<u64> {
        let c = self.current.as_mut()?;
        self.records += 1;
        (c.unsaved, c.renoted) = (false, false);
        self.queue.push(Unsaved { record: self.records, game: c.record(), update });
        Some(self.records)
    }

    /// Queues the game if it just ended, unless it's the end it had before
    /// moves were taken back and replayed.
    fn record_end(&mut self) {
        let Some(c) = self.current.as_mut().filter(|c| c.unsaved && c.game.played() > 0) else { return };
        let Some(outcome) = c.game.outcome else { return };
        let moves: Vec<Move> = c.game.moves().iter().map(|m| m.mv).collect();
        let player = c.game.player;
        if let Some(e) = &mut c.ending
            && (&e.moves, e.outcome, e.player) == (&moves, outcome, player)
        {
            c.unsaved = false;
            // The very game that was rated.
            if let Some((mut rated, event)) = e.rated.take() {
                if rated.after.is_some() && !self.results.iter().any(|(id, _)| *id == c.id) {
                    (rated.recorded, rated.error) = (true, None);
                }
                c.rated = Some(rated);
                if c.details.event == EVENT {
                    c.details.event = event;
                }
            }
            return;
        }
        c.saved = None;
        let result = c.rate(outcome);
        if c.rated.as_ref().is_some_and(|r| r.after.is_none()) {
            c.details.event = EVENT.into();
        }
        self.results.extend(result.map(|r| (c.id, r)));
        let update = c.home.take();
        if let Some(record) = self.enqueue(update)
            && let Some(c) = self.current.as_mut()
        {
            c.ending = Some(Ended { moves, outcome, player, record, rated: None });
        }
    }

    /// Queues an unfinished game that's about to go, if it's worth it.
    fn record_unfinished(&mut self) -> Option<u64> {
        let c = self.current.as_ref()?;
        let home = c.saved_at();
        let long = c.game.played() >= WORTH_SAVING || home.is_some();
        let moved = c.unsaved && !c.game.is_over() && long;
        // An over game that isn't saved yet is in the queue already.
        let noted = c.renoted && (home.is_some() || c.source.is_some());
        (moved || noted).then(|| self.enqueue(home))?
    }
}

/// The engines of a game: any can play, while the default one analyses and
/// advises. A coach that plays at 1100 would be no help.
pub struct Engines {
    pub plays: EngineConfig,
    pub helps: EngineConfig,
}

impl From<EngineConfig> for Engines {
    fn from(config: EngineConfig) -> Engines {
        Engines { plays: config.clone(), helps: config }
    }
}

/// The opponent's engine, and what it's set to.
struct Player {
    config: EngineConfig,
    elo: Option<u16>,
    opponent: Option<PlayOpponentDto>,
    game: u64,
    engine: Engine,
}

/// The engine of an infinite analysis, and the position it's on.
struct Watch {
    config: EngineConfig,
    analyzer: Analyzer,
    target: Arc<Mutex<Option<Target>>>,
}

pub struct Zone {
    state: Mutex<State>,
    player: Mutex<Option<Player>>,
    coach: Mutex<Option<Arc<Trainer>>>,
    watch: Mutex<Option<Watch>>,
    /// Held while a game is saved, so it isn't saved twice.
    saving: Mutex<()>,
    /// Held while calculations are scored, one after the other.
    scoring: Mutex<()>,
    hooks: Hooks,
    /// Itself, for its threads.
    me: Weak<Zone>,
}

/// The clock, which is random enough to vary the openings.
fn chance() -> u64 {
    u64::from(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_micros()))
}

/// Whether the engine can show enough lines for a style to choose from (PLAY-05).
fn shows_lines(config: &EngineConfig) -> bool {
    let lines = style::LINES.to_string();
    config.declared.iter().any(|o| o.name().eq_ignore_ascii_case("MultiPV") && o.validate(&lines).is_some())
}

fn no_game() -> AppError {
    AppError::invalid("there is no game to play on")
}

fn piece_name(role: Role) -> &'static str {
    match role {
        Role::Pawn => "pawn",
        Role::Knight => "knight",
        Role::Bishop => "bishop",
        Role::Rook => "rook",
        Role::Queen => "queen",
        Role::King => "king",
    }
}

fn piece(mv: Move) -> String {
    let from = mv.from().expect("standard chess moves have an origin");
    format!("{} on {from}", piece_name(mv.role()))
}

fn hint(pos: &Chess, mv: Move) -> PlayHintDto {
    PlayHintDto { uci: uci(mv), san: san(pos, mv), piece: piece(mv) }
}

fn pace(dto: &PlayPaceDto) -> AppResult<Pace> {
    Ok(match dto {
        PlayPaceDto::MoveTime { ms } => Pace::MoveTime((*ms).clamp(100, 3_600_000)),
        PlayPaceDto::Depth { depth } => Pace::Depth((*depth).clamp(1, 60)),
        PlayPaceDto::Clock { stages } => {
            let ok =
                |s: &PlayStageDto| s.time_ms <= 86_400_000 && s.inc_ms <= 3_600_000 && s.moves != Some(0);
            if stages.first().is_none_or(|s| s.time_ms < 1000) || !stages.iter().all(ok) {
                return Err(AppError::invalid("a clock needs between a second and a day"));
            }
            let stage = |s: &PlayStageDto| Stage { moves: s.moves, time_ms: s.time_ms, inc_ms: s.inc_ms };
            Pace::Clock(stages.iter().map(stage).collect())
        }
    })
}

fn pace_dto(pace: &Pace) -> PlayPaceDto {
    match pace {
        Pace::MoveTime(ms) => PlayPaceDto::MoveTime { ms: *ms },
        Pace::Depth(depth) => PlayPaceDto::Depth { depth: *depth },
        Pace::Clock(stages) => {
            let stage = |s: &Stage| PlayStageDto { moves: s.moves, time_ms: s.time_ms, inc_ms: s.inc_ms };
            PlayPaceDto::Clock { stages: stages.iter().map(stage).collect() }
        }
    }
}

/// The set-up position (None: the usual one) and moves of a start.
pub fn read_start(start: Option<&PlayStartDto>) -> AppResult<(Option<Chess>, Vec<Move>)> {
    let Some(start) = start else { return Ok((None, Vec::new())) };
    let setup = match &start.fen {
        Some(fen) => Some(
            position::from_fen(fen).map_err(|e| AppError::invalid(format!("can't play from there: {e}")))?,
        ),
        None => None,
    };
    let mut pos = setup.clone().unwrap_or_default();
    let mut moves = Vec::new();
    for text in &start.moves {
        let mv = parse_uci(&pos, text).ok_or_else(|| AppError::invalid(format!("{text} can't be played")))?;
        pos.play_unchecked(mv);
        moves.push(mv);
    }
    Ok((setup, moves))
}

fn how(ending: Ending) -> &'static str {
    match ending {
        Ending::Checkmate => "by checkmate",
        Ending::Stalemate => "by stalemate",
        Ending::InsufficientMaterial => "neither side can mate",
        Ending::FiftyMoves => "by the 50-move rule",
        Ending::Threefold => "by threefold repetition",
        Ending::Time => "on time",
        Ending::TimeWithoutMaterial => "out of time, but the other side can't mate",
        Ending::Resignation => "by resignation",
        Ending::Agreement => "by agreement",
    }
}

impl Current {
    fn dto(&self, seq: u64) -> PlayDto {
        let now = Instant::now();
        let g = &self.game;
        let start = &g.positions()[0];
        // What the engine thinks of a rated game is for after it.
        let evals = if self.is_rated() { &[] } else { self.evals.as_slice() };
        let eval = |ply| evals.iter().find(|e| e.0 == ply).map(|e| eval_dto(e.1));
        let steps = g.moves().iter().zip(g.positions().windows(2)).enumerate();
        let moves = steps.map(|(i, (m, around))| PlayMoveDto {
            uci: uci(m.mv),
            san: san(&around[0], m.mv),
            fen: position::to_fen(&around[1]),
            check: around[1].is_check(),
            eval: eval(i + 1),
            note: self.notes.get(&(i + 1)).cloned().unwrap_or_default(),
        });
        let result = |r: GameResult| match r {
            GameResult::Draw => "½-½".to_owned(),
            r => GameResult::as_str(r).to_owned(),
        };
        let headers = self.headers();
        let shown = g.outcome.map(|o| o.result).or(self.base.as_ref().map(|h| h.result));
        PlayDto {
            seq,
            game: self.id,
            start_fen: position::to_fen(start),
            white_first: start.turn() == Color::White,
            first_number: start.fullmoves().get(),
            moves: moves.collect(),
            player: color_name(g.player).into(),
            turn: color_name(g.turn()).into(),
            dests: if g.is_over() || self.is_rated() && !g.is_players_turn() {
                Default::default()
            } else {
                dests(g.position())
            },
            pace: pace_dto(&g.pace),
            clocks: PlayClocksDto {
                white_ms: g.time_left(Color::White, now),
                black_ms: g.time_left(Color::Black, now),
                thinking_ms: g.thinking_ms(now),
                running: g.is_running(),
                stopped: g.is_stopped(),
            },
            mode: self.mode,
            white: headers.white,
            black: headers.black,
            loaded: self.base.is_some(),
            result: shown.filter(|&r| r != GameResult::Unknown).map(result),
            intro: self.notes.get(&0).map(|n| n.text.clone()).unwrap_or_default(),
            medals: medal_dtos(self.medals),
            details: self.details.clone(),
            engine: self.config.name.clone(),
            helper: self.helper.name.clone(),
            elo: self.elo,
            opponent: self.opponent,
            coach: self.coach,
            checking: self.checking,
            calculations: self.calculations(),
            ask: self.ask.as_ref().map(|a| a.dto.clone()),
            outcome: g.outcome.map(|o| PlayOutcomeDto {
                result: result(o.result),
                how: how(o.ending).into(),
                won: o.winner().map(|w| w == g.player),
            }),
            rated: self.rated.as_ref().map(|r| PlayRatedDto {
                speed: r.speed.into(),
                rating: r.rating,
                provisional: ratings::is_provisional(r.games),
                after: r.after,
                recorded: r.recorded,
                error: r.error.clone(),
                can_cancel: self.can_cancel(),
            }),
            started: g.played() > 0,
            can_replay: g.can_replay(),
            saved_in: self
                .saved
                .as_ref()
                .filter(|_| g.is_over())
                .map(|h| h.path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            save_error: self.save_error.clone(),
            error: self.error.clone(),
        }
    }

    /// A rated game is going on.
    fn is_rated(&self) -> bool {
        self.rated.is_some() && !self.game.is_over()
    }

    /// Refuses what a rated game doesn't allow.
    fn check_casual(&self) -> AppResult<()> {
        if self.is_rated() {
            return Err(AppError::invalid("that isn't allowed in a rated game: finish it first"));
        }
        Ok(())
    }

    /// Whether a rated game can be left without a result: it has hardly
    /// begun, or its engine doesn't answer.
    fn can_cancel(&self) -> bool {
        let failed = self.rated.as_ref().is_some_and(|r| r.failed);
        self.is_rated() && (self.game.played() < COUNTS_FROM || failed)
    }

    /// What the rated game that just ended did to the rating: nothing if a
    /// clock ran out before both sides had moved.
    fn rate(&mut self, outcome: Outcome) -> Option<PlayRatedGameDto> {
        if self.game.played() < COUNTS_FROM {
            return None;
        }
        let r = self.rated.as_mut().filter(|r| r.after.is_none())?;
        let elo = self.elo?;
        let (score, points) = match outcome.winner() {
            None => (PlayScoreDto::Drawn, 0.5),
            Some(side) if side == self.game.player => (PlayScoreDto::Won, 1.0),
            Some(_) => (PlayScoreDto::Lost, 0.0),
        };
        let after = after_game(r.rating, r.games, elo, points);
        r.after = Some(after);
        Some(PlayRatedGameDto {
            date: self.date.clone(),
            speed: r.speed.into(),
            time: self.game.pace.pgn(),
            white: self.game.player == Color::White,
            opponent: self.config.name.clone(),
            elo,
            score,
            how: how(outcome.ending).into(),
            before: r.rating,
            after,
        })
    }

    /// The player gets the engine's side, and it theirs.
    fn take_over(&mut self) {
        self.game.player = !self.game.player;
        self.score = self.score.map(Score::flip);
    }

    /// Where this very game is saved, if it is.
    fn saved_at(&self) -> Option<GameHome> {
        if self.source.as_ref().is_some_and(|g| g.mainline_len() != self.game.moves().len()) {
            return None;
        }
        if self.game.is_over() { self.saved.clone() } else { self.home.clone() }
    }

    /// Plays a move, which ends what was written about others there.
    fn play(&mut self, mv: Move, now: Instant) {
        let ply = self.game.moves().len() + 1;
        self.notes.split_off(&ply);
        self.evals.retain(|e| e.0 < ply);
        self.drop_calculations(ply);
        // No longer the game that was loaded.
        if self.source.take().is_some() {
            (self.home, self.saved) = (None, None);
        }
        self.game.play(mv, now);
    }

    /// The game as it's saved and copied.
    fn record(&self) -> Game {
        let plies = self.game.moves().len();
        let mut game = match &self.source {
            Some(g) if g.mainline_len() == plies => g.clone(),
            _ => self.game.to_game(self.headers()),
        };
        game.headers.event.clone_from(&self.details.event);
        game.headers.site.clone_from(&self.details.site);
        game.headers.round.clone_from(&self.details.round);
        game.headers.extra.retain(|(name, _)| name != MEDALS_TAG);
        if self.medals != Medals::default() {
            game.headers.set(MEDALS_TAG, &self.medals.to_tag());
        }
        let mut at = NodeId::ROOT;
        let mut main = vec![at];
        for ply in 0..=plies {
            let note = self.notes.get(&ply).cloned().unwrap_or_default();
            let node = game.node_mut(at);
            node.comment_after = note.text;
            node.nags = note.nags.into_iter().map(Nag).collect();
            match node.children.first() {
                Some(&next) => at = next,
                None => break,
            }
            main.push(at);
        }
        let on_main: HashSet<NodeId> = main.iter().copied().collect();
        for calc in &self.calcs {
            if let Some(&node) = main.get(calc.ply) {
                calc.write(&mut game, node, &on_main);
            }
        }
        game
    }

    fn headers(&self) -> Headers {
        if let Some(base) = &self.base {
            return base.clone();
        }
        let engine = match self.opponent {
            Some(o) => format!("{} ({})", Style::from(o).name(), self.config.name),
            None => self.config.name.clone(),
        };
        let me = self.name.clone();
        let elo = self.elo;
        let my_elo = self.rated.as_ref().map(|r| r.rating);
        let base = Headers {
            event: self.details.event.clone(),
            site: self.details.site.clone(),
            round: self.details.round.clone(),
            date: self.date.clone(),
            ..Headers::default()
        };
        if self.game.player == Color::White {
            Headers { white: me, black: engine, white_elo: my_elo, black_elo: elo, ..base }
        } else {
            Headers { white: engine, black: me, white_elo: elo, black_elo: my_elo, ..base }
        }
    }

    /// Whether the game may still be changed: it's not over, and the coach
    /// isn't waiting for an answer.
    fn check_open(&self) -> AppResult<()> {
        if self.game.is_over() {
            return Err(AppError::invalid("the game is over"));
        }
        if self.ask.is_some() || self.checking {
            return Err(AppError::invalid("answer the coach first"));
        }
        Ok(())
    }

    /// The same, and the engine plays.
    fn check_playing(&self) -> AppResult<()> {
        self.check_open()?;
        if self.mode != PlayModeDto::Play {
            return Err(AppError::invalid("the engine isn't playing"));
        }
        Ok(())
    }

    /// After moves were taken back or replayed.
    fn moves_changed(&mut self) {
        let n = self.game.moves().len();
        self.evals.retain(|e| e.0 <= n);
        self.score = None;
        self.stop_calculating_if_gone();
    }
}

impl Zone {
    pub fn new(hooks: Hooks) -> Arc<Zone> {
        Arc::new_cyclic(|me| Zone {
            state: Mutex::default(),
            player: Mutex::default(),
            coach: Mutex::default(),
            watch: Mutex::default(),
            saving: Mutex::default(),
            scoring: Mutex::default(),
            hooks,
            me: me.clone(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("play state lock")
    }

    fn me(&self) -> Arc<Zone> {
        self.me.upgrade().expect("a method runs on a living zone")
    }

    /// Changes the game: stops the search that's running, runs `f`, then has
    /// the engine think if it's its turn, and saves the game if it's over.
    fn change(&self, f: impl FnOnce(&mut Current, Instant) -> AppResult<()>) -> AppResult<PlayDto> {
        let mut state = self.lock();
        let current = state.current.as_mut().ok_or_else(no_game)?;
        f(current, Instant::now())?;
        state.change += 1;
        Ok(self.follow_up(state))
    }

    /// What comes after a change: a new view, the engine's move or the save.
    fn follow_up(&self, mut state: MutexGuard<'_, State>) -> PlayDto {
        state.seq += 1;
        state.record_end();
        let (seq, change) = (state.seq, state.change);
        let queued = !state.queue.is_empty();
        let current = state.current.as_mut().expect("a changed game is there");
        let waits = current.ask.is_some()
            || current.checking
            || current.game.is_stopped()
            || current.mode != PlayModeDto::Play;
        let (over, thinks) = (current.game.is_over(), current.game.is_engines_turn() && !waits);
        if thinks {
            current.error = None;
        }
        let score = over && current.want_scores();
        let dto = current.dto(seq);
        drop(state);
        if score {
            self.score_soon();
        }
        if over && queued {
            self.save_soon();
        } else if thinks {
            self.think(change, false);
        }
        dto
    }

    /// The game as it stands, if there is one.
    pub fn view(&self) -> Option<PlayDto> {
        let mut state = self.lock();
        state.seq += 1;
        let seq = state.seq;
        state.current.as_ref().map(|c| c.dto(seq))
    }

    fn tell(&self) {
        if let Some(dto) = self.view() {
            (self.hooks.changed)(dto);
        }
    }

    /// Whether the engine is at work: a batch analysis waits meanwhile.
    pub fn is_playing(&self) -> bool {
        self.lock().current.as_ref().is_some_and(|c| {
            c.mode == PlayModeDto::Analysis
                || !c.game.is_over() && c.game.played() > 0 && !c.game.is_stopped() && c.error.is_none()
        })
    }

    // ---- starting and leaving ------------------------------------------------

    /// Starts a new game; the one before is saved if it's worth it.
    pub fn start(&self, engines: impl Into<Engines>, setup: &PlaySetupDto) -> AppResult<PlayDto> {
        let (from, moves) = read_start(setup.start.as_ref())?;
        let player = if setup.white { Color::White } else { Color::Black };
        let mut game = PlayGame::new(from, &moves, player, pace(&setup.pace)?);
        if game.is_over() {
            return Err(AppError::invalid("the game is already over in that position"));
        }
        if setup.rated {
            return self.start_rated(engines.into(), setup, game);
        }
        if game.has_clocks() {
            game.give_bonus(setup.bonus_ms.min(86_400_000));
        }
        self.put(engines.into(), setup, game, |_| {})
    }

    /// Starts a game that counts for the player's rating (PLAY-06).
    fn start_rated(&self, engines: Engines, setup: &PlaySetupDto, game: PlayGame) -> AppResult<PlayDto> {
        if !game.moves().is_empty() || game.positions()[0] != Chess::default() {
            return Err(AppError::invalid("a rated game starts from the usual position"));
        }
        // It would play stronger or weaker than the rating it's held to.
        if setup.opponent.is_some() {
            return Err(AppError::invalid(
                "a rated game is against the engine itself, without a playing style",
            ));
        }
        let speed = Speed::of(&game.pace);
        let speed = speed.ok_or_else(|| AppError::invalid("a rated game needs clocks"))?;
        let held = setup.elo.zip(elo_range(&engines.plays.declared));
        let (elo, (min, max)) =
            held.ok_or_else(|| AppError::invalid("a rated game needs an opponent with a rating"))?;
        // What it really plays at.
        let elo = i64::from(elo).clamp(min, max).clamp(0, 4000) as u16;
        let (rating, games) = ratings::current(&self.rated_games()?, speed);
        self.put(engines, setup, game, |c| {
            c.elo = Some(elo);
            c.coach = false;
            c.details.event = RATED_EVENT.into();
            c.rated = Some(Rated {
                speed,
                rating,
                games,
                after: None,
                recorded: false,
                error: None,
                failed: false,
                refused: None,
            });
        })
    }

    /// The rated games so far, with any that's still to be saved (blocking).
    pub fn rated_games(&self) -> AppResult<Vec<PlayRatedGameDto>> {
        let _saving = self.saving.lock().expect("saving lock");
        match self.save_ratings() {
            Some(why) => Err(AppError::new(ErrorCode::Io, why)),
            None => (self.hooks.ratings)(),
        }
    }

    /// Leaves a rated game without a result, while that's allowed (blocking).
    pub fn cancel(&self) -> AppResult<()> {
        {
            let mut state = self.lock();
            let c = state.current.as_ref().ok_or_else(no_game)?;
            if !c.can_cancel() {
                return Err(AppError::invalid("the game counts by now: play on or resign"));
            }
            state.change += 1;
            state.record_unfinished();
            state.current = None;
        }
        self.save_queue();
        Ok(())
    }

    /// Refuses what would help, or leave, a rated game that's going on.
    pub fn check_casual(&self) -> AppResult<()> {
        self.lock().current.as_ref().map_or(Ok(()), Current::check_casual)
    }

    /// Puts a game on the board to look at, with the engine off: `source`,
    /// from `home` if it's saved. It can be played on.
    pub fn load(
        &self,
        engines: impl Into<Engines>,
        setup: &PlaySetupDto,
        source: Game,
        medals: Medals,
        home: Option<GameHome>,
    ) -> AppResult<PlayDto> {
        let line = source.path(source.line_end(NodeId::ROOT));
        let moves: Vec<Move> = line.iter().map(|&n| source.node(n).mv.expect("a move")).collect();
        let mut notes = BTreeMap::new();
        for (ply, &id) in std::iter::once(&NodeId::ROOT).chain(&line).enumerate() {
            let node = source.node(id);
            if !node.comment_after.is_empty() || !node.nags.is_empty() {
                let nags = node.nags.iter().map(|n| n.0).collect();
                notes.insert(ply, PlayNoteDto { text: node.comment_after.clone(), nags });
            }
        }
        let player = if setup.white { Color::White } else { Color::Black };
        let mut game = PlayGame::new(source.setup.clone(), &moves, player, pace(&setup.pace)?);
        game.stop_clocks(true, Instant::now());
        self.put(engines.into(), setup, game, |c| {
            c.mode = PlayModeDto::Off;
            let h = &source.headers;
            c.details =
                PlayDetailsDto { event: h.event.clone(), site: h.site.clone(), round: h.round.clone() };
            c.base = Some(h.clone());
            (c.notes, c.medals) = (notes, medals);
            (c.saved, c.home) = (home.clone(), home);
            c.source = Some(source);
        })
    }

    /// Makes `game` the current one, `with` what else is known of it.
    fn put(
        &self,
        Engines { plays: config, helps: helper }: Engines,
        setup: &PlaySetupDto,
        game: PlayGame,
        with: impl FnOnce(&mut Current),
    ) -> AppResult<PlayDto> {
        let mut state = self.lock();
        if state.current.as_ref().is_some_and(|c| c.is_rated() && !c.can_cancel()) {
            return Err(AppError::invalid("finish your rated game first, or resign it"));
        }
        state.record_unfinished();
        let queued = !state.queue.is_empty();
        state.games += 1;
        state.change += 1;
        let id = state.games;
        let name = setup.name.trim();
        let mut current = Current {
            id,
            game,
            elo: setup.elo.filter(|_| !strength_options(&config.declared, None).is_empty()),
            opponent: setup.opponent.filter(|_| shows_lines(&config)),
            config,
            helper,
            rated: None,
            fast: setup.fast,
            coach: setup.coach,
            mode: PlayModeDto::Play,
            details: PlayDetailsDto {
                event: EVENT.into(),
                site: "Chess Database".into(),
                round: String::new(),
            },
            notes: BTreeMap::new(),
            medals: Medals::default(),
            renoted: false,
            base: None,
            source: None,
            home: None,
            handed_over: false,
            checking: false,
            ask: None,
            calcs: Vec::new(),
            calculated: 0,
            calculating: None,
            hurry: false,
            score: None,
            evals: Vec::new(),
            name: if name.is_empty() { "You".into() } else { name.into() },
            date: setup.date.clone(),
            unsaved: false,
            ending: None,
            saved: None,
            save_error: None,
            error: None,
        };
        with(&mut current);
        state.current = Some(current);
        let dto = self.follow_up(state);
        self.end_analysis();
        self.watch_clocks(id);
        if queued {
            self.save_soon();
        }
        Ok(dto)
    }

    /// The window closes: an unfinished game is saved and the engines quit
    /// (blocking). A rated one that counts is resigned. If a game or a rating
    /// can't be saved, says so; the game is back then, with its clocks stopped.
    pub fn close(&self) -> AppResult<()> {
        // Nothing happens to the game while it's saved.
        let (left, record) = {
            let mut state = self.lock();
            state.change += 1;
            if let Some(c) = state.current.as_mut().filter(|c| c.is_rated() && !c.can_cancel()) {
                c.game.resign(Instant::now());
                c.unsaved = true;
                state.record_end();
            }
            let record = state.record_unfinished();
            (state.current.take(), record)
        };
        // Before the engines stop: one that hangs takes seconds, and the
        // window doesn't wait that long.
        let tried = self.save_queue();
        let player = self.player.lock().expect("player lock").take();
        let coach = self.coach.lock().expect("coach lock").take();
        drop((player, coach));
        self.end_analysis();
        let why = match (&tried.game, &tried.rating) {
            (None, None) => return Ok(()),
            (Some(why), _) => format!("The game couldn’t be saved to Played games: {why}"),
            (None, Some(why)) => format!("The result of your rated game couldn’t be saved: {why}"),
        };
        if let Some(mut c) = left {
            let mut state = self.lock();
            let waits = state.results.iter().any(|(id, _)| *id == c.id);
            if let Some(r) = c.rated.as_mut().filter(|r| r.after.is_some()) {
                r.recorded = !waits;
                r.error = tried.rating.filter(|_| waits);
            }
            // Only the rating may have failed: the next save replaces this one.
            let home = |record| tried.homes.iter().find(|(r, _)| Some(*r) == record).map(|(_, h)| h.clone());
            if !c.game.is_over() {
                c.home = home(record).or(c.home);
            } else if let Some(home) = home(c.ending.as_ref().map(|e| e.record)) {
                c.saved = Some(home);
            }
            // Not if another window started one meanwhile.
            if state.current.is_none() {
                // It may go on, so this isn't its last state.
                if let Some(at) = state.queue.iter().position(|u| Some(u.record) == record) {
                    state.queue.remove(at);
                    c.unsaved |= !c.game.is_over();
                    c.renoted = true;
                }
                if !c.game.is_over() {
                    c.game.stop_clocks(true, Instant::now());
                }
                (c.checking, c.hurry) = (false, false);
                let id = c.id;
                state.change += 1;
                state.current = Some(c);
                drop(state);
                self.watch_clocks(id);
                // Scoring stopped when the game was gone.
                self.score_soon();
                self.tell();
            }
        }
        Err(AppError::new(ErrorCode::Io, why))
    }

    /// Ends the game when a clock runs out, while game `id` is the one.
    fn watch_clocks(&self, id: u64) {
        let zone = self.me.clone();
        std::thread::spawn(move || {
            loop {
                let Some(me) = zone.upgrade() else { return };
                let mut state = me.lock();
                let Some(c) = state.current.as_mut().filter(|c| c.id == id) else { return };
                if !c.game.has_clocks() {
                    return;
                }
                let now = Instant::now();
                let mut nap = 250;
                if c.game.check_flag(now) {
                    c.unsaved = true;
                    state.change += 1;
                    let dto = me.follow_up(state);
                    (me.hooks.changed)(dto);
                } else {
                    if c.game.is_running() {
                        nap = c.game.time_left(c.game.turn(), now).clamp(5, nap);
                    }
                    drop(state);
                }
                drop(me);
                std::thread::sleep(Duration::from_millis(nap));
            }
        });
    }

    // ---- moves ---------------------------------------------------------------

    /// The player moves a piece, either side's: one of the engine's takes
    /// over its side (PLAY-14). With the coach on, a mistake isn't played
    /// but asked about (blocking: it takes the coach a moment).
    pub fn play(&self, from: Square, to: Square, promotion: Option<Role>) -> AppResult<PlayAnswerDto> {
        let (mv, player, pos, search, change) = {
            let mut state = self.lock();
            let c = state.current.as_mut().ok_or_else(no_game)?;
            c.check_open()?;
            let pos = c.game.position().clone();
            if promotion.is_none() && position::is_promotion(&pos, from, to) {
                return Ok(PlayAnswerDto::NeedsPromotion);
            }
            let Some(mv) = find_move(&pos, from, to, promotion) else { return Ok(PlayAnswerDto::Illegal) };
            let (now, player) = (Instant::now(), c.game.player);
            if c.is_rated() && player != pos.turn() {
                return Ok(PlayAnswerDto::Illegal);
            }
            // It may have run out while the move was on its way.
            if c.mode != PlayModeDto::Play {
                // Nobody answers, and the clocks stand.
                c.play(mv, now);
            } else if !c.game.check_flag(now) {
                // A move lets stopped clocks go again.
                c.game.stop_clocks(false, now);
                if player != pos.turn() {
                    c.take_over();
                }
                c.hurry = false;
                c.error = None;
                if !c.coach {
                    c.play(mv, now);
                } else {
                    c.game.hold(now);
                    c.checking = true;
                }
            }
            c.unsaved = true;
            let (search, checking) = (c.game.search_position(), c.checking);
            state.change += 1;
            if !checking {
                return Ok(PlayAnswerDto::Played { state: Box::new(self.follow_up(state)) });
            }
            (mv, player, pos, search, state.change)
        };
        // The clocks stand and the commands wait.
        self.tell();
        let ask = self.look_at(&pos, mv, &search);
        let mut state = self.lock();
        // A new game meanwhile.
        if state.change != change {
            let seq = state.seq + 1;
            state.seq = seq;
            let dto = state.current.as_ref().ok_or_else(no_game)?.dto(seq);
            return Ok(PlayAnswerDto::Played { state: Box::new(dto) });
        }
        let c = state.current.as_mut().ok_or_else(no_game)?;
        c.checking = false;
        match ask {
            Some(dto) => c.ask = Some(Ask { mv, player, dto }),
            None => c.play(mv, Instant::now()),
        }
        state.change += 1;
        Ok(PlayAnswerDto::Played { state: Box::new(self.follow_up(state)) })
    }

    /// The answer to the coach: play the move anyway, or take it back.
    pub fn answer(&self, keep: bool) -> AppResult<PlayDto> {
        self.change(|c, now| {
            let ask = c.ask.take().ok_or_else(|| AppError::invalid("the coach asked nothing"))?;
            if keep {
                c.play(ask.mv, now);
            } else {
                if c.game.player != ask.player {
                    c.take_over();
                }
                c.game.go_on(now);
            }
            Ok(())
        })
    }

    pub fn take_back(&self) -> AppResult<PlayDto> {
        self.change(|c, now| {
            if c.ask.is_some() || c.checking {
                c.check_open()?;
            }
            // A finished game stays saved as it was; what's played from
            // here on is another.
            c.check_casual()?;
            let finished = c.game.is_over();
            let one = c.mode != PlayModeDto::Play;
            if (if one { c.game.take_back_one(now) } else { c.game.take_back(now) }) && finished {
                c.unsaved = false;
                // Its result stands; what's played on from here doesn't count.
                if let Some(rated) = c.rated.take() {
                    let event = c.details.event.clone();
                    if c.details.event == RATED_EVENT {
                        c.details.event = EVENT.into();
                    }
                    if let Some(e) = c.ending.as_mut() {
                        e.rated = Some((rated, event));
                    }
                }
                if c.source.is_none() {
                    c.home = None;
                }
            }
            (c.hurry, c.error) = (false, None);
            c.moves_changed();
            Ok(())
        })
    }

    pub fn replay(&self) -> AppResult<PlayDto> {
        self.change(|c, now| {
            c.check_open()?;
            let one = c.mode != PlayModeDto::Play;
            c.unsaved |= if one { c.game.replay_one(now) } else { c.game.replay(now) };
            c.moves_changed();
            Ok(())
        })
    }

    pub fn resign(&self) -> AppResult<PlayDto> {
        self.change(|c, now| {
            c.check_playing()?;
            if c.is_rated() && c.game.played() < COUNTS_FROM {
                return Err(AppError::invalid("the game doesn't count yet: cancel it instead"));
            }
            c.game.resign(now);
            c.unsaved = true;
            Ok(())
        })
    }

    pub fn stop_clocks(&self, stop: bool) -> AppResult<PlayDto> {
        self.change(|c, now| {
            c.check_playing()?;
            c.check_casual()?;
            c.game.stop_clocks(stop, now);
            Ok(())
        })
    }

    /// Has the engine play, not answer, or analyse without end. Going back
    /// from an analysis, the player has the side to move.
    pub fn set_mode(&self, mode: PlayModeDto) -> AppResult<PlayDto> {
        let dto = self.change(|c, now| {
            if c.ask.is_some() || c.checking {
                c.check_open()?;
            }
            c.check_casual()?;
            let before = std::mem::replace(&mut c.mode, mode);
            (c.hurry, c.error) = (false, None);
            if !c.game.is_over() {
                // From here on it's the player's game, not the one loaded.
                if mode == PlayModeDto::Play && c.base.take().is_some() {
                    c.source = None;
                    (c.home, c.saved) = (None, None);
                    c.game.player = c.game.turn();
                }
                if mode == PlayModeDto::Play && before == PlayModeDto::Analysis {
                    c.game.player = c.game.turn();
                    c.score = None;
                }
                c.game.stop_clocks(mode != PlayModeDto::Play, now);
            }
            Ok(())
        })?;
        if mode != PlayModeDto::Analysis {
            self.end_analysis();
        }
        Ok(dto)
    }

    /// Analyses the position after `ply` moves (None: the last) until
    /// another is asked for or the mode changes (blocking).
    pub fn analyse(&self, ply: Option<usize>) -> AppResult<()> {
        let mut slot = self.watch.lock().expect("watch lock");
        let (config, pos, at) = {
            let state = self.lock();
            let c = state.current.as_ref().ok_or_else(no_game)?;
            // It ended while this was on its way.
            if c.mode != PlayModeDto::Analysis {
                return Ok(());
            }
            let ply = ply.unwrap_or(usize::MAX).min(c.game.moves().len());
            (c.helper.clone(), c.game.positions()[ply].clone(), c.game.search_position_at(ply))
        };
        if slot.as_ref().is_some_and(|w| w.config != config || !w.analyzer.is_alive()) {
            *slot = None;
        }
        if slot.is_none() {
            let target: Arc<Mutex<Option<Target>>> = Arc::default();
            let (shared, lines) = (target.clone(), self.hooks.lines.clone());
            let options: Vec<_> = usable_options(&config)
                .into_iter()
                .filter(|(name, _)| !name.eq_ignore_ascii_case("MultiPV"))
                .collect();
            // While it loads, this holds the lock that ending it waits for.
            let unwanted = || {
                let state = self.lock();
                state.current.as_ref().is_none_or(|c| c.mode != PlayModeDto::Analysis || c.helper != config)
            };
            let started =
                Analyzer::start_unless(&config.path, &options, &unwanted, move |event| match event {
                    AnalyzerEvent::Update(update) => {
                        let target = shared.lock().expect("watch target lock").clone();
                        if let Some(t) = target.filter(|t| t.request == update.request) {
                            lines(analysis_dto(&t, &update));
                        }
                    }
                    AnalyzerEvent::Failed(message) => {
                        lines(AnalysisDto { error: Some(message), ..AnalysisDto::default() });
                    }
                });
            let analyzer = match started {
                Err(EngineError::Cancelled) => return Ok(()),
                started => started?,
            };
            *slot = Some(Watch { config, analyzer, target });
        }
        let watch = slot.as_mut().expect("just started");
        let mut target = watch.target.lock().expect("watch target lock");
        if pos.is_game_over() {
            *target = None;
            watch.analyzer.stop();
            return Ok(());
        }
        let request = AnalysisRequest { position: at, multipv: ANALYSIS_LINES, limits: Limits::default() };
        let request = watch.analyzer.analyze(request);
        *target = Some(Target { request, session: 0, fen: position::to_fen(&pos), pos });
        Ok(())
    }

    fn end_analysis(&self) {
        let watch = self.watch.lock().expect("watch lock").take();
        // Waits for its engine to quit.
        drop(watch);
    }

    /// Changes what's written with the game, and saves it if it's saved.
    fn annotate(&self, f: impl FnOnce(&mut Current) -> AppResult<()>) -> AppResult<PlayDto> {
        let mut state = self.lock();
        state.seq += 1;
        let seq = state.seq;
        let c = state.current.as_mut().ok_or_else(no_game)?;
        if c.handed_over {
            return Err(AppError::invalid("the game is open in the database app: change it there"));
        }
        f(c)?;
        c.renoted = true;
        let saves = c.saved_at().is_some();
        let dto = c.dto(seq);
        drop(state);
        if saves {
            self.save_soon();
        }
        Ok(dto)
    }

    /// Changes the event, site and round.
    pub fn set_details(&self, details: PlayDetailsDto) -> AppResult<PlayDto> {
        self.annotate(|c| {
            if let Some(base) = &mut c.base {
                base.event.clone_from(&details.event);
                base.site.clone_from(&details.site);
                base.round.clone_from(&details.round);
            }
            c.details = details;
            Ok(())
        })
    }

    /// Writes about the move at `ply`; 0: before the first.
    pub fn set_note(&self, ply: usize, note: PlayNoteDto) -> AppResult<PlayDto> {
        self.annotate(|c| {
            if ply > c.game.moves().len() {
                return Err(AppError::invalid("that move isn't in the game any more"));
            }
            let text = note.text.trim().to_owned();
            if text.is_empty() && note.nags.is_empty() {
                c.notes.remove(&ply);
            } else {
                c.notes.insert(ply, PlayNoteDto { text, ..note });
            }
            Ok(())
        })
    }

    pub fn set_medals(&self, medals: Medals) -> AppResult<PlayDto> {
        self.annotate(|c| {
            c.medals = medals;
            Ok(())
        })
    }

    /// The game so far, to copy.
    pub fn game(&self) -> AppResult<Game> {
        self.lock().current.as_ref().map(Current::record).ok_or_else(no_game)
    }

    /// The book the engine plays from, from its next move on.
    pub fn set_book(&self, book: Option<PlayBook>) {
        self.lock().book = book;
    }

    pub fn set_coach(&self, on: bool) -> AppResult<PlayDto> {
        let mut state = self.lock();
        state.seq += 1;
        let seq = state.seq;
        let c = state.current.as_mut().ok_or_else(no_game)?;
        c.check_casual()?;
        c.coach = on;
        Ok(c.dto(seq))
    }

    /// Offers the engine a draw; whether it agreed. It does in a long game
    /// in which it isn't better. In a rated game only on the player's turn,
    /// as its score doesn't know of their last move before it answers.
    pub fn offer_draw(&self) -> AppResult<(bool, PlayDto)> {
        let mut agreed = false;
        let mut state = self.lock();
        let c = state.current.as_mut().ok_or_else(no_game)?;
        c.check_playing()?;
        let plies = c.game.moves().len();
        let long = c.game.position().fullmoves().get() >= DRAW_FROM_MOVE;
        if c.is_rated() && !c.game.is_players_turn() {
            return Err(AppError::invalid("offer a draw when it's your turn"));
        }
        if let Some(r) = c.rated.as_mut() {
            if r.refused.is_some_and(|at| plies < at + NEXT_OFFER) {
                return Err(AppError::invalid("your opponent just declined a draw: offer it again later"));
            }
            r.refused = long.then_some(plies);
        }
        let level = c.score.is_some_and(|s| s.sort_key() <= Score::Cp(NOT_BETTER_CP).sort_key());
        if level && long {
            c.game.agree_draw(Instant::now());
            c.unsaved = true;
            agreed = true;
            state.change += 1;
            return Ok((agreed, self.follow_up(state)));
        }
        state.seq += 1;
        let seq = state.seq;
        Ok((agreed, state.current.as_ref().expect("just there").dto(seq)))
    }

    /// Move now (PLAY-14): on the engine's turn it moves at once. On the
    /// player's it plays their move, and they take the other side.
    pub fn move_now(&self) -> AppResult<PlayDto> {
        let mut state = self.lock();
        let c = state.current.as_mut().ok_or_else(no_game)?;
        c.check_playing()?;
        // In a rated game only to go on after the engine failed.
        if c.error.is_none() && !c.game.is_stopped() || c.game.is_players_turn() {
            c.check_casual()?;
        }
        if c.game.is_stopped() {
            c.game.stop_clocks(false, Instant::now());
        }
        c.error = None;
        c.hurry = !c.is_rated();
        // Given to the engine's thread, so that a move taken back later
        // still has the player on their side.
        let swap = c.game.is_players_turn();
        state.change += 1;
        state.seq += 1;
        let (seq, change) = (state.seq, state.change);
        let dto = state.current.as_ref().expect("just there").dto(seq);
        drop(state);
        self.think(change, swap);
        Ok(dto)
    }

    // ---- the opponent ----------------------------------------------------------

    /// Has the engine play its move, on a thread of its own, unless the game
    /// changes again. `for_player`: it's the player's move,
    /// and they get the other side.
    fn think(&self, change: u64, for_player: bool) {
        let me = self.me();
        std::thread::spawn(move || {
            let error = match me.engine_move(change) {
                Ok(None) => return,
                Ok(Some((mv, score))) => return me.engine_moved(change, mv, score, for_player),
                Err(e) => e,
            };
            log::warn!("the opponent's engine failed: {error}");
            {
                let mut state = me.lock();
                if state.change != change {
                    return;
                }
                let Some(c) = state.current.as_mut() else { return };
                // Its fault, so nobody's time.
                c.game.hold(Instant::now());
                c.hurry = false;
                c.error = Some(error.to_string());
                if let Some(r) = c.rated.as_mut() {
                    r.failed = true;
                }
            }
            me.tell();
        });
    }

    /// Searches the position; None if the game changed meanwhile.
    fn engine_move(&self, change: u64) -> Result<Option<(Move, Option<Score>)>, EngineError> {
        // Loading isn't thinking: the clock stands until the engine is ready,
        // also while another that loads is in the way.
        {
            let mut state = self.lock();
            if state.change == change
                && let Some(c) = state.current.as_mut()
            {
                c.game.hold(Instant::now());
            }
        }
        let free = self.player.try_lock().ok();
        let waits = free.is_none();
        if waits {
            // The window's clock stands too.
            self.tell();
        }
        let mut slot = free.unwrap_or_else(|| self.player.lock().expect("player lock"));
        let found = self.search_move(&mut slot, change, waits);
        if found.is_err() {
            // The next search starts another.
            *slot = None;
        }
        found
    }

    /// `told`: the window was told that the clock stands.
    fn search_move(
        &self,
        slot: &mut Option<Player>,
        change: u64,
        mut told: bool,
    ) -> Result<Option<(Move, Option<Score>)>, EngineError> {
        let (config, elo, opponent, game) = {
            let state = self.lock();
            let Some(c) = state.current.as_ref().filter(|_| state.change == change) else { return Ok(None) };
            (c.config.clone(), c.elo, c.opponent, c.id)
        };
        if slot.as_ref().is_some_and(|p| p.config != config || p.elo != elo || p.opponent != opponent) {
            *slot = None;
        }
        let asked = Instant::now();
        // It goes on loading if the game only changed: the next search needs it.
        let unwanted = || {
            let state = self.lock();
            let same = |c: &Current| c.config == config && c.elo == elo && c.opponent == opponent;
            !state.current.as_ref().is_some_and(same)
        };
        if slot.is_none() {
            self.tell();
            told = true;
            let mut engine = Engine::start_unless(&config.path, &unwanted)?;
            for (name, value) in usable_options(&config) {
                // One line is all it plays, unless a style chooses.
                if !name.eq_ignore_ascii_case("MultiPV") {
                    engine.set_option(&name, &value)?;
                }
            }
            for (name, value) in strength_options(&config.declared, elo) {
                engine.set_option(&name, &value)?;
            }
            if opponent.is_some() {
                engine.set_option("MultiPV", &style::lines(elo.is_some()).to_string())?;
            }
            *slot = Some(Player { config: config.clone(), elo, opponent, game: 0, engine });
        }
        let player = slot.as_mut().expect("just started");
        if player.game != game {
            player.engine.new_game_unless(&unwanted)?;
            player.game = game;
        }

        let started = Instant::now();
        let (pos, search, limits, answer_after, secret) = {
            let mut state = self.lock();
            if state.change != change {
                return Ok(None);
            }
            let Some(c) = state.current.as_mut() else { return Ok(None) };
            c.game.go_on(started);
            let g = &c.game;
            let mut limits = if c.hurry {
                Limits::movetime(HURRIED.as_millis() as u64)
            } else if elo.is_some() {
                g.limits_held_back(started)
            } else {
                g.limits(started)
            };
            if c.fast && !c.hurry {
                limits.movetime_ms = limits.movetime_ms.map(|ms| (ms / FAST).max(1));
            }
            let short = g.has_clocks() && g.time_left(g.turn(), started) < SHORT_OF_TIME_MS;
            let after = if short { Duration::ZERO } else { ANSWER_AFTER };
            (g.position().clone(), g.search_position(), limits, after, c.is_rated())
        };
        // It goes again, however short it stood.
        if told || started.duration_since(asked) > TELL_EVERY {
            self.tell();
        }
        let gone = || self.lock().change != change;
        let book = self.lock().book.clone();
        // A style's own openings come before the book.
        let style = opponent.map(Style::from);
        let own = style.and_then(|s| s.opening(&pos, chance()));
        if let Some(mv) = own.or_else(|| book.and_then(|b| b.pick(&pos))) {
            while !gone() && started.elapsed() < answer_after {
                std::thread::sleep(Duration::from_millis(20));
            }
            return Ok((!gone()).then_some((mv, None)));
        }
        let mut score = None;
        let target = Target { request: 0, session: 0, fen: position::to_fen(&pos), pos: pos.clone() };
        let mut thoughts = AnalysisUpdate::default();
        let mut shown: Option<Instant> = None;
        let on_info = &mut |i: &Info| {
            // The others are for the style to choose from.
            if i.multipv.is_some_and(|n| n > 1) {
                return;
            }
            score = i.score.or(score);
            thoughts.nodes = i.nodes.unwrap_or(thoughts.nodes);
            thoughts.nps = i.nps.unwrap_or(thoughts.nps);
            if i.score.is_none() || i.pv.is_empty() {
                return;
            }
            thoughts.depth = i.depth.unwrap_or(thoughts.depth);
            thoughts.lines = vec![i.clone()];
            if !secret && shown.is_none_or(|t| t.elapsed() > TELL_EVERY) && !gone() {
                shown = Some(Instant::now());
                (self.hooks.lines)(analysis_dto(&target, &thoughts));
            }
        };
        let result = player.engine.search(&search, &limits, on_info, &gone)?;
        let mut best = result.best.as_deref().and_then(|m| parse_uci(&pos, m));
        if let (Some(style), Some(pick)) = (style, best) {
            let first = |l: &Info| parse_uci(&pos, l.pv.first()?);
            let mv = style.choose(&pos, pick, &Style::scored(&pos, &result.lines));
            best = Some(mv);
            // What it thinks is about the move it plays.
            if let Some(line) = result.lines.iter().find(|l| first(l) == Some(mv)) {
                score = line.score.or(score);
                thoughts.lines = vec![Info { multipv: Some(1), ..line.clone() }];
            }
        }
        if !secret && !gone() && !thoughts.lines.is_empty() {
            thoughts.finished = true;
            (self.hooks.lines)(analysis_dto(&target, &thoughts));
        }
        while !gone() && started.elapsed() < answer_after {
            std::thread::sleep(Duration::from_millis(20));
        }
        if gone() {
            return Ok(None);
        }
        let mv = best.ok_or_else(|| {
            EngineError::Exited(format!("gave no legal move: {}", result.best.unwrap_or_default()))
        })?;
        Ok(Some((mv, score)))
    }

    fn engine_moved(&self, change: u64, mv: Move, score: Option<Score>, for_player: bool) {
        let dto = {
            let mut state = self.lock();
            if state.change != change {
                return;
            }
            let Some(c) = state.current.as_mut() else { return };
            let now = Instant::now();
            if !c.game.check_flag(now) {
                let white = c.game.turn() == Color::White;
                c.play(mv, now);
                if let Some(r) = c.rated.as_mut() {
                    r.failed = false;
                }
                c.evals.extend(score.map(|s| (c.game.moves().len(), s.for_white(white))));
                // Of the side the engine has from now on.
                c.score = if for_player { score.map(Score::flip) } else { score };
                if for_player && !c.game.is_over() {
                    c.game.swap_sides();
                }
            }
            c.hurry = false;
            c.unsaved = true;
            state.change += 1;
            self.follow_up(state)
        };
        (self.hooks.changed)(dto);
    }

    // ---- the coach (PLAY-04) -----------------------------------------------------

    /// The coach's engine for game `id`, started if need be (blocking).
    fn coach(&self, id: u64, config: &EngineConfig) -> AppResult<Arc<Trainer>> {
        let mut slot = self.coach.lock().expect("coach lock");
        // The window may have closed, and then nothing would stop it.
        let gone = || self.lock().current.as_ref().is_none_or(|c| c.id != id);
        if gone() {
            return Err(no_game());
        }
        if let Some(t) = slot.as_ref().filter(|t| t.config == *config && t.failure().is_none()) {
            return Ok(t.clone());
        }
        *slot = None;
        let started = Trainer::start(config, &gone).map_err(|e| match e {
            EngineError::Cancelled => no_game(),
            e => e.into(),
        })?;
        let started = Arc::new(started);
        *slot = Some(started.clone());
        Ok(started)
    }

    /// The best move, its score for the side to move and the answer to it.
    fn best(trainer: &Trainer, pos: &Chess, at: &SearchPosition, ms: u64) -> Option<(Move, Score)> {
        let line = trainer.search(at, 1, ms, false)?.lines.into_iter().next()?;
        Some((parse_uci(pos, line.pv.first()?)?, line.score?))
    }

    /// Whether `mv` is a mistake to ask about. No engine: no question.
    fn look_at(&self, pos: &Chess, mv: Move, at: &SearchPosition) -> Option<PlayAskDto> {
        let mut after = pos.clone();
        after.play_unchecked(mv);
        if after.is_checkmate() {
            return None;
        }
        let (id, config) = self.lock().current.as_ref().map(|c| (c.id, c.helper.clone()))?;
        let trainer = self.coach(id, &config).map_err(|e| log::warn!("no coach: {}", e.message)).ok()?;
        let (best, best_score) = Self::best(&trainer, pos, at, CHECK_MS)?;
        if best == mv {
            return None;
        }
        let (reply, score) = if after.is_game_over() {
            (None, Score::Cp(0))
        } else {
            let mut next = at.clone();
            next.moves.push(uci(mv));
            let (reply, score) = Self::best(&trainer, &after, &next, CHECK_MS)?;
            (Some(reply), score.flip())
        };
        let evals = Evals { yours: score, game: best_score, best: best_score };
        judge(&evals).0.is_mistake().then(|| PlayAskDto {
            uci: uci(mv),
            san: san(pos, mv),
            fen: position::to_fen(&after),
            reply_san: reply.map(|r| san(&after, r)),
            reply_piece: reply.map(piece),
            better_san: san(pos, best),
        })
    }

    /// The position to advise on, if it's the player's turn.
    fn to_advise(&self) -> AppResult<(u64, EngineConfig, Chess, SearchPosition)> {
        let state = self.lock();
        let c = state.current.as_ref().ok_or_else(no_game)?;
        c.check_playing()?;
        c.check_casual()?;
        if !c.game.is_players_turn() {
            return Err(AppError::invalid("wait for your turn"));
        }
        Ok((c.id, c.helper.clone(), c.game.position().clone(), c.game.search_position()))
    }

    /// A good move for the player (blocking).
    pub fn hint(&self) -> AppResult<PlayHintDto> {
        let (id, config, pos, at) = self.to_advise()?;
        let trainer = self.coach(id, &config)?;
        let found = Self::best(&trainer, &pos, &at, HINT_MS).map(|(mv, _)| hint(&pos, mv));
        found.ok_or_else(|| Self::silent(&trainer))
    }

    /// What the opponent would play if the player passed; None if there's
    /// nothing to threaten or the player is in check (blocking).
    pub fn threat(&self) -> AppResult<Option<PlayHintDto>> {
        let (id, config, pos, _) = self.to_advise()?;
        let Ok(passed) = threat::null_move(&pos) else { return Ok(None) };
        let trainer = self.coach(id, &config)?;
        let at = threat::search_position(&passed);
        let found = Self::best(&trainer, &passed, &at, HINT_MS).map(|(mv, _)| hint(&passed, mv));
        found.map(Some).ok_or_else(|| Self::silent(&trainer))
    }

    fn silent(trainer: &Trainer) -> AppError {
        let why = trainer.failure().unwrap_or_else(|| "the engine found no move".into());
        AppError::new(ErrorCode::Engine, why)
    }

    // ---- saving (PLAY-11) --------------------------------------------------------

    fn save_soon(&self) {
        let me = self.me();
        std::thread::spawn(move || {
            me.save_queue();
            me.tell();
        });
    }

    /// Saves the games in the queue, each tried once, and the ratings; why one
    /// failed, if any did (blocking).
    fn save_queue(&self) -> Tried {
        let _saving = self.saving.lock().expect("saving lock");
        let mut failed = None;
        let mut homes = Vec::new();
        let mut last = 0;
        loop {
            let next = {
                let state = self.lock();
                let next = state.queue.iter().find(|u| u.record > last);
                next.map(|u| (u.record, u.game.clone(), u.update.clone()))
            };
            let Some((record, game, update)) = next else { break };
            last = record;
            let saved = (self.hooks.save)(&game, update.as_ref());
            let mut state = self.lock();
            if saved.is_ok() {
                state.queue.retain(|u| u.record != record);
            }
            let current = state.current.as_mut();
            let ended = |c: &Current| c.ending.as_ref().is_some_and(|e| e.record == record);
            match saved {
                Ok(home) => {
                    homes.push((record, home.clone()));
                    if let Some(c) = current {
                        c.save_error = None;
                        if ended(c) {
                            c.saved = Some(home);
                        }
                    }
                }
                Err(e) => {
                    log::warn!("couldn't save the game played: {}", e.message);
                    if let Some(c) = current {
                        c.save_error = Some(if ended(c) && c.game.is_over() {
                            e.message.clone()
                        } else {
                            format!(
                                "An earlier game isn't saved yet: {}. It's tried again after this one",
                                e.message
                            )
                        });
                    }
                    failed = Some(e.message);
                }
            }
        }
        if failed.is_none() {
            failed = self.save_notes();
        }
        Tried { game: failed, rating: self.save_ratings(), homes }
    }

    /// Saves the results of rated games, with `saving` held; why one
    /// couldn't be.
    fn save_ratings(&self) -> Option<String> {
        loop {
            let (id, game) = self.lock().results.first().cloned()?;
            let saved = (self.hooks.rate)(&game);
            let mut state = self.lock();
            if saved.is_ok() {
                state.results.remove(0);
            }
            let current = state.current.as_mut();
            match saved {
                Ok(()) => {
                    if let Some(r) = current.filter(|c| c.id == id).and_then(|c| c.rated.as_mut()) {
                        (r.recorded, r.error) = (true, None);
                    }
                }
                Err(e) => {
                    log::warn!("couldn't save the rating: {}", e.message);
                    // The ones after it wait as well.
                    let rated = current.and_then(|c| c.rated.as_mut());
                    if let Some(r) = rated.filter(|r| r.after.is_some() && !r.recorded) {
                        r.error = Some(e.message.clone());
                    }
                    return Some(e.message);
                }
            }
        }
    }

    /// Saves what was written about a saved game; why it couldn't be.
    fn save_notes(&self) -> Option<String> {
        let (id, game, home) = {
            let mut state = self.lock();
            let c = state.current.as_mut().filter(|c| c.renoted && !c.unsaved)?;
            let home = c.saved_at()?;
            c.renoted = false;
            (c.id, c.record(), home)
        };
        let saved = (self.hooks.save)(&game, Some(&home));
        let mut state = self.lock();
        let current = state.current.as_mut().filter(|c| c.id == id);
        let why = saved.err().map(|e| e.message);
        if let Some(c) = current {
            c.renoted |= why.is_some();
            c.save_error.clone_from(&why);
        }
        why
    }

    /// Saves the game as it stands, over what's saved of it; where
    /// (blocking).
    pub fn save_now(&self) -> AppResult<GameHome> {
        // A rating that can't be saved is no reason not to save the game.
        if let Some(why) = self.save_queue().game {
            return Err(AppError::new(ErrorCode::Io, why));
        }
        let _saving = self.saving.lock().expect("saving lock");
        let (id, plies, game, home) = {
            let mut state = self.lock();
            let c = state.current.as_mut().ok_or_else(no_game)?;
            let plies = c.game.moves().len();
            if plies == 0 && c.notes.is_empty() {
                return Err(AppError::invalid("there are no moves to save yet"));
            }
            let home = c.saved_at();
            if let Some(home) = home.clone().filter(|_| !c.unsaved && !c.renoted) {
                return Ok(home);
            }
            c.renoted = false;
            (c.id, plies, c.record(), home)
        };
        let saved = (self.hooks.save)(&game, home.as_ref());
        {
            let mut state = self.lock();
            if let Some(c) = state.current.as_mut().filter(|c| c.id == id) {
                match &saved {
                    Ok(home) => {
                        c.save_error = None;
                        if c.game.is_over() && plies == c.game.moves().len() {
                            c.saved = Some(home.clone());
                        }
                        c.home = Some(home.clone());
                        // It may have moved on meanwhile.
                        if plies == c.game.moves().len() {
                            c.unsaved = false;
                        }
                    }
                    Err(_) => c.renoted = true,
                }
            }
        }
        self.tell();
        saved
    }

    /// Where this game is saved.
    pub fn saved(&self) -> Option<GameHome> {
        self.lock().current.as_ref()?.saved_at()
    }

    /// The database app has the saved game now: nothing is written over it
    /// any more. An unfinished one goes on here as another.
    pub fn hand_over(&self) {
        let mut state = self.lock();
        let Some(c) = state.current.as_mut() else { return };
        if c.game.is_over() || c.source.is_some() {
            c.handed_over = true;
        } else {
            c.home = None;
            c.unsaved = c.game.played() > 0;
        }
    }
}

#[cfg(test)]
#[path = "play_tests.rs"]
mod tests;
