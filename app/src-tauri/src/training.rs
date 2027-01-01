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

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chess_core::game::{Game, GameEditor, GameResult, NodeId};
use chess_core::notation::{san, uci};
use chess_core::position::{self, find_move};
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
/// An engine that takes this much longer than asked for is stopped, and has
/// failed if it doesn't stop.
const OVERTIME: Duration = Duration::from_secs(5);
/// The engine stays this long after the last training, for the next game's.
const LINGER: Duration = Duration::from_secs(5);
/// Positions whose search is kept.
const THOUGHTS_KEPT: usize = 64;

// ---- the engine --------------------------------------------------------------

/// The engine that judges guesses. The trainings of all games share one
/// (`AppState::trainer`), as a training starts by itself with every game
/// opened beside the tab. It quits soon after the last of them ([`LINGER`]).
pub struct Trainer {
    pub config: EngineConfig,
    engine: Mutex<Option<Engine>>,
    /// Commands waiting for the engine: a search that can give way does.
    waiting: AtomicU32,
    failure: Mutex<Option<String>>,
}

impl Trainer {
    /// Starts the engine (blocking until it has loaded, unless `cancelled`).
    pub fn start(config: &EngineConfig, cancelled: &dyn Fn() -> bool) -> Result<Trainer, EngineError> {
        let mut engine = Engine::start_unless(&config.path, cancelled)?;
        for (name, value) in threat::engine_options(&config.declared, &usable_options(config)) {
            engine.set_option(&name, &value)?;
        }
        engine.new_game_unless(cancelled)?;
        Ok(Trainer {
            config: config.clone(),
            engine: Mutex::new(Some(engine)),
            waiting: AtomicU32::new(0),
            failure: Mutex::new(None),
        })
    }

    pub fn failure(&self) -> Option<String> {
        self.failure.lock().expect("trainer failure lock").clone()
    }

    #[cfg(test)]
    pub fn fail(&self, why: &str) {
        *self.failure.lock().expect("trainer failure lock") = Some(why.to_owned());
    }

    /// Searches a position; None if the engine failed (now or before). With `yields` it stops early for another search.
    pub(crate) fn search(
        &self,
        at: &SearchPosition,
        lines: u32,
        ms: u64,
        yields: bool,
    ) -> Option<SearchResult> {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let mut slot = self.engine.lock().expect("trainer engine lock");
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        let engine = slot.as_mut()?;
        let started = Instant::now();
        let longest = Duration::from_millis(ms) + OVERTIME;
        let stop = || {
            let wanted = yields && self.waiting.load(Ordering::SeqCst) > 0;
            (wanted && started.elapsed() >= THINK_AT_LEAST) || started.elapsed() >= longest
        };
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
        let lines: Vec<Line> = result
            .lines
            .iter()
            .filter_map(|l| {
                let mut moves = parse_line(&at.pos, &l.pv, MAX_REFUTATION + 1);
                let score = l.score?;
                (!moves.is_empty()).then(|| Line { mv: moves.remove(0), score, answer: moves })
            })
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
        let known = |mv: Move| thought.lines.iter().find(|l| l.mv == mv);
        let (yours_score, refutation) = match known(yours) {
            Some(l) => (l.score, l.answer.clone()),
            None => self.try_move(at, yours)?,
        };
        let game_score = if game == yours {
            yours_score
        } else {
            match known(game) {
                Some(l) => l.score,
                None => self.try_move(at, game)?.0,
            }
        };
        let (best, best_score) = (thought.lines[0].mv, thought.lines[0].score);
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

/// One of the engine's lines: its first move, the score for the side
/// playing it, and what follows.
#[derive(Clone)]
struct Line {
    mv: Move,
    score: Score,
    answer: Vec<Move>,
}

/// The engine's best lines in a position. Never empty.
#[derive(Clone)]
pub struct Thought {
    lines: Vec<Line>,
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
/// points, unless the move was shown before it.
struct Guess {
    at: NodeId,
    /// The position's hash: an undo can give `at` to another move.
    key: u64,
    game_move: Move,
    points: u32,
    tactical: bool,
    tries: Vec<Try>,
    /// The right move was shown, and whether that was before any try.
    shown: bool,
    shown_first: bool,
}

impl Guess {
    /// The try that counts.
    fn first(&self) -> Option<&Try> {
        self.tries.first().filter(|_| !self.shown_first)
    }

    /// Another try is due: the right move isn't known yet, so nothing may
    /// say it, wherever the board is meanwhile.
    fn open(&self) -> bool {
        !self.shown && self.tries.last().is_some_and(|t| t.verdict.stops())
    }
}

/// Moves of the game to remember by id. An undo takes some away and a redo
/// brings them back; another edit gives their ids to other moves. So each
/// goes with the position after it, and only those that still match count.
#[derive(Default)]
struct Moves {
    known: HashMap<NodeId, u64>,
    live: HashSet<NodeId>,
}

impl Moves {
    fn insert(&mut self, game: &Game, id: NodeId) {
        self.known.insert(id, position::hash(&game.position_at(id)));
        self.live.insert(id);
    }

    fn sync(&mut self, game: &Game) {
        let here = |id: NodeId| game.is_attached(id).then(|| position::hash(&game.position_at(id)));
        self.live =
            self.known.iter().filter(|&(&id, &key)| here(id) == Some(key)).map(|(&id, _)| id).collect();
    }

    /// Forgets the moves that are gone, once no redo can bring them back.
    fn forget_gone(&mut self) {
        self.known.retain(|id, _| self.live.contains(id));
    }
}

/// Numbers trainings, and their states across all of them: a game replaced
/// in its tab gets a new training, whose states are newer than the old one's.
static NEXT_TRAINING: AtomicU64 = AtomicU64::new(1);
static NEXT_STATE: AtomicU64 = AtomicU64::new(1);

pub struct Training {
    /// Tells it from another training of the same session.
    pub id: u64,
    pub options: TrainingOptionsDto,
    pub mode: Mode,
    /// The engine that `trainer` or `start_error` came from.
    config: Option<EngineConfig>,
    trainer: Option<Arc<Trainer>>,
    /// Why there's no engine, when it didn't start.
    start_error: Option<String>,
    guesses: Vec<Guess>,
    /// The guess to show: its position.
    feedback: Option<NodeId>,
    /// Moves trained, which a repertoire goes around.
    seen: Moves,
    /// Moves that saving put into the game: not its own.
    added: Moves,
    /// The game's revision that those two were last checked against.
    synced: Option<u64>,
    /// There's something new to save.
    unsaved: bool,
    /// The game's revision after the last save: an older one is an undo.
    saved_at: Option<u64>,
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
    /// The next game may want the engine, and it takes a moment to quit;
    /// whoever drops this may hold locks.
    fn drop(&mut self) {
        if let Some(trainer) = self.trainer.take() {
            std::thread::spawn(move || {
                std::thread::sleep(LINGER);
                drop(trainer);
            });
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
        config: Option<EngineConfig>,
        trainer: Option<Arc<Trainer>>,
        start_error: Option<String>,
    ) -> Training {
        Training {
            id: NEXT_TRAINING.fetch_add(1, Ordering::Relaxed),
            options,
            mode: Mode::Guess,
            config,
            trainer,
            start_error,
            guesses: Vec::new(),
            feedback: None,
            seen: Moves::default(),
            added: Moves::default(),
            synced: None,
            unsaved: false,
            saved_at: None,
            lines: Vec::new(),
            scratch: None,
            hinted: (NodeId::ROOT, 0),
            thoughts: VecDeque::new(),
        }
    }

    pub fn trainer(&self) -> Option<Arc<Trainer>> {
        self.trainer.clone()
    }

    /// Whether to get the engine again: another one is preferred now (or its
    /// options changed), or with `retry`, this one failed.
    pub fn wants_engine(&self, preferred: Option<&EngineConfig>, retry: bool) -> bool {
        self.config.as_ref() != preferred || (retry && self.engine_error().is_some())
    }

    /// Goes on with another engine. What the old one thought goes, so that
    /// moves are compared by one engine.
    pub fn set_engine(
        &mut self,
        config: Option<EngineConfig>,
        trainer: Option<Arc<Trainer>>,
        start_error: Option<String>,
    ) {
        let old = std::mem::replace(&mut self.trainer, trainer);
        std::thread::spawn(move || drop(old));
        self.config = config;
        self.start_error = start_error;
        self.thoughts.clear();
    }

    /// Catches up with changes to the game since the last call.
    fn sync(&mut self, editor: &GameEditor) {
        if self.synced == Some(editor.revision()) {
            return;
        }
        self.synced = Some(editor.revision());
        self.seen.sync(editor.game());
        self.added.sync(editor.game());
        // Undone, or deleted: they can be saved again.
        if self.added.live.len() < self.added.known.len()
            || self.saved_at.is_some_and(|saved| editor.revision() < saved)
        {
            self.unsaved = true;
        }
    }

    /// Forgets the guesses and what was trained; the lines stay.
    pub fn restart(&mut self) {
        self.guesses.clear();
        self.feedback = None;
        self.seen = Moves::default();
        self.hinted = (NodeId::ROOT, 0);
        self.leave_scratch();
        self.mode = Mode::Guess;
    }

    fn next(&self, game: &Game, at: NodeId) -> Option<NodeId> {
        rules::next_move(game, at, self.options.repertoire, &self.added.live, &self.seen.live)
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
    pub fn next_thought(&mut self, editor: &GameEditor) -> Result<Spot, Option<Thought>> {
        self.sync(editor);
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
        self.sync(editor);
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
            let next = line.find_child(at, mv).unwrap_or_else(|| {
                self.unsaved = true;
                line.add_child(at, mv)
            });
            self.scratch = Some((i, next));
            return Played::Analysed;
        }
        let at = editor.cursor();
        let own = rules::answers(game, at, self.options.repertoire, &self.added.live);
        let matches = own.iter().any(|&n| game.node(n).mv == Some(mv));
        let main = self.next(game, at).and_then(|n| game.node(n).mv);
        let Some(main) = main else { return Played::Illegal };
        let game_move = if matches { mv } else { main };
        Played::Guess(Box::new(Attempt { spot: Spot::new(game, at), mv, game_move, matches }))
    }

    /// Records a guess and plays the game's move, unless it's to be tried again.
    /// Nothing happens if the game moved on while it was compared.
    pub fn record(&mut self, editor: &mut GameEditor, attempt: &Attempt, compared: Option<Comparison>) {
        self.sync(editor);
        let at = attempt.spot.node;
        let same = editor.cursor() == at
            && self.your_turn(editor)
            && position::hash(&editor.game().position_at(at)) == position::hash(&attempt.spot.pos);
        let Some(next) = editor.game().find_child(at, attempt.game_move).filter(|_| same) else { return };
        let (verdict, points) = if attempt.matches {
            (Verdict::Game, FULL_POINTS)
        } else {
            match compared.as_ref().map(|c| rules::judge(&c.evals)) {
                Some((v, _)) if self.options.repertoire && !v.is_mistake() => (Verdict::OffRepertoire, 0),
                Some(judged) => judged,
                None if self.options.repertoire => (Verdict::OffRepertoire, 0),
                None => (Verdict::Unjudged, 0),
            }
        };
        let guess = self.guess_at(&attempt.spot, attempt.game_move);
        if guess.tries.is_empty() && !guess.shown_first {
            guess.points = points;
        }
        guess.game_move = attempt.game_move;
        guess.tries.push(Try { mv: attempt.mv, verdict, compared });
        self.feedback = Some(at);
        self.unsaved |= verdict != Verdict::Game;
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
                    shown: false,
                    shown_first: false,
                });
                self.guesses.len() - 1
            }
        };
        &mut self.guesses[i]
    }

    fn advance(&mut self, editor: &mut GameEditor, next: NodeId) {
        self.seen.insert(editor.game(), next);
        editor.goto(next);
    }

    /// Shows the game's move: no points, unless it was guessed already.
    pub fn show_move(&mut self, editor: &mut GameEditor) {
        self.sync(editor);
        if !self.your_turn(editor) {
            return;
        }
        let at = editor.cursor();
        let Some(next) = self.next(editor.game(), at) else { return };
        let mv = editor.game().node(next).mv.expect("non-root node has a move");
        let spot = Spot::new(editor.game(), at);
        let guess = self.guess_at(&spot, mv);
        guess.shown = true;
        guess.shown_first |= guess.tries.is_empty();
        guess.game_move = mv;
        self.feedback = Some(at);
        self.advance(editor, next);
    }

    /// Plays the other side's move, if it's still to play at `node`.
    pub fn reply(&mut self, editor: &mut GameEditor, node: NodeId) {
        self.sync(editor);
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
        let mv = if follows_game { main } else { thought.map(|t| t.lines[0].mv).or(main) };
        let tactical = !follows_game && thought.is_some_and(|t| is_tactical(&spot, t));
        (mv.map(|m| rules::hints(&spot.pos, m)).unwrap_or_default(), tactical)
    }

    /// Asks for one more hint.
    pub fn ask_hint(&mut self, editor: &GameEditor) {
        self.sync(editor);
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
        rules::in_theory(editor.game(), editor.cursor(), self.options.repertoire, &self.added.live)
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
                    Some(c) if t.verdict.is_mistake() => c.refutation.clone(),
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
        self.sync(editor);
        let guesses = self.to_save(editor.game());
        let mut saved = rules::Saved::default();
        editor.edit_with(|game| {
            saved = rules::save_into(game, &guesses, &self.lines, &self.added.live);
            saved.changed
        });
        if saved.changed {
            // Nothing can be redone after this edit.
            self.seen.forget_gone();
            self.added.forget_gone();
        }
        for id in saved.added {
            self.added.insert(editor.game(), id);
        }
        self.sync(editor);
        self.unsaved = false;
        self.saved_at = Some(editor.revision());
    }

    // ---- the page's view -----------------------------------------------------

    fn score(&self) -> TrainingScoreDto {
        let mut s = TrainingScoreDto::default();
        for g in self.guesses.iter().filter(|g| g.first().is_none_or(|t| t.verdict != Verdict::Unjudged)) {
            s.moves += 1;
            s.points += g.points;
            s.max += FULL_POINTS;
            s.found += u32::from(g.first().is_some_and(|t| t.verdict == Verdict::Game));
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

    fn guess_dto(&self, game: &Game, g: &Guess, which: Option<&Try>) -> Option<GuessDto> {
        if !game.is_attached(g.at) {
            return None;
        }
        let pos = game.position_at(g.at);
        if position::hash(&pos) != g.key {
            return None;
        }
        let hide = g.open();
        let white = pos.turn() == Color::White;
        let judged = |mv: Move, score: Option<Score>| JudgedMoveDto {
            san: san(&pos, mv),
            uci: uci(mv),
            eval: score.map(|s| eval_dto(s.for_white(white))),
        };
        let compared = which.and_then(|t| t.compared.as_ref());
        let refutation = match (which, compared) {
            (Some(t), Some(c)) if t.verdict.is_mistake() => {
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
        self.sync(editor);
        let game = editor.game();
        let at = editor.cursor();
        let pos = game.position_at(at);
        let your_turn = self.your_turn(editor);
        let next = self.next(game, at);
        // The last guess, if its position is still in the game.
        let last = self.feedback.filter(|&n| game.is_attached(n)).and_then(|n| {
            let key = position::hash(&game.position_at(n));
            self.guesses.iter().find(|g| g.at == n && g.key == key)
        });
        let retry = your_turn && last.is_some_and(|g| g.at == at && g.open());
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
            let (seen, total) = rules::progress(game, &self.added.live, &self.seen.live);
            TrainingProgressDto { seen: seen as u32, total: total as u32 }
        });
        let radar = rules::radar(game, at, self.options.repertoire, &self.added.live, &self.seen.live);
        TrainingDto {
            seq: NEXT_STATE.fetch_add(1, Ordering::Relaxed),
            session,
            options: self.options,
            mode: self.mode,
            cursor: at.0,
            fen: position::to_fen(&pos),
            your_turn,
            finished: self.mode == Mode::Guess && next.is_none(),
            retry,
            in_theory: self.theory(editor),
            engine: self.trainer.as_ref().filter(|t| t.failure().is_none()).map(|t| t.config.name.clone()),
            engine_error: self.engine_error(),
            eval: thought.as_ref().map(|t| eval_dto(t.lines[0].score.for_white(pos.turn() == Color::White))),
            depth: thought.as_ref().map(|t| t.depth),
            feedback: last.and_then(|g| self.guess_dto(game, g, g.tries.last())),
            guesses: self
                .guesses
                .iter()
                .filter(|g| !(retry && g.at == at))
                .filter_map(|g| self.guess_dto(game, g, g.first()))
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
            can_save: self.unsaved
                && (self.lines.iter().any(|(_, g)| !g.root().children.is_empty())
                    || self.guesses.iter().flat_map(|g| &g.tries).any(|t| t.verdict != Verdict::Game)),
        }
    }
}

fn is_tactical(spot: &Spot, t: &Thought) -> bool {
    let best = &t.lines[0];
    rules::is_tactical(&spot.pos, best.mv, best.score, t.lines.get(1).map(|l| l.score), spot.last_to)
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
