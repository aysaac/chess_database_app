//! Blunder check (ANL-01): evaluates every main-line position, judges each
//! move by how much it lowered the mover's winning chances, and annotates
//! the game with evaluations (`[%eval]`, GAME-12), `?!`/`?`/`??` and the
//! engine's better line.
//!
//! Thresholds follow Lichess: a drop in winning chances (on a −1…+1 scale)
//! of 0.1 is an inaccuracy, 0.2 a mistake and 0.3 a blunder.

use chess_core::game::{Game, Nag, NodeId};
use chess_core::notation::uci;
use chess_core::position::{self, parse_uci};
use chess_core::shakmaty::{Chess, Color, Move, Position};

use crate::engine::{Engine, Limits, SearchPosition};
use crate::{EngineError, Score};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Judgement {
    Inaccuracy,
    Mistake,
    Blunder,
}

impl Judgement {
    pub fn nag(self) -> Nag {
        match self {
            Judgement::Inaccuracy => Nag(6),
            Judgement::Mistake => Nag(2),
            Judgement::Blunder => Nag(4),
        }
    }

    fn from_drop(drop: f64) -> Option<Judgement> {
        if drop >= 0.3 {
            Some(Judgement::Blunder)
        } else if drop >= 0.2 {
            Some(Judgement::Mistake)
        } else if drop >= 0.1 {
            Some(Judgement::Inaccuracy)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveReview {
    pub node: NodeId,
    pub mv: Move,
    /// Evaluation after the move, from White's point of view.
    pub eval: Score,
    pub depth: u32,
    pub judgement: Option<Judgement>,
    /// For judged moves: the engine's line from the position before the
    /// move, and its evaluation (White's point of view).
    pub better: Option<(Vec<Move>, Score)>,
}

#[derive(Debug, Clone)]
pub struct ReviewSettings {
    /// Search limits per position.
    pub limits: Limits,
    /// Longest better line added, in plies.
    pub max_line: usize,
}

impl Default for ReviewSettings {
    fn default() -> Self {
        ReviewSettings { limits: Limits::movetime(500), max_line: 8 }
    }
}

/// Winning chances on a −1…+1 scale.
pub(crate) fn chances(score: Score) -> f64 {
    2.0 * score.win_chance() - 1.0
}

struct Eval {
    /// Side to move's point of view.
    score: Score,
    depth: u32,
    pv: Vec<String>,
}

/// Evaluates the main line of `game`. `progress(done, total)` is called
/// after each position; `cancelled` aborts with [`EngineError::Cancelled`].
pub fn review_game(
    game: &Game,
    engine: &mut Engine,
    settings: &ReviewSettings,
    progress: &mut dyn FnMut(usize, usize),
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<MoveReview>, EngineError> {
    let mut review = GameReview::new(game);
    review.run(engine, settings, progress, cancelled)?;
    Ok(review.finish(settings))
}

/// The main line's moves, in order.
fn main_line(game: &Game) -> Vec<NodeId> {
    let mut nodes = Vec::new();
    let mut cur = NodeId::ROOT;
    while let Some(&next) = game.node(cur).children.first() {
        nodes.push(next);
        cur = next;
    }
    nodes
}

/// Whether every main-line move has an evaluation (`[%eval]`, GAME-12)
/// already, so a batch analysis (ANL-03) can skip the game. A last move that
/// ends the game may lack one, as Lichess leaves it out after a mate. False
/// for a game without moves.
pub fn is_evaluated(game: &Game) -> bool {
    let nodes = main_line(game);
    let Some((&last, before)) = nodes.split_last() else { return false };
    let has_eval = |n: NodeId| {
        game.node(n).commands.iter().any(|(name, v)| name == "eval" && Score::parse_pgn_eval(v).is_some())
    };
    before.iter().all(|&n| has_eval(n)) && (has_eval(last) || game.position_at(last).is_game_over())
}

/// A game's review under way. It can stop at any position (`cancelled`) and
/// go on later from there, with the same engine or another one: the batch
/// analysis (ANL-03) gives way to the interactive one like that.
pub struct GameReview {
    nodes: Vec<(NodeId, Move)>,
    fen: Option<String>,
    /// The position before each move, and the last one.
    positions: Vec<Chess>,
    /// Of the positions searched so far.
    evals: Vec<Eval>,
}

impl GameReview {
    pub fn new(game: &Game) -> GameReview {
        let nodes: Vec<(NodeId, Move)> = main_line(game)
            .into_iter()
            .map(|n| (n, game.node(n).mv.expect("non-root node has a move")))
            .collect();
        let mut positions: Vec<Chess> = vec![game.start_position()];
        for &(_, mv) in &nodes {
            let mut p = positions.last().expect("non-empty").clone();
            p.play_unchecked(mv);
            positions.push(p);
        }
        GameReview { nodes, fen: game.setup.as_ref().map(position::to_fen), positions, evals: Vec::new() }
    }

    /// Searches the positions not searched yet. `progress(done, total)` is
    /// called after each; `cancelled` stops with [`EngineError::Cancelled`],
    /// keeping those done: the next run starts at the one it interrupted.
    pub fn run(
        &mut self,
        engine: &mut Engine,
        settings: &ReviewSettings,
        progress: &mut dyn FnMut(usize, usize),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), EngineError> {
        if self.evals.is_empty() {
            engine.new_game()?;
        }
        let total = self.positions.len();
        for i in self.evals.len()..total {
            if cancelled() {
                return Err(EngineError::Cancelled);
            }
            let pos = &self.positions[i];
            let eval = if pos.is_checkmate() {
                Eval { score: Score::Mate(0), depth: 0, pv: Vec::new() }
            } else if pos.is_game_over() {
                Eval { score: Score::Cp(0), depth: 0, pv: Vec::new() }
            } else {
                let search_pos = SearchPosition {
                    fen: self.fen.clone(),
                    moves: self.nodes[..i].iter().map(|&(_, mv)| uci(mv)).collect(),
                };
                let result = engine.search(&search_pos, &settings.limits, &mut |_| {}, cancelled)?;
                if cancelled() {
                    return Err(EngineError::Cancelled);
                }
                match result.lines.into_iter().next() {
                    Some(line) => Eval {
                        score: line.score.unwrap_or(Score::Cp(0)),
                        depth: line.depth.unwrap_or(0),
                        pv: line.pv,
                    },
                    None => Eval { score: Score::Cp(0), depth: 0, pv: result.best.into_iter().collect() },
                }
            };
            self.evals.push(eval);
            progress(i + 1, total);
        }
        Ok(())
    }

    /// The moves whose position before and after were searched, judged.
    pub fn finish(&self, settings: &ReviewSettings) -> Vec<MoveReview> {
        let mut out = Vec::with_capacity(self.nodes.len());
        for (i, (&(node, mv), evals)) in self.nodes.iter().zip(self.evals.windows(2)).enumerate() {
            let before_pos = &self.positions[i];
            let white_moved = before_pos.turn() == Color::White;
            let (before, after) = (&evals[0], &evals[1]);
            // Both from the mover's point of view.
            let before_score = before.score;
            let after_score = after.score.flip();
            let played_best = before.pv.first().is_some_and(|b| *b == uci(mv));
            let judgement = if played_best {
                None
            } else {
                Judgement::from_drop(chances(before_score) - chances(after_score))
            };
            let better = judgement.and_then(|_| {
                let line = parse_line(before_pos, &before.pv, settings.max_line);
                (!line.is_empty()).then(|| (line, before_score.for_white(white_moved)))
            });
            out.push(MoveReview {
                node,
                mv,
                eval: after_score.for_white(white_moved),
                depth: after.depth,
                judgement,
                better,
            });
        }
        out
    }
}

/// UCI moves as legal moves from `pos`, stopping at the first illegal one.
pub fn parse_line(pos: &Chess, uci_moves: &[String], max: usize) -> Vec<Move> {
    let mut pos = pos.clone();
    let mut out = Vec::new();
    for u in uci_moves.iter().take(max) {
        let Some(m) = parse_uci(&pos, u) else { break };
        pos.play_unchecked(m);
        out.push(m);
    }
    out
}

/// Evaluation comment in ChessBase style: `+0.35/22`.
pub fn eval_comment(score: Score, depth: u32) -> String {
    if depth > 0 { format!("{}/{depth}", score.display()) } else { score.display() }
}

/// Position assessment symbol for an evaluation (White's point of view):
/// `=`, `⩲`/`⩱`, `±`/`∓`, `+−`/`−+`.
pub fn assessment_nag(score: Score) -> Nag {
    let cp = match score {
        Score::Mate(n) if n > 0 => 10_000,
        Score::Mate(_) => -10_000,
        Score::Cp(cp) => cp,
    };
    match cp {
        ..=-300 => Nag(19),
        -299..=-100 => Nag(17),
        -99..=-40 => Nag(15),
        -39..=39 => Nag(10),
        40..=99 => Nag(14),
        100..=299 => Nag(16),
        _ => Nag(18),
    }
}

/// Writes the review into `game`: `[%eval]` on every reviewed move, the
/// judgement symbol, and the better line as a variation ending with its
/// evaluation. Moves that changed since the review are skipped. Returns
/// whether anything changed.
pub fn apply_review(game: &mut Game, reviews: &[MoveReview]) -> bool {
    apply(game, reviews, |_| true)
}

/// Writes the review into `game` as a batch analysis (ANL-03) does, over many
/// games nobody looks at: `[%eval]` on every reviewed move and, with `marks`,
/// the judgement symbol and better line of [`apply_review`], but only on
/// moves without a `!`, `?` or the like. Those may be an annotator's, and
/// there's no undo. Returns whether anything changed.
pub fn apply_batch_review(game: &mut Game, reviews: &[MoveReview], marks: bool) -> bool {
    apply(game, reviews, |nags| marks && !nags.iter().any(is_move_mark))
}

/// `!`, `?`, `!!`, `??`, `!?` and `?!`.
fn is_move_mark(nag: &Nag) -> bool {
    (1..=6).contains(&nag.0)
}

/// Writes the evaluations, and what was judged on the moves whose symbols
/// `may_mark` accepts.
fn apply(game: &mut Game, reviews: &[MoveReview], may_mark: impl Fn(&[Nag]) -> bool) -> bool {
    let mut changed = false;
    for r in reviews {
        if !game.is_attached(r.node) || game.node(r.node).mv != Some(r.mv) {
            continue;
        }
        let eval = r.eval.pgn_eval();
        let node = game.node_mut(r.node);
        match node.commands.iter_mut().find(|(name, _)| name == "eval") {
            Some((_, v)) if *v == eval => {}
            Some((_, v)) => {
                *v = eval;
                changed = true;
            }
            None => {
                node.commands.push(("eval".to_owned(), eval));
                changed = true;
            }
        }
        let Some(judgement) = r.judgement else { continue };
        if !may_mark(&node.nags) {
            continue;
        }
        let nag = judgement.nag();
        if !node.nags.contains(&nag) {
            node.nags.retain(|n| !is_move_mark(n));
            node.nags.insert(0, nag);
            changed = true;
        }
        if let Some((line, score)) = &r.better {
            let parent = game.node(r.node).parent.expect("a move has a parent");
            if line.first() == Some(&r.mv) || game.find_child(parent, line[0]).is_some() {
                continue;
            }
            let end = game.add_line(parent, line);
            let last = game.node_mut(end);
            last.comment_after = eval_comment(*score, 0);
            last.nags = vec![assessment_nag(*score)];
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn judgement_thresholds() {
        assert_eq!(Judgement::from_drop(0.05), None);
        assert_eq!(Judgement::from_drop(0.1), Some(Judgement::Inaccuracy));
        assert_eq!(Judgement::from_drop(0.25), Some(Judgement::Mistake));
        assert_eq!(Judgement::from_drop(0.9), Some(Judgement::Blunder));
        // From equality: a pawn is an inaccuracy, a pawn and a half a mistake,
        // two pawns a blunder.
        let drop = |a: i32, b: i32| chances(Score::Cp(a)) - chances(Score::Cp(b));
        assert_eq!(Judgement::from_drop(drop(0, -100)), Some(Judgement::Inaccuracy));
        assert_eq!(Judgement::from_drop(drop(0, -150)), Some(Judgement::Mistake));
        assert_eq!(Judgement::from_drop(drop(0, -200)), Some(Judgement::Blunder));
        assert_eq!(Judgement::from_drop(drop(0, -500)), Some(Judgement::Blunder));
        assert_eq!(Judgement::from_drop(drop(800, 600)), None, "still winning");
    }

    #[test]
    fn games_with_an_eval_on_every_move_are_evaluated() {
        let evaluated = |pgn: &str| is_evaluated(&chess_core::pgn::read_pgn_str(pgn)[0]);
        assert!(evaluated("1. e4 { [%eval 0.3] } e5 { [%eval 0.2,18] } *"));
        assert!(!evaluated("1. e4 { [%eval 0.3] } e5 *"), "the last move lacks one");
        assert!(!evaluated("1. e4 e5 { [%eval 0.2] } *"));
        assert!(!evaluated("1. e4 { [%eval ?] } *"), "not an evaluation");
        // Lichess gives none after the mate.
        assert!(evaluated("1. f3 { [%eval -0.7] } e5 { [%eval -0.7] } 2. g4 { [%eval #-1] } Qh4# 0-1"));
        assert!(!evaluated("[White \"A\"]\n\n*"), "no moves");
    }

    #[test]
    fn a_batch_leaves_an_annotators_marks_alone() {
        let judged = |game: &Game| -> Vec<MoveReview> {
            let line = main_line(game);
            let d4 = parse_line(&game.start_position(), &["d2d4".into()], 1);
            vec![MoveReview {
                node: line[0],
                mv: game.node(line[0]).mv.unwrap(),
                eval: Score::Cp(-300),
                depth: 1,
                judgement: Some(Judgement::Blunder),
                better: Some((d4, Score::Cp(30))),
            }]
        };
        let read = |pgn: &str| chess_core::pgn::read_pgn_str(pgn).remove(0);
        let first = |g: &Game| g.node(g.root().children[0]).clone();

        // The annotator's ! stays, and no line is added; the eval is stored.
        let mut game = read("1. g4! e5 *");
        let r = judged(&game);
        assert!(apply_batch_review(&mut game, &r, true));
        assert_eq!((first(&game).nags, game.root().children.len()), (vec![Nag(1)], 1));
        assert_eq!(first(&game).commands, [("eval".to_owned(), "-3.0".to_owned())]);
        assert!(!apply_batch_review(&mut game, &r, true), "again changes nothing");

        // Without a mark: ?? and the better line, only when asked for.
        let mut game = read("1. g4 $14 e5 *");
        assert!(apply_batch_review(&mut game, &r, false));
        assert_eq!((first(&game).nags, game.root().children.len()), (vec![Nag(14)], 1));
        assert!(apply_batch_review(&mut game, &r, true));
        assert_eq!((first(&game).nags, game.root().children.len()), (vec![Nag(4), Nag(14)], 2));
    }

    #[test]
    fn assessment_symbols() {
        assert_eq!(assessment_nag(Score::Cp(0)), Nag(10));
        assert_eq!(assessment_nag(Score::Cp(60)), Nag(14));
        assert_eq!(assessment_nag(Score::Cp(-150)), Nag(17));
        assert_eq!(assessment_nag(Score::Mate(3)), Nag(18));
        assert_eq!(eval_comment(Score::Cp(35), 22), "+0.35/22");
    }
}
