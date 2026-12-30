//! A game against the engine (PLAY-01): its moves, clocks and result, and who
//! has which side. No engine runs here: the app's Play zone
//! (`app/src-tauri/src/play.rs`) asks one for moves and plays them in.
//!
//! **Who has which side can change** (PLAY-14): "Move now" on the player's
//! turn, or moving one of the engine's pieces, swaps the sides. Taking back a
//! move that Move now played gives the player their side back. A move they
//! made with the engine's piece is theirs, so they keep that side to make
//! another.
//!
//! **The clocks** start with the first move played, not while the first
//! player still looks at the board. Everything that reads or changes them
//! takes the time it is, so tests don't have to wait.

use std::time::{Duration, Instant};

use chess_core::game::{Game, GameResult, Headers, NodeId};
use chess_core::notation::uci;
use chess_core::position::{self, GameStatus};
use chess_core::shakmaty::{Chess, Color, Move, Position};

use crate::engine::{ClockLimits, Limits, SearchPosition};
use crate::uci::UciOption;

/// One part of a time control: `moves` moves (None: the rest of the game)
/// in `time_ms`, with `inc_ms` more after each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stage {
    pub moves: Option<u32>,
    pub time_ms: u64,
    pub inc_ms: u64,
}

/// How long the players have, and the engine thinks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pace {
    /// Both have a clock. Never empty.
    Clock(Vec<Stage>),
    /// No clocks: the engine takes this long for each move.
    MoveTime(u64),
    /// No clocks: the engine searches this deep.
    Depth(u32),
}

impl Pace {
    fn stages(&self) -> &[Stage] {
        match self {
            Pace::Clock(stages) => stages,
            _ => &[],
        }
    }

    /// The stage a side is in after `done` moves, and how many it has left
    /// there (None: no limit).
    fn stage(&self, done: u32) -> Option<(usize, Stage, Option<u32>)> {
        let stages = self.stages();
        let mut before = 0;
        for (i, &stage) in stages.iter().enumerate() {
            match stage.moves {
                Some(n) if i + 1 < stages.len() => {
                    if done < before + n {
                        return Some((i, stage, Some(before + n - done)));
                    }
                    before += n;
                }
                _ => return Some((i, stage, None)),
            }
        }
        None
    }

    /// The PGN `TimeControl` tag.
    pub fn pgn(&self) -> String {
        if self.stages().is_empty() {
            return "-".into();
        }
        let part = |s: &Stage| {
            let moves = s.moves.map(|n| format!("{n}/")).unwrap_or_default();
            let inc = if s.inc_ms > 0 { format!("+{}", seconds(s.inc_ms)) } else { String::new() };
            format!("{moves}{}{inc}", seconds(s.time_ms))
        };
        self.stages().iter().map(part).collect::<Vec<_>>().join(":")
    }
}

/// Whole seconds, or with their fraction.
fn seconds(ms: u64) -> String {
    if ms.is_multiple_of(1000) { (ms / 1000).to_string() } else { (ms as f64 / 1000.0).to_string() }
}

/// How a game ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Checkmate,
    Stalemate,
    InsufficientMaterial,
    FiftyMoves,
    Threefold,
    /// The clock ran out.
    Time,
    /// It did, but the other side can't mate.
    TimeWithoutMaterial,
    Resignation,
    Agreement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub result: GameResult,
    pub ending: Ending,
}

impl Outcome {
    fn won_by(side: Color, ending: Ending) -> Outcome {
        let result = if side == Color::White { GameResult::WhiteWins } else { GameResult::BlackWins };
        Outcome { result, ending }
    }

    fn draw(ending: Ending) -> Outcome {
        Outcome { result: GameResult::Draw, ending }
    }

    /// Who won, unless it's a draw.
    pub fn winner(&self) -> Option<Color> {
        match self.result {
            GameResult::WhiteWins => Some(Color::White),
            GameResult::BlackWins => Some(Color::Black),
            _ => None,
        }
    }
}

/// White's and Black's.
type Pair = [u64; 2];

fn index(side: Color) -> usize {
    if side == Color::White { 0 } else { 1 }
}

#[derive(Debug, Clone)]
pub struct PlayedMove {
    pub mv: Move,
    /// The side the player had before it.
    pub player: Color,
    /// The side they had after it: Move now may have swapped them.
    after: Color,
    /// What the clocks showed after it.
    left: Pair,
    /// How long it took; None for a move the game started with.
    pub spent_ms: Option<u64>,
}

/// How many more moves an engine held to a rating saves its time for.
const HELD_BACK_MOVES: u64 = 45;

#[derive(Debug, Clone)]
pub struct PlayGame {
    /// The start position when it isn't the usual one.
    setup: Option<Chess>,
    /// The position before the first move and after each.
    positions: Vec<Chess>,
    moves: Vec<PlayedMove>,
    /// Moves the game started with (PLAY-09).
    given: usize,
    /// Moves taken back, the next one last.
    undone: Vec<PlayedMove>,
    pub player: Color,
    pub pace: Pace,
    /// The clocks before the first move.
    first: Pair,
    /// The clocks when they last started or stopped.
    left: Pair,
    /// When the clock of the side to move started; None while they stand.
    running: Option<Instant>,
    /// Time used for this move before the clock last stopped.
    spent: u64,
    /// The player stopped the clocks.
    stopped: bool,
    pub outcome: Option<Outcome>,
}

impl PlayGame {
    /// A game from `setup` (None: the usual position) after `moves`.
    pub fn new(setup: Option<Chess>, moves: &[Move], player: Color, pace: Pace) -> PlayGame {
        let first = pace.stages().first().map_or(0, |s| s.time_ms);
        let left = [first, first];
        let mut positions = vec![setup.clone().unwrap_or_default()];
        for &mv in moves {
            let mut next = positions.last().expect("never empty").clone();
            next.play_unchecked(mv);
            positions.push(next);
        }
        let moves: Vec<PlayedMove> =
            moves.iter().map(|&mv| PlayedMove { mv, player, after: player, left, spent_ms: None }).collect();
        let mut game = PlayGame {
            setup,
            positions,
            given: moves.len(),
            moves,
            undone: Vec::new(),
            player,
            pace,
            first: left,
            left,
            running: None,
            spent: 0,
            stopped: false,
            outcome: None,
        };
        game.settle();
        game
    }

    pub fn position(&self) -> &Chess {
        self.positions.last().expect("never empty")
    }

    /// The position before the first move and after each.
    pub fn positions(&self) -> &[Chess] {
        &self.positions
    }

    pub fn moves(&self) -> &[PlayedMove] {
        &self.moves
    }

    /// How many moves were played here.
    pub fn played(&self) -> usize {
        self.moves.len().saturating_sub(self.given)
    }

    pub fn turn(&self) -> Color {
        self.position().turn()
    }

    pub fn is_over(&self) -> bool {
        self.outcome.is_some()
    }

    pub fn is_players_turn(&self) -> bool {
        !self.is_over() && self.turn() == self.player
    }

    pub fn is_engines_turn(&self) -> bool {
        !self.is_over() && self.turn() != self.player
    }

    pub fn has_clocks(&self) -> bool {
        !self.pace.stages().is_empty()
    }

    // ---- the clocks ---------------------------------------------------------

    /// Gives the player more time than the engine, before the game starts.
    pub fn give_bonus(&mut self, ms: u64) {
        let side = index(self.player);
        self.first[side] += ms;
        self.left[side] += ms;
        for m in &mut self.moves {
            m.left[side] += ms;
        }
    }

    fn elapsed(&self, now: Instant) -> u64 {
        self.running.map_or(0, |since| now.saturating_duration_since(since).as_millis() as u64)
    }

    /// What `side`'s clock shows.
    pub fn time_left(&self, side: Color, now: Instant) -> u64 {
        let used = if side == self.turn() { self.elapsed(now) } else { 0 };
        self.left[index(side)].saturating_sub(used)
    }

    /// How long the side to move has thought about this move.
    pub fn thinking_ms(&self, now: Instant) -> u64 {
        self.spent + self.elapsed(now)
    }

    /// Whether the clock of the side to move runs.
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Stops the clocks for a moment, such as while the coach speaks.
    pub fn hold(&mut self, now: Instant) {
        let used = self.elapsed(now);
        self.spent += used;
        if self.has_clocks() {
            let side = index(self.turn());
            self.left[side] = self.left[side].saturating_sub(used);
        }
        self.running = None;
    }

    /// Lets the clock of the side to move go (on), unless the player stopped
    /// it, the game is over or nobody has moved yet.
    pub fn go_on(&mut self, now: Instant) {
        let waits = self.stopped || self.is_over() || self.played() == 0;
        if !waits && self.running.is_none() {
            self.running = Some(now);
        }
    }

    /// The player stops the clocks, or lets them go again.
    pub fn stop_clocks(&mut self, stop: bool, now: Instant) {
        if stop {
            self.hold(now);
            self.stopped = true;
        } else {
            self.stopped = false;
            self.go_on(now);
        }
    }

    /// Ends the game if the clock of the side to move ran out; whether it did.
    pub fn check_flag(&mut self, now: Instant) -> bool {
        if self.is_over() || !self.has_clocks() || !self.is_running() || self.time_left(self.turn(), now) > 0
        {
            return false;
        }
        let winner = !self.turn();
        let outcome = if self.position().has_insufficient_material(winner) {
            Outcome::draw(Ending::TimeWithoutMaterial)
        } else {
            Outcome::won_by(winner, Ending::Time)
        };
        self.end(outcome, now);
        true
    }

    // ---- moves --------------------------------------------------------------

    /// Plays a legal move for the side to move.
    pub fn play(&mut self, mv: Move, now: Instant) {
        self.undone.clear();
        let side = self.turn();
        let spent = self.thinking_ms(now);
        self.hold(now);
        let done = self.moves_by(side);
        if let Some((_, stage, to_go)) = self.pace.stage(done) {
            self.left[index(side)] += stage.inc_ms;
            // The last move of a stage brings the next one's time.
            if to_go == Some(1)
                && let Some((_, next, _)) = self.pace.stage(done + 1)
            {
                self.left[index(side)] += next.time_ms;
            }
        }
        let mut next = self.position().clone();
        next.play_unchecked(mv);
        self.positions.push(next);
        let (player, left) = (self.player, self.left);
        self.moves.push(PlayedMove { mv, player, after: player, left, spent_ms: Some(spent) });
        self.spent = 0;
        self.settle();
        self.go_on(now);
    }

    /// Gives the player the other side after the move just played.
    pub fn swap_sides(&mut self) {
        self.player = !self.player;
        if let Some(last) = self.moves.last_mut() {
            last.after = self.player;
        }
    }

    /// How many moves `side` has made here (the clocks count those).
    fn moves_by(&self, side: Color) -> u32 {
        let from = self.given.min(self.moves.len());
        (from..self.moves.len()).filter(|&i| self.positions[i].turn() == side).count() as u32
    }

    /// Ends the game if the position on the board ends it.
    fn settle(&mut self) {
        let (now, before) = self.positions.split_last().expect("never empty");
        // Repetitions only go back to the last capture or pawn move.
        let recent = before.len().saturating_sub(now.halfmoves() as usize);
        let history: Vec<u64> = before[recent..].iter().map(position::hash).collect();
        self.outcome = match position::status(now, &history) {
            GameStatus::Ongoing => None,
            GameStatus::Checkmate { winner } => Some(Outcome::won_by(winner, Ending::Checkmate)),
            GameStatus::Stalemate => Some(Outcome::draw(Ending::Stalemate)),
            GameStatus::InsufficientMaterial => Some(Outcome::draw(Ending::InsufficientMaterial)),
            GameStatus::FiftyMoves => Some(Outcome::draw(Ending::FiftyMoves)),
            GameStatus::Threefold => Some(Outcome::draw(Ending::Threefold)),
        };
    }

    /// Takes back moves until it's the player's turn: usually the engine's
    /// and their own. The clocks go back to what they showed then.
    pub fn take_back(&mut self, now: Instant) -> bool {
        self.undo(now, false)
    }

    /// Takes back the last move only, whoever's it was: nobody answers it.
    pub fn take_back_one(&mut self, now: Instant) -> bool {
        self.undo(now, true)
    }

    fn undo(&mut self, now: Instant, one: bool) -> bool {
        self.hold(now);
        let mut any = false;
        while let Some(last) = self.moves.pop() {
            self.positions.pop();
            self.player = last.player;
            self.undone.push(last);
            any = true;
            if one || self.turn() == self.player {
                break;
            }
        }
        if any {
            // Back in the moves it started with, those are how it starts.
            self.given = self.given.min(self.moves.len());
            self.left = self.moves.last().map_or(self.first, |m| m.left);
            self.spent = 0;
            self.outcome = None;
        }
        self.go_on(now);
        any
    }

    pub fn can_replay(&self) -> bool {
        !self.undone.is_empty()
    }

    /// Plays the moves taken back again, until it's the player's turn, with
    /// the clocks and sides as they were after them.
    pub fn replay(&mut self, now: Instant) -> bool {
        self.redo(now, false)
    }

    pub fn replay_one(&mut self, now: Instant) -> bool {
        self.redo(now, true)
    }

    fn redo(&mut self, now: Instant, one: bool) -> bool {
        self.hold(now);
        let mut any = false;
        while let Some(next) = self.undone.pop() {
            let mut position = self.position().clone();
            position.play_unchecked(next.mv);
            self.positions.push(position);
            if next.spent_ms.is_none() {
                self.given += 1;
            }
            (self.player, self.left, self.spent) = (next.after, next.left, 0);
            self.moves.push(next);
            self.settle();
            any = true;
            if one || self.is_players_turn() {
                break;
            }
        }
        self.go_on(now);
        any
    }

    // ---- the end ------------------------------------------------------------

    fn end(&mut self, outcome: Outcome, now: Instant) {
        self.hold(now);
        self.outcome = Some(outcome);
    }

    /// The player gives up.
    pub fn resign(&mut self, now: Instant) {
        self.end(Outcome::won_by(!self.player, Ending::Resignation), now);
    }

    pub fn agree_draw(&mut self, now: Instant) {
        self.end(Outcome::draw(Ending::Agreement), now);
    }

    // ---- for the engine and the database --------------------------------------

    /// The position as an engine is given it, with its moves, so it knows
    /// what would repeat.
    pub fn search_position(&self) -> SearchPosition {
        self.search_position_at(self.moves.len())
    }

    /// The same after the first `ply` moves.
    pub fn search_position_at(&self, ply: usize) -> SearchPosition {
        SearchPosition {
            fen: self.setup.as_ref().map(position::to_fen),
            moves: self.moves.iter().take(ply).map(|m| uci(m.mv)).collect(),
        }
    }

    /// How the engine is to think about its move.
    pub fn limits(&self, now: Instant) -> Limits {
        match &self.pace {
            Pace::MoveTime(ms) => Limits::movetime(*ms),
            Pace::Depth(depth) => Limits { depth: Some(*depth), ..Limits::default() },
            Pace::Clock(_) => {
                let inc = |side| self.pace.stage(self.moves_by(side)).map_or(0, |(_, s, _)| s.inc_ms);
                // Never 0: some engines take that for no limit.
                let left = |side| self.time_left(side, now).max(1);
                Limits {
                    clocks: Some(ClockLimits {
                        white_ms: left(Color::White),
                        black_ms: left(Color::Black),
                        white_inc_ms: inc(Color::White),
                        black_inc_ms: inc(Color::Black),
                        moves_to_go: self.pace.stage(self.moves_by(self.turn())).and_then(|(_, _, n)| n),
                    }),
                    ..Limits::default()
                }
            }
        }
    }

    /// The same for an engine held to a rating: an even share of its clock.
    /// Stockfish chooses such a move at a low depth, yet goes on for up to a
    /// sixth of its clock when it can't decide (30 s on move 1 of 3+1).
    pub fn limits_held_back(&self, now: Instant) -> Limits {
        let limits = self.limits(now);
        let Some(c) = &limits.clocks else { return limits };
        let (left, inc) = match self.turn() {
            Color::White => (c.white_ms, c.white_inc_ms),
            Color::Black => (c.black_ms, c.black_inc_ms),
        };
        let moves = u64::from(c.moves_to_go.unwrap_or(u32::MAX)).clamp(2, HELD_BACK_MOVES);
        // Never more than half of what's left, whatever the increment.
        Limits::movetime((left / moves + inc * 3 / 4).min(left / 2).max(1))
    }

    /// The game to save, with the clock after each move played here.
    pub fn to_game(&self, headers: Headers) -> Game {
        let mut game = Game::new(headers, self.setup.clone());
        game.headers.result = self.outcome.map_or(GameResult::Unknown, |o| o.result);
        game.headers.set("TimeControl", &self.pace.pgn());
        let ended = match self.outcome.map(|o| o.ending) {
            None => "unterminated",
            Some(Ending::Time | Ending::TimeWithoutMaterial) => "time forfeit",
            Some(_) => "normal",
        };
        game.headers.set("Termination", ended);
        let mut at = NodeId::ROOT;
        for (i, m) in self.moves.iter().enumerate() {
            at = game.add_child(at, m.mv);
            if self.has_clocks() && m.spent_ms.is_some() {
                let left = m.left[index(self.positions[i].turn())];
                game.node_mut(at).commands.push(("clk".into(), clock_text(left)));
            }
        }
        game
    }
}

/// `h:mm:ss`, as PGN's `%clk`.
fn clock_text(ms: u64) -> String {
    let s = Duration::from_millis(ms).as_secs();
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

// ---- strength (PLAY-02) --------------------------------------------------------

/// The ratings an engine can play at (`UCI_Elo`), if it can be limited.
pub fn elo_range(declared: &[UciOption]) -> Option<(i64, i64)> {
    let has_switch = declared.iter().any(|o| o.name().eq_ignore_ascii_case("UCI_LimitStrength"));
    declared.iter().filter(|_| has_switch).find_map(|o| match o {
        UciOption::Spin { name, min, max, .. } if name.eq_ignore_ascii_case("UCI_Elo") => Some((*min, *max)),
        _ => None,
    })
}

/// The options that make the engine play at `elo` (None: as well as it can).
/// Limited, it needs no more than one thread.
pub fn strength_options(declared: &[UciOption], elo: Option<u16>) -> Vec<(String, String)> {
    let Some((min, max)) = elo_range(declared) else { return Vec::new() };
    let set = |name: &str, value: String| (name.to_owned(), value);
    match elo {
        None => vec![set("UCI_LimitStrength", "false".into())],
        Some(elo) => {
            let mut out = vec![
                set("UCI_LimitStrength", "true".into()),
                set("UCI_Elo", i64::from(elo).clamp(min, max).to_string()),
            ];
            if declared.iter().any(|o| o.name().eq_ignore_ascii_case("Threads")) {
                out.push(set("Threads", "1".into()));
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use chess_core::position::{from_fen, parse_uci};

    use super::*;

    const SEC: Duration = Duration::from_secs(1);

    fn blitz(time_s: u64, inc_s: u64) -> Pace {
        Pace::Clock(vec![Stage { moves: None, time_ms: time_s * 1000, inc_ms: inc_s * 1000 }])
    }

    fn game(player: Color, pace: Pace) -> PlayGame {
        PlayGame::new(None, &[], player, pace)
    }

    fn play(g: &mut PlayGame, text: &str, now: Instant) {
        for m in text.split_whitespace() {
            let mv = parse_uci(g.position(), m).unwrap_or_else(|| panic!("{m} is legal"));
            g.play(mv, now);
        }
    }

    #[test]
    fn the_clocks_start_with_the_first_move_and_add_the_increment() {
        let t = Instant::now();
        let mut g = game(Color::White, blitz(60, 2));
        assert_eq!(g.time_left(Color::White, t + 30 * SEC), 60_000, "nobody has moved");
        play(&mut g, "e2e4", t + 30 * SEC);
        assert_eq!(g.time_left(Color::White, t + 30 * SEC), 62_000);
        assert_eq!(g.time_left(Color::Black, t + 35 * SEC), 55_000);
        play(&mut g, "e7e5", t + 35 * SEC);
        assert_eq!(g.time_left(Color::Black, t + 40 * SEC), 57_000);
        assert_eq!(g.time_left(Color::White, t + 40 * SEC), 57_000);
        assert_eq!(g.moves()[1].spent_ms, Some(5000));
    }

    #[test]
    fn a_stage_brings_time_for_the_next() {
        let pace = Pace::Clock(vec![
            Stage { moves: Some(2), time_ms: 10_000, inc_ms: 0 },
            Stage { moves: None, time_ms: 5000, inc_ms: 1000 },
        ]);
        assert_eq!(pace.pgn(), "2/10:5+1");
        let t = Instant::now();
        let mut g = game(Color::White, pace);
        let to_go = |g: &PlayGame| g.limits(t).clocks.unwrap().moves_to_go;
        assert_eq!(to_go(&g), Some(2));
        play(&mut g, "e2e4 e7e5 g1f3", t);
        assert_eq!((g.time_left(Color::White, t), g.time_left(Color::Black, t)), (15_000, 10_000));
        assert_eq!(to_go(&g), Some(1));
        play(&mut g, "b8c6 f1c4", t);
        assert_eq!(g.time_left(Color::White, t), 16_000, "the second stage's increment");
        assert_eq!(to_go(&g), None);
    }

    #[test]
    fn a_clock_that_runs_out_loses_unless_the_other_side_cant_mate() {
        let t = Instant::now();
        let mut g = game(Color::White, blitz(10, 0));
        play(&mut g, "e2e4", t);
        assert!(!g.check_flag(t + 9 * SEC));
        assert!(g.check_flag(t + 10 * SEC));
        assert_eq!(g.outcome, Some(Outcome { result: GameResult::WhiteWins, ending: Ending::Time }));
        assert_eq!(g.time_left(Color::Black, t + 99 * SEC), 0);

        let bare = from_fen("8/8/4k3/8/8/3K4/4P3/8 w - - 0 1").unwrap();
        let mut g = PlayGame::new(Some(bare), &[], Color::White, blitz(10, 0));
        play(&mut g, "e2e4 e6e5", t);
        assert!(g.check_flag(t + 10 * SEC));
        assert_eq!(g.outcome.unwrap().ending, Ending::TimeWithoutMaterial);
    }

    #[test]
    fn stopped_and_held_clocks_stand() {
        let t = Instant::now();
        let mut g = game(Color::White, blitz(60, 0));
        play(&mut g, "e2e4 e7e5", t);
        g.stop_clocks(true, t + SEC);
        g.go_on(t + 2 * SEC);
        assert_eq!(g.time_left(Color::White, t + 50 * SEC), 59_000, "a hold's end doesn't start them");
        g.stop_clocks(false, t + 50 * SEC);
        assert_eq!(g.time_left(Color::White, t + 51 * SEC), 58_000);
        // The coach speaks; then the move is played.
        g.hold(t + 52 * SEC);
        play(&mut g, "g1f3", t + 90 * SEC);
        assert_eq!(g.time_left(Color::White, t + 90 * SEC), 57_000);
        assert_eq!(g.moves()[2].spent_ms, Some(3000));
    }

    #[test]
    fn taking_back_restores_the_clocks_and_goes_to_the_players_turn() {
        let t = Instant::now();
        let mut g = game(Color::White, blitz(60, 0));
        play(&mut g, "e2e4 e7e5", t);
        play(&mut g, "g1f3", t + 10 * SEC);
        play(&mut g, "b8c6", t + 15 * SEC);
        assert!(g.take_back(t + 20 * SEC));
        assert_eq!(g.moves().len(), 2);
        assert!(g.is_players_turn());
        assert_eq!(g.time_left(Color::White, t + 21 * SEC), 59_000);
        assert_eq!(g.time_left(Color::Black, t + 21 * SEC), 60_000);
        assert!(g.can_replay());
        assert!(g.replay(t + 21 * SEC));
        assert_eq!(g.moves().len(), 4);
        assert!(!g.can_replay());
        g.take_back(t);
        play(&mut g, "d2d4", t);
        assert!(!g.can_replay(), "another move");
    }

    /// PLAY-14: the sides swap, and taking back gives the old side back.
    #[test]
    fn a_move_taken_back_restores_who_had_which_side() {
        let t = Instant::now();
        let mut g = game(Color::White, blitz(60, 0));
        play(&mut g, "e2e4 e7e5 g1f3", t);
        // Move now had played 2.Nf3 for White: the player is Black now.
        g.swap_sides();
        play(&mut g, "b8c6 f1b5", t);
        assert!(g.is_players_turn());
        g.take_back(t);
        assert_eq!((g.moves().len(), g.player), (3, Color::Black));
        g.take_back(t);
        assert_eq!((g.moves().len(), g.player), (2, Color::White));
        g.replay(t);
        assert_eq!((g.moves().len(), g.player), (3, Color::Black), "to the player's next turn");
        g.replay(t);
        assert_eq!((g.moves().len(), g.player), (5, Color::Black));
    }

    #[test]
    fn replaying_restores_clocks_sides_and_given_moves() {
        let t = Instant::now();
        let mut g = game(Color::White, blitz(60, 2));
        play(&mut g, "e2e4", t);
        play(&mut g, "e7e5", t + 10 * SEC);
        play(&mut g, "g1f3", t + 30 * SEC);
        play(&mut g, "b8c6", t + 40 * SEC);
        g.take_back(t + 41 * SEC);
        g.replay(t + 41 * SEC);
        let clocks = |g: &PlayGame, at| (g.time_left(Color::White, at), g.time_left(Color::Black, at));
        assert_eq!(clocks(&g, t + 41 * SEC), (44_000, 44_000));
        assert_eq!(g.moves()[3].spent_ms, Some(10_000));

        // Move now played e4 for White, so the player is Black after it.
        let mut g = game(Color::White, blitz(60, 0));
        play(&mut g, "e2e4", t);
        g.swap_sides();
        g.take_back(t);
        assert_eq!(g.player, Color::White);
        g.replay(t);
        assert_eq!((g.player, g.moves().len()), (Color::Black, 1));

        let e4 = parse_uci(&Chess::default(), "e2e4").unwrap();
        let mut g = PlayGame::new(None, &[e4], Color::White, blitz(60, 2));
        g.take_back(t);
        g.replay(t);
        assert_eq!((g.moves().len(), g.played(), g.is_running()), (1, 0, false), "still how it starts");
        assert_eq!(g.time_left(Color::White, t), 60_000);
        let half = Pace::Clock(vec![Stage { moves: None, time_ms: 60_000, inc_ms: 500 }]);
        assert_eq!(half.pgn(), "60+0.5");
    }

    #[test]
    fn the_board_ends_the_game() {
        let t = Instant::now();
        let mut g = game(Color::Black, Pace::MoveTime(100));
        play(&mut g, "f2f3 e7e5 g2g4 d8h4", t);
        let end = g.outcome.unwrap();
        assert_eq!((end.ending, end.winner()), (Ending::Checkmate, Some(Color::Black)));
        assert!(g.take_back(t) && !g.is_over());

        let mut g = game(Color::White, Pace::MoveTime(100));
        play(&mut g, "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1", t);
        assert!(!g.is_over());
        play(&mut g, "f6g8", t);
        assert_eq!(g.outcome.unwrap().ending, Ending::Threefold);
        assert_eq!(g.time_left(Color::White, t + SEC), 0, "no clocks");
        assert!(!g.check_flag(t + SEC));
    }

    #[test]
    fn a_game_can_start_with_moves() {
        let t = Instant::now();
        let e4 = parse_uci(&Chess::default(), "e2e4").unwrap();
        let mut g = PlayGame::new(None, &[e4], Color::Black, blitz(60, 0));
        assert_eq!((g.played(), g.is_players_turn()), (0, true));
        assert_eq!(g.time_left(Color::Black, t + 5 * SEC), 60_000, "nothing played here yet");
        play(&mut g, "c7c5", t);
        assert_eq!(g.played(), 1);
        assert_eq!(g.search_position().moves, ["e2e4", "c7c5"]);
    }

    #[test]
    fn the_saved_game_has_its_result_and_clocks() {
        let t = Instant::now();
        let mut g = game(Color::White, blitz(3700, 0));
        play(&mut g, "e2e4", t);
        play(&mut g, "e7e5", t + 5 * SEC);
        g.resign(t + 6 * SEC);
        let saved = g.to_game(Headers { white: "Me".into(), ..Headers::default() });
        assert_eq!(saved.headers.result, GameResult::BlackWins);
        assert_eq!(saved.headers.get_extra("TimeControl"), Some("3700"));
        assert_eq!(saved.headers.get_extra("Termination"), Some("normal"));
        let clk = |n: u32| saved.node(NodeId(n)).commands[0].1.clone();
        assert_eq!((clk(1), clk(2)), ("1:01:40".into(), "1:01:35".into()));
    }

    #[test]
    fn strength_is_limited_within_what_the_engine_can() {
        let spin = |name: &str, min, max| UciOption::Spin { name: name.into(), default: min, min, max };
        let declared = [
            spin("Threads", 1, 8),
            UciOption::Check { name: "UCI_LimitStrength".into(), default: false },
            spin("UCI_Elo", 1320, 3190),
        ];
        assert_eq!(elo_range(&declared), Some((1320, 3190)));
        assert_eq!(elo_range(&declared[..1]), None);
        let weak = strength_options(&declared, Some(800));
        assert!(weak.contains(&("UCI_Elo".into(), "1320".into())), "{weak:?}");
        assert!(weak.contains(&("Threads".into(), "1".into())));
        assert_eq!(strength_options(&declared, None), [("UCI_LimitStrength".into(), "false".into())]);
        assert!(strength_options(&declared[..1], Some(1500)).is_empty());
    }

    #[test]
    fn an_engine_held_to_a_rating_spends_its_clock_evenly() {
        let t = Instant::now();
        let held = |stages: Vec<Stage>| {
            let g = PlayGame::new(None, &[], Color::Black, Pace::Clock(stages));
            let l = g.limits_held_back(t);
            assert!(l.clocks.is_none());
            l.movetime_ms.unwrap()
        };
        assert_eq!(held(vec![Stage { moves: None, time_ms: 180_000, inc_ms: 1000 }]), 4750);
        let rest = Stage { moves: None, time_ms: 60_000, inc_ms: 0 };
        assert_eq!(held(vec![Stage { moves: Some(10), ..rest }, rest]), 6000);
        assert_eq!(held(vec![Stage { moves: None, time_ms: 1000, inc_ms: 30_000 }]), 500);
        let g = PlayGame::new(None, &[], Color::Black, Pace::Depth(7));
        assert_eq!(g.limits_held_back(t).depth, Some(7));
    }
}
