//! The player's own rating against the engine (PLAY-06): which time control a
//! game counts for, and what its result does to the rating.
//!
//! It's Elo's formula. The first games move the rating a lot, as little is
//! known then, and every later one less, down to FIDE's factor for an
//! established player.

use crate::play::Pace;

/// What a player's rating is before their first game at a time control.
pub const FIRST_RATING: u16 = 1500;
/// A rating is a guess until it's from this many games.
pub const PROVISIONAL_GAMES: usize = 10;
const LOWEST: f64 = 100.0;
/// How many moves a game is taken to last, as Lichess does.
const TYPICAL_MOVES: u32 = 40;

/// The time controls with a rating of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Speed {
    Bullet,
    Blitz,
    Rapid,
    Classical,
}

impl Speed {
    pub const ALL: [Speed; 4] = [Speed::Bullet, Speed::Blitz, Speed::Rapid, Speed::Classical];

    /// By the time each side has for 40 moves, with Lichess's limits; None
    /// without clocks. `speedOf` in the app's `play.ts` does the same.
    pub fn of(pace: &Pace) -> Option<Speed> {
        let Pace::Clock(stages) = pace else { return None };
        let (mut ms, mut done) = (0, 0);
        for stage in stages {
            let moves = stage.moves.unwrap_or(u32::MAX).min(TYPICAL_MOVES - done);
            ms += stage.time_ms + u64::from(moves) * stage.inc_ms;
            done += moves;
            if done >= TYPICAL_MOVES {
                break;
            }
        }
        Some(match ms / 1000 {
            0..180 => Speed::Bullet,
            180..480 => Speed::Blitz,
            480..1500 => Speed::Rapid,
            _ => Speed::Classical,
        })
    }
}

/// The rating after a game against an opponent rated `opponent`, in which the
/// player made `score` points (1, ½ or 0), with `games` rated before it.
pub fn after_game(rating: u16, games: usize, opponent: u16, score: f64) -> u16 {
    let expected = 1.0 / (1.0 + 10f64.powf((f64::from(opponent) - f64::from(rating)) / 400.0));
    let factor = (800.0 / (games as f64 + 4.0)).max(20.0);
    (f64::from(rating) + factor * (score - expected)).round().max(LOWEST) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::Stage;

    fn clock(stages: &[(Option<u32>, u64, u64)]) -> Pace {
        let stage = |&(moves, min, inc): &(Option<u32>, u64, u64)| Stage {
            moves,
            time_ms: min * 60_000,
            inc_ms: inc * 1000,
        };
        Pace::Clock(stages.iter().map(stage).collect())
    }

    #[test]
    fn a_game_counts_for_its_time_control() {
        let of = |min, inc| Speed::of(&clock(&[(None, min, inc)])).unwrap();
        assert_eq!([of(1, 0), of(2, 1)], [Speed::Bullet; 2]);
        assert_eq!([of(3, 0), of(3, 2), of(5, 3)], [Speed::Blitz; 3]);
        assert_eq!([of(10, 0), of(15, 10)], [Speed::Rapid; 2]);
        assert_eq!([of(25, 0), of(15, 15)], [Speed::Classical; 2]);
        assert_eq!(Speed::of(&Pace::MoveTime(1000)), None);
        // 20 moves in 2 minutes, then 2 more: 4 minutes for 40.
        assert_eq!(Speed::of(&clock(&[(Some(20), 2, 0), (None, 2, 0)])), Some(Speed::Blitz));
        // The second stage begins after the 40th move.
        assert_eq!(Speed::of(&clock(&[(Some(40), 5, 0), (None, 60, 0)])), Some(Speed::Blitz));
    }

    #[test]
    fn the_first_games_move_a_rating_most() {
        assert_eq!(after_game(1500, 0, 1500, 1.0), 1600);
        assert_eq!(after_game(1500, 0, 1500, 0.5), 1500);
        assert_eq!(after_game(1500, 100, 1500, 0.0), 1490);
        assert!(after_game(1500, 0, 1900, 1.0) > 1600, "more for a stronger opponent");
        assert!(after_game(1500, 0, 1900, 0.5) > 1500, "a draw with one counts too");
        assert_eq!(after_game(100, 0, 100, 0.0), 100, "it doesn't go below the lowest");
    }

    #[test]
    fn a_rating_finds_its_level() {
        // A player of 1900 who scores what's expected of them.
        let mut rating = FIRST_RATING;
        for n in 0..40 {
            let score = 1.0 / (1.0 + 10f64.powf((1800.0 - 1900.0) / 400.0));
            rating = after_game(rating, n, 1800, score);
        }
        assert!((1850..=1950).contains(&rating), "{rating}");
    }
}
