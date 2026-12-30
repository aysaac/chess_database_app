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
//! process of its own at full strength ([`Trainer`]). Each starts when it's
//! first needed, and both quit with the window.
//!
//! **What overtakes what.** Every change to the game raises `State::change`.
//! A search belongs to the change it was started at: once that's passed, it
//! stops and what it found is dropped. Searches run outside the state lock.
//! Lock order: `player` or `saving` before `state`.

use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use chess_core::game::{Game, GameResult, Headers};
use chess_core::notation::{san, uci};
use chess_core::position::{self, find_move, parse_uci};
use chess_core::shakmaty::{Chess, Color, Move, Position, Role, Square};
use chess_engine::play::{Ending, Pace, PlayGame, Stage, strength_options};
use chess_engine::training::{Evals, judge};
use chess_engine::{Engine, EngineError, Limits, Score, SearchPosition, threat};

use crate::dto::play::{
    PlayAnswerDto, PlayAskDto, PlayClocksDto, PlayDto, PlayHintDto, PlayMoveDto, PlayOutcomeDto, PlayPaceDto,
    PlaySetupDto, PlayStageDto, PlayStartDto,
};
use crate::engines::usable_options;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::settings::EngineConfig;
use crate::state::GameHome;
use crate::training::Trainer;
use crate::view::{color_name, dests};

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

/// Saves a game and answers where.
type SaveGame = dyn Fn(&Game) -> AppResult<GameHome> + Send + Sync;

/// What the zone needs from the app.
pub struct Hooks {
    /// The game changed by itself.
    pub changed: Box<dyn Fn(PlayDto) + Send + Sync>,
    pub save: Box<SaveGame>,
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
    id: u64,
    game: PlayGame,
    config: EngineConfig,
    elo: Option<u16>,
    coach: bool,
    checking: bool,
    ask: Option<Ask>,
    /// The engine is to move at once.
    hurry: bool,
    /// Its last score, from its side.
    score: Option<Score>,
    name: String,
    date: String,
    /// Moves or a result that no saved game has.
    unsaved: bool,
    saved: Option<GameHome>,
    save_error: Option<String>,
    error: Option<String>,
}

#[derive(Default)]
struct State {
    seq: u64,
    change: u64,
    games: u64,
    current: Option<Current>,
}

/// The opponent's engine, and what it's set to.
struct Player {
    config: EngineConfig,
    elo: Option<u16>,
    game: u64,
    engine: Engine,
}

pub struct Zone {
    state: Mutex<State>,
    player: Mutex<Option<Player>>,
    coach: Mutex<Option<Arc<Trainer>>>,
    /// Held while a game is saved, so it isn't saved twice.
    saving: Mutex<()>,
    hooks: Hooks,
    /// Itself, for its threads.
    me: Weak<Zone>,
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
fn read_start(start: Option<&PlayStartDto>) -> AppResult<(Option<Chess>, Vec<Move>)> {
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
        let moves = g.moves().iter().zip(g.positions().windows(2)).map(|(m, around)| PlayMoveDto {
            uci: uci(m.mv),
            san: san(&around[0], m.mv),
            fen: position::to_fen(&around[1]),
            check: around[1].is_check(),
        });
        let result = |r| match r {
            GameResult::Draw => "½-½".to_owned(),
            r => GameResult::as_str(r).to_owned(),
        };
        PlayDto {
            seq,
            game: self.id,
            start_fen: position::to_fen(start),
            white_first: start.turn() == Color::White,
            first_number: start.fullmoves().get(),
            moves: moves.collect(),
            player: color_name(g.player).into(),
            turn: color_name(g.turn()).into(),
            dests: if g.is_over() { Default::default() } else { dests(g.position()) },
            pace: pace_dto(&g.pace),
            clocks: PlayClocksDto {
                white_ms: g.time_left(Color::White, now),
                black_ms: g.time_left(Color::Black, now),
                thinking_ms: g.thinking_ms(now),
                running: g.is_running(),
                stopped: g.is_stopped(),
            },
            engine: self.config.name.clone(),
            elo: self.elo,
            coach: self.coach,
            checking: self.checking,
            ask: self.ask.as_ref().map(|a| a.dto.clone()),
            outcome: g.outcome.map(|o| PlayOutcomeDto {
                result: result(o.result),
                how: how(o.ending).into(),
                won: o.winner().map(|w| w == g.player),
            }),
            started: g.played() > 0,
            can_replay: g.can_replay(),
            saved_in: self
                .saved
                .as_ref()
                .map(|h| h.path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            save_error: self.save_error.clone(),
            error: self.error.clone(),
        }
    }

    fn headers(&self) -> Headers {
        let (me, engine) = (self.name.clone(), self.config.name.clone());
        let elo = self.elo;
        let base = Headers {
            event: "Play zone".into(),
            site: "Chess Database".into(),
            date: self.date.clone(),
            ..Headers::default()
        };
        if self.game.player == Color::White {
            Headers { white: me, black: engine, black_elo: elo, ..base }
        } else {
            Headers { white: engine, black: me, white_elo: elo, ..base }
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
}

impl Zone {
    pub fn new(hooks: Hooks) -> Arc<Zone> {
        Arc::new_cyclic(|me| Zone {
            state: Mutex::default(),
            player: Mutex::default(),
            coach: Mutex::default(),
            saving: Mutex::default(),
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
        let (seq, change) = (state.seq, state.change);
        let current = state.current.as_ref().expect("a changed game is there");
        let dto = current.dto(seq);
        let waits = current.ask.is_some() || current.checking || current.game.is_stopped();
        let (over, thinks) = (current.game.is_over(), current.game.is_engines_turn() && !waits);
        drop(state);
        if over {
            let me = self.me();
            std::thread::spawn(move || me.save_and_tell());
        } else if thinks {
            self.think(change, None);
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

    /// Whether a game is going on: a batch analysis waits meanwhile.
    pub fn is_playing(&self) -> bool {
        self.lock().current.as_ref().is_some_and(|c| {
            !c.game.is_over() && c.game.played() > 0 && !c.game.is_stopped() && c.error.is_none()
        })
    }

    // ---- starting and leaving ------------------------------------------------

    /// Starts a new game; the one before is saved if it's worth it (blocking).
    pub fn start(&self, config: EngineConfig, setup: &PlaySetupDto) -> AppResult<PlayDto> {
        let pace = pace(&setup.pace)?;
        let (from, moves) = read_start(setup.start.as_ref())?;
        let player = if setup.white { Color::White } else { Color::Black };
        let game = PlayGame::new(from, &moves, player, pace);
        if game.is_over() {
            return Err(AppError::invalid("the game is already over in that position"));
        }
        let lost = self.save_unfinished();
        let mut state = self.lock();
        state.games += 1;
        state.change += 1;
        let id = state.games;
        let name = setup.name.trim();
        state.current = Some(Current {
            id,
            game,
            elo: setup.elo.filter(|_| !strength_options(&config.declared, None).is_empty()),
            config,
            coach: setup.coach,
            checking: false,
            ask: None,
            hurry: false,
            score: None,
            name: if name.is_empty() { "You".into() } else { name.into() },
            date: setup.date.clone(),
            unsaved: false,
            saved: None,
            save_error: lost.map(|why| format!("The game before this one couldn't be saved: {why}")),
            error: None,
        });
        let dto = self.follow_up(state);
        self.watch_clocks(id);
        Ok(dto)
    }

    /// The window closes: an unfinished game is saved and the engines quit
    /// (blocking).
    pub fn close(&self) {
        self.save_unfinished();
        {
            let mut state = self.lock();
            state.change += 1;
            state.current = None;
        }
        let player = self.player.lock().expect("player lock").take();
        let coach = self.coach.lock().expect("coach lock").take();
        drop((player, coach));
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
            // It may have run out while the move was on its way.
            if !c.game.check_flag(now) {
                // A move lets stopped clocks go again.
                c.game.stop_clocks(false, now);
                c.game.player = pos.turn();
                c.hurry = false;
                c.error = None;
                if !c.coach {
                    c.game.play(mv, now);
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
            None => c.game.play(mv, Instant::now()),
        }
        state.change += 1;
        Ok(PlayAnswerDto::Played { state: Box::new(self.follow_up(state)) })
    }

    /// The answer to the coach: play the move anyway, or take it back.
    pub fn answer(&self, keep: bool) -> AppResult<PlayDto> {
        self.change(|c, now| {
            let ask = c.ask.take().ok_or_else(|| AppError::invalid("the coach asked nothing"))?;
            if keep {
                c.game.play(ask.mv, now);
            } else {
                c.game.player = ask.player;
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
            let finished = c.game.is_over();
            if c.game.take_back(now) && finished {
                (c.saved, c.unsaved) = (None, false);
            }
            (c.hurry, c.error, c.save_error) = (false, None, None);
            Ok(())
        })
    }

    pub fn replay(&self) -> AppResult<PlayDto> {
        self.change(|c, now| {
            c.check_open()?;
            c.unsaved |= c.game.replay(now);
            Ok(())
        })
    }

    pub fn resign(&self) -> AppResult<PlayDto> {
        self.change(|c, now| {
            c.check_open()?;
            c.game.resign(now);
            c.unsaved = true;
            Ok(())
        })
    }

    pub fn stop_clocks(&self, stop: bool) -> AppResult<PlayDto> {
        self.change(|c, now| {
            c.check_open()?;
            c.game.stop_clocks(stop, now);
            Ok(())
        })
    }

    pub fn set_coach(&self, on: bool) -> AppResult<PlayDto> {
        let mut state = self.lock();
        state.seq += 1;
        let seq = state.seq;
        let c = state.current.as_mut().ok_or_else(no_game)?;
        c.coach = on;
        Ok(c.dto(seq))
    }

    /// Offers the engine a draw; whether it agreed. It does in a long game
    /// in which it isn't better.
    pub fn offer_draw(&self) -> AppResult<(bool, PlayDto)> {
        let mut agreed = false;
        let mut state = self.lock();
        let c = state.current.as_mut().ok_or_else(no_game)?;
        c.check_open()?;
        let level = c.score.is_some_and(|s| s.sort_key() <= Score::Cp(NOT_BETTER_CP).sort_key());
        if level && c.game.position().fullmoves().get() >= DRAW_FROM_MOVE {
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
        c.check_open()?;
        if c.game.is_stopped() {
            c.game.stop_clocks(false, Instant::now());
        }
        c.error = None;
        c.hurry = true;
        // Given to the engine's thread, so that a move taken back later
        // still has the player on their side.
        let swap = c.game.is_players_turn().then(|| c.game.turn());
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
    /// changes again. `for_player`: the player's side, whose move it plays.
    fn think(&self, change: u64, for_player: Option<Color>) {
        let me = self.me();
        std::thread::spawn(move || {
            let error = match me.engine_move(change) {
                Ok(None) => return,
                Ok(Some((mv, score))) => return me.engine_moved(change, mv, score, for_player),
                Err(e) => e,
            };
            log::warn!("the opponent's engine failed: {error}");
            *me.player.lock().expect("player lock") = None;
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
            }
            me.tell();
        });
    }

    /// Searches the position; None if the game changed meanwhile.
    fn engine_move(&self, change: u64) -> Result<Option<(Move, Option<Score>)>, EngineError> {
        let mut slot = self.player.lock().expect("player lock");
        let (config, elo, game) = {
            let state = self.lock();
            let Some(c) = state.current.as_ref().filter(|_| state.change == change) else { return Ok(None) };
            (c.config.clone(), c.elo, c.id)
        };
        if slot.as_ref().is_some_and(|p| p.config != config || p.elo != elo) {
            *slot = None;
        }
        if slot.is_none() {
            let mut engine = Engine::start(&config.path)?;
            for (name, value) in usable_options(&config) {
                // One line is all it plays.
                if !name.eq_ignore_ascii_case("MultiPV") {
                    engine.set_option(&name, &value)?;
                }
            }
            for (name, value) in strength_options(&config.declared, elo) {
                engine.set_option(&name, &value)?;
            }
            *slot = Some(Player { config, elo, game: 0, engine });
        }
        let player = slot.as_mut().expect("just started");
        if player.game != game {
            player.engine.new_game()?;
            player.game = game;
        }

        let started = Instant::now();
        let (pos, search, limits, answer_after) = {
            let state = self.lock();
            let Some(c) = state.current.as_ref().filter(|_| state.change == change) else { return Ok(None) };
            let g = &c.game;
            let limits =
                if c.hurry { Limits::movetime(HURRIED.as_millis() as u64) } else { g.limits(started) };
            let short = g.has_clocks() && g.time_left(g.turn(), started) < SHORT_OF_TIME_MS;
            let after = if short { Duration::ZERO } else { ANSWER_AFTER };
            (g.position().clone(), g.search_position(), limits, after)
        };
        let gone = || self.lock().change != change;
        let mut score = None;
        let result = player.engine.search(&search, &limits, &mut |i| score = i.score.or(score), &gone)?;
        let best = result.best.as_deref().and_then(|m| parse_uci(&pos, m));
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

    fn engine_moved(&self, change: u64, mv: Move, score: Option<Score>, for_player: Option<Color>) {
        let dto = {
            let mut state = self.lock();
            if state.change != change {
                return;
            }
            let Some(c) = state.current.as_mut() else { return };
            let now = Instant::now();
            if !c.game.check_flag(now) {
                c.game.play(mv, now);
                // Of the side the engine has from now on.
                c.score = if for_player.is_some() { score.map(Score::flip) } else { score };
                if let Some(side) = for_player.filter(|_| !c.game.is_over()) {
                    c.game.player = !side;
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

    /// The coach's engine, started if need be (blocking).
    fn coach(&self, config: &EngineConfig) -> AppResult<Arc<Trainer>> {
        let mut slot = self.coach.lock().expect("coach lock");
        if let Some(t) = slot.as_ref().filter(|t| t.config == *config && t.failure().is_none()) {
            return Ok(t.clone());
        }
        *slot = None;
        let started = Arc::new(Trainer::start(config)?);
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
        let config = self.lock().current.as_ref()?.config.clone();
        let trainer = self.coach(&config).map_err(|e| log::warn!("no coach: {}", e.message)).ok()?;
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
    fn to_advise(&self) -> AppResult<(EngineConfig, Chess, SearchPosition)> {
        let state = self.lock();
        let c = state.current.as_ref().ok_or_else(no_game)?;
        c.check_open()?;
        if !c.game.is_players_turn() {
            return Err(AppError::invalid("wait for your turn"));
        }
        Ok((c.config.clone(), c.game.position().clone(), c.game.search_position()))
    }

    /// A good move for the player (blocking).
    pub fn hint(&self) -> AppResult<PlayHintDto> {
        let (config, pos, at) = self.to_advise()?;
        let trainer = self.coach(&config)?;
        let found = Self::best(&trainer, &pos, &at, HINT_MS).map(|(mv, _)| hint(&pos, mv));
        found.ok_or_else(|| Self::silent(&trainer))
    }

    /// What the opponent would play if the player passed; None if there's
    /// nothing to threaten or the player is in check (blocking).
    pub fn threat(&self) -> AppResult<Option<PlayHintDto>> {
        let (config, pos, _) = self.to_advise()?;
        let Ok(passed) = threat::null_move(&pos) else { return Ok(None) };
        let trainer = self.coach(&config)?;
        let at = threat::search_position(&passed);
        let found = Self::best(&trainer, &passed, &at, HINT_MS).map(|(mv, _)| hint(&passed, mv));
        found.map(Some).ok_or_else(|| Self::silent(&trainer))
    }

    fn silent(trainer: &Trainer) -> AppError {
        let why = trainer.failure().unwrap_or_else(|| "the engine found no move".into());
        AppError::new(ErrorCode::Engine, why)
    }

    // ---- saving (PLAY-11) --------------------------------------------------------

    fn save_and_tell(&self) {
        if self.save(false) {
            self.tell();
        }
    }

    /// Before the game goes: a few moves are worth keeping. Why that failed,
    /// if it did.
    fn save_unfinished(&self) -> Option<String> {
        self.save(true);
        self.lock().current.as_ref().filter(|c| c.unsaved).and_then(|c| c.save_error.clone())
    }

    /// Saves the game if it's over (or, with `unfinished`, long enough) and
    /// that isn't done yet; whether it tried.
    fn save(&self, unfinished: bool) -> bool {
        let _saving = self.saving.lock().expect("saving lock");
        let (id, change, game) = {
            let state = self.lock();
            let Some(c) = state.current.as_ref() else { return false };
            let worth =
                c.game.played() > 0 && c.game.is_over() || unfinished && c.game.played() >= WORTH_SAVING;
            if !c.unsaved || !worth {
                return false;
            }
            (c.id, state.change, c.game.to_game(c.headers()))
        };
        let saved = (self.hooks.save)(&game);
        if let Err(e) = &saved {
            log::warn!("couldn't save the game played: {}", e.message);
        }
        let mut state = self.lock();
        let same = state.change == change;
        if let Some(c) = state.current.as_mut().filter(|c| c.id == id && same) {
            match saved {
                Ok(home) => (c.saved, c.save_error, c.unsaved) = (Some(home), None, false),
                Err(e) => c.save_error = Some(e.message),
            }
        }
        true
    }

    /// Where the game was saved, for the database app to open.
    pub fn saved(&self) -> Option<GameHome> {
        self.lock().current.as_ref()?.saved.clone()
    }
}

#[cfg(test)]
#[path = "play_tests.rs"]
mod tests;
