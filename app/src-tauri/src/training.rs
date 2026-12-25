//! Replay training (TRN-03) of the game in a session: guessing its moves.
//! The rules (points, hints, which moves count) are in
//! `chess_engine::training`; this keeps a training's state and its engine.
//!
//! The training follows the session's cursor, so the board, the notation
//! and the arrow keys work as always. The game itself isn't changed: wrong
//! guesses and analysed lines are kept here until the user saves them.
//!
//! **The engine** is a process of its own ([`Trainer`]), like the threat
//! search's: one thread and a small hash. While the user thinks it searches
//! the position; a guess (or another position) makes it give way after
//! [`THINK_AT_LEAST`]. Searches run outside the sessions lock.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chess_core::game::{Game, GameEditor, GameResult, NodeId};
use chess_core::notation::{san, uci};
use chess_core::position::{self, find_move, parse_uci};
use chess_core::shakmaty::{Chess, Color, Move, Position, Square};
use chess_engine::review::parse_line;
use chess_engine::training::{self as rules, Evals, FULL_POINTS, SavedGuess, Verdict};
use chess_engine::{Engine, EngineError, Limits, Score, SearchPosition, SearchResult, threat};

use crate::dto::training::{
    GuessDto, JudgedMoveDto, ReadingDto, TrainingBoardDto, TrainingDto, TrainingModeDto as Mode,
    TrainingOptionsDto, TrainingProgressDto, TrainingScoreDto, VerdictDto,
};
use crate::dto::{PvMoveDto, StepDto};
use crate::engines::{eval_dto, usable_options};
use crate::settings::EngineConfig;
use crate::view;

/// How long the engine looks at a position while the user thinks.
const THINK_MS: u64 = 2500;
/// It searches at least this long before a guess interrupts it.
const THINK_AT_LEAST: Duration = Duration::from_millis(400);
/// Per move compared: the guess and the game's.
const COMPARE_MS: u64 = 500;
/// Longest answer shown to a mistake, in plies.
const MAX_REFUTATION: usize = 5;
/// Positions whose search is kept.
const THOUGHTS_KEPT: usize = 64;

// ---- the engine --------------------------------------------------------------

/// The engine that judges guesses, shared by the commands of one training.
pub struct Trainer {
    pub name: String,
    engine: Mutex<Option<Engine>>,
    /// Commands waiting for the engine: a search that can give way does.
    waiting: AtomicU32,
    closed: AtomicBool,
    failure: Mutex<Option<String>>,
}

impl Trainer {
    /// Starts the engine (blocking: up to the handshake timeout).
    pub fn start(config: &EngineConfig) -> Result<Trainer, EngineError> {
        let mut engine = Engine::start(&config.path)?;
        for (name, value) in threat::engine_options(&config.declared, &usable_options(config)) {
            engine.set_option(&name, &value)?;
        }
        engine.new_game()?;
        Ok(Trainer {
            name: config.name.clone(),
            engine: Mutex::new(Some(engine)),
            waiting: AtomicU32::new(0),
            closed: AtomicBool::new(false),
            failure: Mutex::new(None),
        })
    }

    fn failure(&self) -> Option<String> {
        self.failure.lock().expect("trainer failure lock").clone()
    }

    /// Searches a position; None if the engine failed (now or before) or
    /// the training is over. With `yields` it stops early for another search.
    fn search(&self, at: &SearchPosition, lines: u32, ms: u64, yields: bool) -> Option<SearchResult> {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let mut slot = self.engine.lock().expect("trainer engine lock");
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        let engine = slot.as_mut()?;
        let started = Instant::now();
        let stop = || {
            self.closed.load(Ordering::SeqCst)
                || (yields && self.waiting.load(Ordering::SeqCst) > 0 && started.elapsed() >= THINK_AT_LEAST)
        };
        if self.closed.load(Ordering::SeqCst) {
            return None;
        }
        let run = |engine: &mut Engine| {
            if engine.has_option("MultiPV") {
                engine.set_option("MultiPV", &lines.to_string())?;
            }
            engine.search(at, &Limits::movetime(ms), &mut |_| {}, &stop)
        };
        match run(engine) {
            Ok(result) => Some(result),
            Err(e) => {
                log::warn!("the training engine failed: {e}");
                *self.failure.lock().expect("trainer failure lock") = Some(e.to_string());
                *slot = None;
                None
            }
        }
    }

    /// What the engine makes of the position to guess in.
    pub fn think(&self, at: &Spot, ms: u64) -> Option<Thought> {
        let result = self.search(&at.search, 2, ms, true)?;
        let depth = result.lines.first().and_then(|l| l.depth).unwrap_or(0);
        let lines: Vec<(Move, Score)> = result
            .lines
            .iter()
            .filter_map(|l| Some((parse_uci(&at.pos, l.pv.first()?)?, l.score?)))
            .collect();
        (!lines.is_empty()).then_some(Thought { lines, depth })
    }

    /// The score of `mv` for the side playing it, and the answer to it.
    fn try_move(&self, at: &Spot, mv: Move) -> Option<(Score, Vec<Move>)> {
        let mut after = at.pos.clone();
        after.play_unchecked(mv);
        if after.is_checkmate() {
            return Some((Score::Mate(1), Vec::new()));
        }
        if after.is_game_over() {
            return Some((Score::Cp(0), Vec::new()));
        }
        let mut search = at.search.clone();
        search.moves.push(uci(mv));
        let line = self.search(&search, 1, COMPARE_MS, false)?.lines.into_iter().next()?;
        // A mate counted from before the move, as the best move's is.
        let score = match line.score?.flip() {
            Score::Mate(n) if n > 0 => Score::Mate(n + 1),
            other => other,
        };
        Some((score, parse_line(&after, &line.pv, MAX_REFUTATION)))
    }

    /// Compares a guess with the game's move and the engine's.
    pub fn compare(&self, at: &Spot, thought: &Thought, yours: Move, game: Move) -> Option<Comparison> {
        let known = |mv: Move| thought.lines.iter().find(|(m, _)| *m == mv).map(|&(_, s)| s);
        let (yours_score, refutation) = match known(yours) {
            Some(s) => (s, Vec::new()),
            None => self.try_move(at, yours)?,
        };
        let game_score = if game == yours {
            yours_score
        } else {
            match known(game) {
                Some(s) => s,
                None => self.try_move(at, game)?.0,
            }
        };
        let (best, best_score) = thought.lines[0];
        // A short search of one move can beat the engine's choice: then that's the best.
        let (best, best_score) = [(yours, yours_score), (game, game_score)]
            .into_iter()
            .fold((best, best_score), |b, m| if m.1.sort_key() > b.1.sort_key() { m } else { b });
        Some(Comparison {
            evals: Evals { yours: yours_score, game: game_score, best: best_score },
            best,
            refutation,
        })
    }
}

/// A position of the game, ready to search.
#[derive(Clone)]
pub struct Spot {
    pub node: NodeId,
    pub pos: Chess,
    search: SearchPosition,
    /// Where the move before went.
    last_to: Option<Square>,
}

impl Spot {
    fn new(game: &Game, node: NodeId) -> Spot {
        let path = game.path(node);
        let moves: Vec<Move> =
            path.iter().map(|&n| game.node(n).mv.expect("non-root node has a move")).collect();
        Spot {
            node,
            pos: game.position_at(node),
            search: SearchPosition {
                fen: game.setup.as_ref().map(position::to_fen),
                moves: moves.iter().map(|&m| uci(m)).collect(),
            },
            last_to: moves.last().map(|m| m.to()),
        }
    }
}

/// The engine's best lines in a position (first moves and scores, for the
/// side to move). Never empty.
#[derive(Clone)]
pub struct Thought {
    lines: Vec<(Move, Score)>,
    depth: u32,
}

pub struct Comparison {
    evals: Evals,
    best: Move,
    refutation: Vec<Move>,
}

// ---- the training ------------------------------------------------------------

struct Try {
    mv: Move,
    verdict: Verdict,
    compared: Option<Comparison>,
}

/// A position of the game that was guessed in. The first try decides its
/// points; with none, the move was shown.
struct Guess {
    at: NodeId,
    /// The position's hash: an undo can give `at` to another move.
    key: u64,
    game_move: Move,
    points: u32,
    tactical: bool,
    tries: Vec<Try>,
}

impl Guess {
    fn first(&self) -> Option<Verdict> {
        self.tries.first().map(|t| t.verdict)
    }
}

pub struct Training {
    pub options: TrainingOptionsDto,
    pub mode: Mode,
    trainer: Option<Arc<Trainer>>,
    /// Why there's no engine, when it didn't start.
    start_error: Option<String>,
    seq: u64,
    guesses: Vec<Guess>,
    /// The guess to show: its position.
    feedback: Option<NodeId>,
    /// Moves trained, which a repertoire goes around.
    seen: HashSet<NodeId>,
    /// Moves that saving put into the game: not a repertoire's own.
    added: HashSet<NodeId>,
    /// Lines analysed, each a game set up at the position after its node.
    lines: Vec<(NodeId, Game)>,
    /// Where the analysis is: its line and the cursor there.
    scratch: Option<(usize, NodeId)>,
    /// How many hints were asked for, at which move.
    hinted: (NodeId, usize),
    /// Searches by position hash, oldest first.
    thoughts: VecDeque<(u64, Thought)>,
}

impl Drop for Training {
    /// The engine takes a moment to quit; whoever drops this may hold locks.
    fn drop(&mut self) {
        if let Some(trainer) = self.trainer.take() {
            trainer.closed.store(true, Ordering::SeqCst);
            std::thread::spawn(move || drop(trainer));
        }
    }
}

/// The side to train by default: the winner's, else White's.
pub fn default_options(game: &Game) -> TrainingOptionsDto {
    let black = game.headers.result == GameResult::BlackWins;
    TrainingOptionsDto { white: !black, black, hints: false, repertoire: false }
}

/// A guess before it's compared.
pub struct Attempt {
    pub spot: Spot,
    pub mv: Move,
    pub game_move: Move,
    /// It is the game's move (or one of the repertoire's).
    pub matches: bool,
}

/// What a move on the board turned out to be.
pub enum Played {
    /// To be compared, then recorded.
    Guess(Box<Attempt>),
    /// A move of the analysis, already played.
    Analysed,
    NeedsPromotion,
    Illegal,
}

impl Training {
    pub fn new(
        options: TrainingOptionsDto,
        trainer: Option<Arc<Trainer>>,
        start_error: Option<String>,
    ) -> Training {
        Training {
            options,
            mode: Mode::Guess,
            trainer,
            start_error,
            seq: 0,
            guesses: Vec::new(),
            feedback: None,
            seen: HashSet::new(),
            added: HashSet::new(),
            lines: Vec::new(),
            scratch: None,
            hinted: (NodeId::ROOT, 0),
            thoughts: VecDeque::new(),
        }
    }

    pub fn trainer(&self) -> Option<Arc<Trainer>> {
        self.trainer.clone()
    }

    /// Forgets the guesses and what was trained; the lines stay.
    pub fn restart(&mut self) {
        self.guesses.clear();
        self.feedback = None;
        self.seen.clear();
        self.hinted = (NodeId::ROOT, 0);
        self.leave_scratch();
        self.mode = Mode::Guess;
    }

    fn next(&self, game: &Game, at: NodeId) -> Option<NodeId> {
        rules::next_move(game, at, self.options.repertoire, &self.added, &self.seen)
    }

    fn trains(&self, side: Color) -> bool {
        if side == Color::White { self.options.white } else { self.options.black }
    }

    fn your_turn(&self, editor: &GameEditor) -> bool {
        let at = editor.cursor();
        self.mode == Mode::Guess
            && self.next(editor.game(), at).is_some()
            && self.trains(editor.game().position_at(at).turn())
    }

    fn thought(&self, key: u64) -> Option<&Thought> {
        self.thoughts.iter().find(|(k, _)| *k == key).map(|(_, t)| t)
    }

    pub fn keep_thought(&mut self, pos: &Chess, thought: Thought) {
        let key = position::hash(pos);
        self.thoughts.retain(|(k, _)| *k != key);
        self.thoughts.push_back((key, thought));
        if self.thoughts.len() > THOUGHTS_KEPT {
            self.thoughts.pop_front();
        }
    }

    /// The position to think about, if the user is to guess in it and it
    /// wasn't searched yet; else what was found.
    pub fn to_think(&self, editor: &GameEditor) -> Result<Spot, Option<Thought>> {
        if !self.your_turn(editor) {
            return Err(None);
        }
        let spot = Spot::new(editor.game(), editor.cursor());
        match self.thought(position::hash(&spot.pos)) {
            Some(t) => Err(Some(t.clone())),
            None => Ok(spot),
        }
    }

    /// Takes a move from the board: a guess, or a move of the analysis.
    pub fn play(
        &mut self,
        editor: &GameEditor,
        from: Square,
        to: Square,
        promotion: Option<chess_core::shakmaty::Role>,
    ) -> Played {
        let game = editor.game();
        let pos = match self.scratch {
            Some((i, at)) => self.lines[i].1.position_at(at),
            None if self.your_turn(editor) => game.position_at(editor.cursor()),
            None => return Played::Illegal,
        };
        if promotion.is_none() && position::is_promotion(&pos, from, to) {
            return Played::NeedsPromotion;
        }
        let Some(mv) = find_move(&pos, from, to, promotion) else { return Played::Illegal };
        if let Some((i, at)) = self.scratch {
            let line = &mut self.lines[i].1;
            let next = line.find_child(at, mv).unwrap_or_else(|| line.add_child(at, mv));
            self.scratch = Some((i, next));
            return Played::Analysed;
        }
        let at = editor.cursor();
        let own = rules::answers(game, at, self.options.repertoire, &self.added);
        let matches = own.iter().any(|&n| game.node(n).mv == Some(mv));
        let main = self.next(game, at).and_then(|n| game.node(n).mv);
        let Some(main) = main else { return Played::Illegal };
        let game_move = if matches { mv } else { main };
        Played::Guess(Box::new(Attempt { spot: Spot::new(game, at), mv, game_move, matches }))
    }

    /// Records a guess and, unless it was a mistake, plays the game's move.
    /// Nothing happens if the game moved on while it was compared.
    pub fn record(&mut self, editor: &mut GameEditor, attempt: &Attempt, compared: Option<Comparison>) {
        let at = attempt.spot.node;
        let same = editor.cursor() == at
            && self.your_turn(editor)
            && position::hash(&editor.game().position_at(at)) == position::hash(&attempt.spot.pos);
        let Some(next) = editor.game().find_child(at, attempt.game_move).filter(|_| same) else { return };
        let (verdict, points) = if attempt.matches {
            (Verdict::Game, FULL_POINTS)
        } else {
            match compared.as_ref().map(|c| rules::judge(&c.evals)) {
                Some((v, _)) if self.options.repertoire && !v.stops() => (Verdict::OffRepertoire, 0),
                Some(judged) => judged,
                None if self.options.repertoire => (Verdict::OffRepertoire, 0),
                None => (Verdict::Unjudged, 0),
            }
        };
        let guess = self.guess_at(&attempt.spot, attempt.game_move);
        if guess.tries.is_empty() {
            guess.points = points;
        }
        guess.game_move = attempt.game_move;
        guess.tries.push(Try { mv: attempt.mv, verdict, compared });
        self.feedback = Some(at);
        if !verdict.stops() {
            self.advance(editor, next);
        }
    }

    /// The guess at `spot`, newly made if there's none.
    fn guess_at(&mut self, spot: &Spot, game_move: Move) -> &mut Guess {
        let key = position::hash(&spot.pos);
        let i = match self.guesses.iter().position(|g| g.at == spot.node && g.key == key) {
            Some(i) => i,
            None => {
                let tactical = self.thought(key).is_some_and(|t| is_tactical(spot, t));
                self.guesses.push(Guess {
                    at: spot.node,
                    key,
                    game_move,
                    points: 0,
                    tactical,
                    tries: Vec::new(),
                });
                self.guesses.len() - 1
            }
        };
        &mut self.guesses[i]
    }

    fn advance(&mut self, editor: &mut GameEditor, next: NodeId) {
        self.seen.insert(next);
        editor.goto(next);
    }

    /// Shows the game's move: no points, unless it was guessed already.
    pub fn show_move(&mut self, editor: &mut GameEditor) {
        if !self.your_turn(editor) {
            return;
        }
        let at = editor.cursor();
        let Some(next) = self.next(editor.game(), at) else { return };
        let mv = editor.game().node(next).mv.expect("non-root node has a move");
        let spot = Spot::new(editor.game(), at);
        self.guess_at(&spot, mv);
        self.feedback = Some(at);
        self.advance(editor, next);
    }

    /// Plays the other side's move, if it's still to play at `node`.
    pub fn reply(&mut self, editor: &mut GameEditor, node: NodeId) {
        if editor.cursor() != node || self.mode != Mode::Guess || self.your_turn(editor) {
            return;
        }
        if let Some(next) = self.next(editor.game(), node) {
            self.advance(editor, next);
        }
    }

    /// The hints for the position on the board, and whether it's a moment
    /// where only one move will do.
    fn hints(&self, editor: &GameEditor) -> (Vec<rules::Hint>, bool) {
        let game = editor.game();
        let at = editor.cursor();
        if !self.your_turn(editor) {
            return (Vec::new(), false);
        }
        let spot = Spot::new(game, at);
        let main = self.next(game, at).and_then(|n| game.node(n).mv);
        let thought = self.thought(position::hash(&spot.pos));
        // In known theory and in a repertoire the game's move is the one to
        // find; later the best one is (it isn't always the game's).
        let follows_game = self.options.repertoire || self.theory(editor);
        let mv = if follows_game { main } else { thought.map(|t| t.lines[0].0).or(main) };
        let tactical = !follows_game && thought.is_some_and(|t| is_tactical(&spot, t));
        (mv.map(|m| rules::hints(&spot.pos, m)).unwrap_or_default(), tactical)
    }

    /// Asks for one more hint.
    pub fn ask_hint(&mut self, editor: &GameEditor) {
        let (all, tactical) = self.hints(editor);
        let shown = self.hints_shown(editor, tactical);
        self.hinted = (editor.cursor(), (shown + 1).min(all.len()));
    }

    /// How many hints show: those asked for, and one unasked with the Hints
    /// option, except in the opening and where it would spoil a tactic.
    fn hints_shown(&self, editor: &GameEditor, tactical: bool) -> usize {
        let asked = if self.hinted.0 == editor.cursor() { self.hinted.1 } else { 0 };
        let ready = self.trainer.is_none()
            || self.engine_error().is_some()
            || self.options.repertoire
            || self.thought(position::hash(&editor.game().position_at(editor.cursor()))).is_some();
        let unasked = self.options.hints && ready && !tactical && !self.theory(editor);
        asked.max(usize::from(unasked))
    }

    fn theory(&self, editor: &GameEditor) -> bool {
        rules::in_theory(editor.game(), editor.cursor(), self.options.repertoire, &self.added)
    }

    fn engine_error(&self) -> Option<String> {
        self.trainer.as_ref().and_then(|t| t.failure()).or_else(|| self.start_error.clone())
    }

    // ---- analysis and calculation -------------------------------------------

    pub fn set_mode(&mut self, editor: &GameEditor, mode: Mode) {
        self.mode = mode;
        if !matches!(mode, Mode::Analysis | Mode::Calculation) {
            self.leave_scratch();
            return;
        }
        if self.scratch.is_some() {
            return;
        }
        let at = editor.cursor();
        let pos = editor.game().position_at(at);
        let same = |(n, g): &(NodeId, Game)| *n == at && g.start_position() == pos;
        let i = self.lines.iter().position(same).unwrap_or_else(|| {
            self.lines.push((at, Game::new(Default::default(), Some(pos.clone()))));
            self.lines.len() - 1
        });
        self.scratch = Some((i, NodeId::ROOT));
    }

    fn leave_scratch(&mut self) {
        self.scratch = None;
        self.lines.retain(|(_, g)| !g.root().children.is_empty());
    }

    /// Goes to a move of the analysis.
    pub fn goto_line(&mut self, node: NodeId) {
        if let Some((i, at)) = &mut self.scratch
            && self.lines[*i].1.is_attached(node)
        {
            *at = node;
        }
    }

    pub fn step_line(&mut self, dir: StepDto) {
        let Some((i, at)) = self.scratch else { return };
        let line = &self.lines[i].1;
        let to = match dir {
            StepDto::Forward => line.node(at).children.first().copied().unwrap_or(at),
            StepDto::Back => line.node(at).parent.unwrap_or(at),
            StepDto::Start => NodeId::ROOT,
            StepDto::End => line.line_end(at),
        };
        self.scratch = Some((i, to));
    }

    /// Deletes the analysis move at the cursor and what follows it.
    pub fn delete_line(&mut self) {
        let Some((i, at)) = self.scratch else { return };
        let line = &mut self.lines[i].1;
        let Some(parent) = line.node(at).parent else { return };
        line.node_mut(parent).children.retain(|&c| c != at);
        self.scratch = Some((i, parent));
    }

    /// The position moves are entered in, while analysing.
    pub fn scratch_position(&self) -> Option<Chess> {
        self.scratch.map(|(i, at)| self.lines[i].1.position_at(at))
    }

    // ---- saving --------------------------------------------------------------

    fn to_save(&self, game: &Game) -> Vec<SavedGuess> {
        let valid = |g: &&Guess| game.is_attached(g.at) && position::hash(&game.position_at(g.at)) == g.key;
        let mut out = Vec::new();
        for g in self.guesses.iter().filter(valid) {
            let pos = game.position_at(g.at);
            for t in g.tries.iter().filter(|t| t.verdict != Verdict::Game) {
                let evals = t.compared.as_ref().map(|c| &c.evals);
                let best = t.compared.as_ref().map(|c| c.best).filter(|&b| b != t.mv);
                let refutation = match &t.compared {
                    Some(c) if t.verdict.stops() => c.refutation.clone(),
                    _ => Vec::new(),
                };
                let comment = rules::saved_comment(&pos, evals, best);
                out.push(SavedGuess { at: g.at, mv: t.mv, verdict: t.verdict, refutation, comment });
            }
        }
        out
    }

    /// Puts the wrong guesses and the analysed lines into the game as
    /// variations, as one undo step.
    pub fn save(&mut self, editor: &mut GameEditor) {
        let guesses = self.to_save(editor.game());
        let mut added = Vec::new();
        editor.edit_with(|game| {
            added = rules::save_into(game, &guesses, &self.lines);
            !added.is_empty()
        });
        self.added.extend(added);
    }

    // ---- the page's view -----------------------------------------------------

    /// After an undo, moves this knows of may be gone from the game.
    fn prune(&mut self, game: &Game) {
        self.added.retain(|&n| game.is_attached(n));
        self.seen.retain(|&n| game.is_attached(n));
    }

    fn score(&self) -> TrainingScoreDto {
        let mut s = TrainingScoreDto::default();
        for g in self.guesses.iter().filter(|g| g.first() != Some(Verdict::Unjudged)) {
            s.moves += 1;
            s.points += g.points;
            s.max += FULL_POINTS;
            s.found += u32::from(g.first() == Some(Verdict::Game));
            s.tactical += u32::from(g.tactical);
            s.tactical_found += u32::from(g.tactical && g.points == FULL_POINTS);
            let losing = g.tries.iter().any(|t| {
                t.compared.as_ref().is_some_and(|c| rules::is_losing(c.evals.best, c.evals.yours))
                    && t.verdict != Verdict::Game
            });
            s.losing += u32::from(losing);
        }
        s
    }

    fn guess_dto(&self, game: &Game, g: &Guess, which: Option<&Try>, hide: bool) -> Option<GuessDto> {
        if !game.is_attached(g.at) {
            return None;
        }
        let pos = game.position_at(g.at);
        if position::hash(&pos) != g.key {
            return None;
        }
        let white = pos.turn() == Color::White;
        let judged = |mv: Move, score: Option<Score>| JudgedMoveDto {
            san: san(&pos, mv),
            uci: uci(mv),
            eval: score.map(|s| eval_dto(s.for_white(white))),
        };
        let compared = which.and_then(|t| t.compared.as_ref());
        let refutation = match (which, compared) {
            (Some(t), Some(c)) if t.verdict.stops() => {
                let mut after = pos.clone();
                after.play_unchecked(t.mv);
                pv_dto(after, &c.refutation)
            }
            _ => Vec::new(),
        };
        Some(GuessDto {
            node: g.at.0,
            move_number: pos.fullmoves().get(),
            white,
            verdict: which.map_or(VerdictDto::Shown, |t| verdict_dto(t.verdict)),
            points: g.points,
            yours: which.map(|t| judged(t.mv, compared.map(|c| c.evals.yours))),
            game: (!hide).then(|| judged(g.game_move, compared.map(|c| c.evals.game))),
            best: compared.filter(|_| !hide).map(|c| judged(c.best, Some(c.evals.best))),
            refutation,
        })
    }

    /// The board while analysing.
    fn board(&self) -> Option<TrainingBoardDto> {
        let (i, at) = self.scratch?;
        let line = &self.lines[i].1;
        let pos = line.position_at(at);
        let frozen = self.mode == Mode::Calculation;
        let shown = if frozen { line.start_position() } else { pos.clone() };
        Some(TrainingBoardDto {
            fen: position::to_fen(&shown),
            turn: view::color_name(pos.turn()).into(),
            dests: view::dests(&pos),
            last_move: if frozen { None } else { line.node(at).mv.and_then(view::move_squares) },
            check: shown.is_check(),
            frozen,
            real_fen: position::to_fen(&pos),
        })
    }

    pub fn dto(&mut self, session: u32, editor: &GameEditor) -> TrainingDto {
        let game = editor.game();
        self.prune(game);
        self.seq += 1;
        let at = editor.cursor();
        let pos = game.position_at(at);
        let your_turn = self.your_turn(editor);
        let next = self.next(game, at);
        let retry = your_turn
            && self.feedback == Some(at)
            && self
                .guesses
                .iter()
                .find(|g| g.at == at)
                .is_some_and(|g| g.tries.last().is_some_and(|t| t.verdict.stops()));
        let thought = self.thought(position::hash(&pos)).cloned();
        let (hints, tactical) = self.hints(editor);
        let shown = self.hints_shown(editor, tactical).min(hints.len());
        let node = game.node(at);
        let reading = (self.mode == Mode::Read).then_some(node.mv).flatten().map(|mv| {
            let before = game.position_at(node.parent.expect("a move has a parent"));
            ReadingDto {
                san: san(&before, mv),
                move_number: before.fullmoves().get(),
                white: before.turn() == Color::White,
                nags: node.nags.iter().map(|n| n.0).collect(),
                comment_before: node.comment_before.clone(),
                comment_after: node.comment_after.clone(),
            }
        });
        let (lines, line_cursor) = match self.scratch {
            Some((i, at)) => (view::notation(&self.lines[i].1).moves, at.0),
            None => (Vec::new(), 0),
        };
        let progress = self.options.repertoire.then(|| {
            let (seen, total) = rules::progress(game, &self.added, &self.seen);
            TrainingProgressDto { seen: seen as u32, total: total as u32 }
        });
        let radar = rules::radar(game, at, self.options.repertoire, &self.added, &self.seen);
        TrainingDto {
            seq: self.seq,
            session,
            options: self.options,
            mode: self.mode,
            cursor: at.0,
            fen: position::to_fen(&pos),
            your_turn,
            finished: self.mode == Mode::Guess && next.is_none(),
            retry,
            in_theory: self.theory(editor),
            engine: self.trainer.as_ref().filter(|t| t.failure().is_none()).map(|t| t.name.clone()),
            engine_error: self.engine_error(),
            eval: thought.as_ref().map(|t| eval_dto(t.lines[0].1.for_white(pos.turn() == Color::White))),
            depth: thought.as_ref().map(|t| t.depth),
            feedback: self
                .feedback
                .and_then(|n| self.guesses.iter().find(|g| g.at == n))
                .and_then(|g| self.guess_dto(game, g, g.tries.last(), retry)),
            guesses: self
                .guesses
                .iter()
                .filter(|g| !(retry && g.at == at))
                .filter_map(|g| self.guess_dto(game, g, g.tries.first(), false))
                .collect(),
            score: self.score(),
            hint_squares: hints[..shown].iter().filter_map(|h| h.square).map(|s| s.to_string()).collect(),
            more_hints: shown < hints.len(),
            hints: hints.into_iter().take(shown).map(|h| h.text).collect(),
            tactical_moment: tactical,
            radar: radar.map(|p| position::to_fen(&p)),
            progress,
            board: self.board(),
            lines,
            line_cursor,
            reading,
            can_save: self.lines.iter().any(|(_, g)| !g.root().children.is_empty())
                || self.guesses.iter().flat_map(|g| &g.tries).any(|t| t.verdict != Verdict::Game),
        }
    }
}

fn is_tactical(spot: &Spot, t: &Thought) -> bool {
    let (best, score) = t.lines[0];
    rules::is_tactical(&spot.pos, best, score, t.lines.get(1).map(|l| l.1), spot.last_to)
}

fn verdict_dto(v: Verdict) -> VerdictDto {
    match v {
        Verdict::Game => VerdictDto::Game,
        Verdict::Good => VerdictDto::Good,
        Verdict::Inaccurate => VerdictDto::Inaccurate,
        Verdict::OffRepertoire => VerdictDto::OffRepertoire,
        Verdict::Unjudged => VerdictDto::Unjudged,
        Verdict::Mistake => VerdictDto::Mistake,
        Verdict::Blunder => VerdictDto::Blunder,
    }
}

fn pv_dto(mut pos: Chess, moves: &[Move]) -> Vec<PvMoveDto> {
    let mut out = Vec::with_capacity(moves.len());
    for &mv in moves {
        out.push(PvMoveDto {
            uci: uci(mv),
            san: san(&pos, mv),
            move_number: pos.fullmoves().get(),
            white: pos.turn() == Color::White,
        });
        pos.play_unchecked(mv);
    }
    out
}

/// The engine's part of a guess: thinks about the position if it hasn't
/// yet, then compares. None without a working engine.
pub fn compare(
    trainer: Option<&Trainer>,
    attempt: &Attempt,
    thought: Option<Thought>,
) -> (Option<Thought>, Option<Comparison>) {
    let Some(trainer) = trainer else { return (None, None) };
    let Some(thought) = thought.or_else(|| trainer.think(&attempt.spot, COMPARE_MS)) else {
        return (None, None);
    };
    let compared = trainer.compare(&attempt.spot, &thought, attempt.mv, attempt.game_move);
    (Some(thought), compared)
}

/// The search while the user thinks.
pub fn think(trainer: &Trainer, spot: &Spot) -> Option<Thought> {
    trainer.think(spot, THINK_MS)
}
