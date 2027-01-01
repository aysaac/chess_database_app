//! Tactics puzzles (TRN-01, a first set): a few hundred positions from
//! Lichess's puzzle database (CC0), built into the app, from easy to hard.
//! A puzzle comes with every position on its way, so the page can go through
//! it by itself.

use chess_core::notation::{san, uci};
use chess_core::position::{self, parse_uci};
use chess_core::shakmaty::{Chess, Color, Position};

use crate::dto::play::{PuzzleDto, PuzzleStepDto};
use crate::view::dests;

/// `id;rating;position;moves` lines, the opponent's move first.
const PUZZLES: &str = include_str!("../data/puzzles.csv");

fn lines() -> impl Iterator<Item = &'static str> {
    PUZZLES.lines().filter(|l| !l.starts_with('#') && !l.is_empty())
}

/// Moves of `pos` that mate at once, but for `but`: as right as the one listed.
fn other_mates(pos: &Chess, but: &str) -> Vec<String> {
    let mates = pos.legal_moves().into_iter().filter(|&mv| {
        let mut after = pos.clone();
        after.play_unchecked(mv);
        after.is_checkmate()
    });
    mates.map(uci).filter(|m| m != but).collect()
}

/// Puzzle `index`, counted round; None if the list is broken.
pub fn puzzle(index: u32) -> Option<PuzzleDto> {
    let count = lines().count();
    let index = index as usize % count.max(1);
    let mut fields = lines().nth(index)?.split(';');
    let (id, rating, fen, moves) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?);
    let mut pos = position::from_fen(fen).ok()?;
    let mut steps = Vec::new();
    for text in moves.split(' ') {
        let mv = parse_uci(&pos, text)?;
        steps.push(PuzzleStepDto {
            fen: position::to_fen(&pos),
            check: pos.is_check(),
            uci: uci(mv),
            san: san(&pos, mv),
            dests: dests(&pos),
            mates: other_mates(&pos, text),
        });
        pos.play_unchecked(mv);
    }
    Some(PuzzleDto {
        index: index as u32,
        count: count as u32,
        id: id.into(),
        rating: rating.parse().ok()?,
        // The last move is the solver's.
        player: crate::view::color_name(if pos.turn() == Color::White { Color::Black } else { Color::White })
            .into(),
        steps,
        end: position::to_fen(&pos),
        end_check: pos.is_check(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_puzzle_can_be_played() {
        let count = lines().count() as u32;
        assert!(count > 400, "{count}");
        for i in 0..count {
            let p = puzzle(i).unwrap_or_else(|| panic!("puzzle {i}"));
            assert!(p.steps.len() >= 4 && p.steps.len().is_multiple_of(2), "{}", p.id);
        }
        assert_eq!(puzzle(count).unwrap().index, 0, "round again");
    }
}
