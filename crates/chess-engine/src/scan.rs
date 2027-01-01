//! Scoring every legal move of a position (ENG-10, assisted analysis): a
//! short search with one line per move, whose scores colour the squares a
//! picked-up piece can go to.
//!
//! Like the threat ([`crate::threat`], whose options it shares), the app
//! runs it on a small engine process of its own, so the main analysis keeps
//! its depth. This module holds the parts that need no engine.

use std::collections::BTreeMap;

use chess_core::notation::uci;
use chess_core::position::parse_uci;
use chess_core::shakmaty::{Chess, Color, Position};

use crate::analysis::AnalysisUpdate;
use crate::engine::Limits;
use crate::uci::{Bound, Score, UciOption};

/// How long one scan runs. Every move gets a line, so each depth takes far
/// longer than in a normal search: on one thread depth 12 takes 0.2 to 2 s.
pub const SCAN_LIMITS: Limits =
    Limits { depth: Some(12), nodes: None, movetime_ms: Some(1500), infinite: false, clocks: None };

/// The number of lines that scores every legal move of `pos`, or as many as
/// the engine can (1 without a `MultiPV` option).
pub fn scan_lines(pos: &Chess, options: &[UciOption]) -> u32 {
    let most = options
        .iter()
        .find_map(|o| match o {
            UciOption::Spin { name, max, .. } if name.eq_ignore_ascii_case("MultiPV") => Some(*max),
            _ => None,
        })
        .unwrap_or(1);
    (pos.legal_moves().len() as u32).min(u32::try_from(most).unwrap_or(1)).max(1)
}

/// A move's score, from White's point of view, and the depth it's from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveScore {
    pub depth: u32,
    pub score: Score,
}

/// The scores of a position's moves, collected from a scan's updates.
///
/// Kept by move, not by line: while the engine works on a depth, the lines
/// it hasn't reached yet are still the last depth's, so the same move can be
/// in two lines and another in none.
#[derive(Debug, Clone)]
pub struct MoveScores {
    pos: Chess,
    moves: BTreeMap<String, MoveScore>,
}

impl MoveScores {
    pub fn new(pos: Chess) -> MoveScores {
        MoveScores { pos, moves: BTreeMap::new() }
    }

    /// Takes the scores of `update`, keeping the deepest of each move.
    pub fn absorb(&mut self, update: &AnalysisUpdate) {
        let white = self.pos.turn() == Color::White;
        for info in update.lines.iter().filter(|l| l.bound == Bound::Exact) {
            let (Some(score), Some(first)) = (info.score, info.pv.first()) else { continue };
            // Written our way: with UCI_Chess960 on, castling comes as e1h1.
            let Some(mv) = parse_uci(&self.pos, first) else { continue };
            let found = MoveScore { depth: info.depth.unwrap_or(0), score: score.for_white(white) };
            let kept = self.moves.entry(uci(mv)).or_insert(found);
            if found.depth >= kept.depth {
                *kept = found;
            }
        }
    }

    /// The moves scored so far, in UCI notation.
    pub fn moves(&self) -> impl Iterator<Item = (&str, MoveScore)> {
        self.moves.iter().map(|(m, s)| (m.as_str(), *s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uci::Info;
    use chess_core::position::from_fen;

    const CASTLING: &str = "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 1";

    fn line(depth: u32, cp: i32, first: &str) -> Info {
        Info { depth: Some(depth), score: Some(Score::Cp(cp)), pv: vec![first.into()], ..Info::default() }
    }

    fn update(lines: Vec<Info>) -> AnalysisUpdate {
        AnalysisUpdate { lines, ..AnalysisUpdate::default() }
    }

    #[test]
    fn a_move_in_two_lines_keeps_its_deeper_score() {
        let mut s = MoveScores::new(from_fen(CASTLING).unwrap());
        s.absorb(&update(vec![line(3, 50, "a8a1"), line(3, 20, "h8h1")]));
        // Depth 4 has reached only its first line, now h8h1.
        s.absorb(&update(vec![line(4, 90, "h8h1"), line(3, 20, "h8h1")]));
        let got: Vec<_> = s.moves().map(|(m, s)| (m.to_owned(), s.depth, s.score)).collect();
        // Black to move: from White's point of view they're negative.
        assert_eq!(got, [("a8a1".into(), 3, Score::Cp(-50)), ("h8h1".into(), 4, Score::Cp(-90))]);
    }

    #[test]
    fn castling_is_written_as_the_kings_move_and_bounds_and_bad_moves_are_left_out() {
        let mut s = MoveScores::new(from_fen(CASTLING).unwrap());
        let bound = Info { bound: Bound::Lower, ..line(5, 10, "a8b8") };
        s.absorb(&update(vec![line(5, 10, "e8h8"), bound, line(5, 10, "e1g1"), Info::default()]));
        assert_eq!(s.moves().map(|(m, _)| m.to_owned()).collect::<Vec<_>>(), ["e8g8"]);
    }

    #[test]
    fn a_scan_has_a_line_for_each_move_if_the_engine_can() {
        let pos = Chess::default();
        let multipv = |max| UciOption::Spin { name: "MultiPV".into(), default: 1, min: 1, max };
        assert_eq!(scan_lines(&pos, &[multipv(256)]), 20);
        assert_eq!(scan_lines(&pos, &[multipv(5)]), 5);
        assert_eq!(scan_lines(&pos, &[]), 1);
    }
}
