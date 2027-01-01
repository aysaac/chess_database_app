//! The player's rated games against the engine (PLAY-06), kept in a file in
//! the app's data folder. The ratings are those after the last game at each
//! time control, so nothing else has to be stored.

use std::io::ErrorKind;
use std::path::Path;

use chess_engine::rating::{FIRST_RATING, PROVISIONAL_GAMES, Speed};
use serde::{Deserialize, Serialize};

use crate::commands::image::write_file;
use crate::dto::play::{PlayRatedGameDto, PlayRatingDto, PlayRatingsDto, PlayScoreDto};
use crate::error::{AppError, AppResult, ErrorCode};

const FILE: &str = "Play ratings.json";
/// The games the list of ratings shows.
const SHOWN: usize = 200;

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    /// The oldest first.
    games: Vec<PlayRatedGameDto>,
}

/// The games rated so far. A file that can't be read is an error, never no
/// games: the next one would be written over it.
pub fn load(dir: &Path) -> AppResult<Vec<PlayRatedGameDto>> {
    let path = dir.join(FILE);
    let failed = |e: &dyn std::fmt::Display| {
        AppError::new(ErrorCode::Io, format!("couldn't read your ratings in {}: {e}", path.display()))
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(failed(&e)),
    };
    Ok(serde_json::from_slice::<Saved>(&bytes).map_err(|e| failed(&e))?.games)
}

/// Adds a game.
pub fn add(dir: &Path, game: &PlayRatedGameDto) -> AppResult<()> {
    let mut games = load(dir)?;
    games.push(game.clone());
    let failed = |e: std::io::Error| {
        AppError::new(ErrorCode::Io, format!("couldn't save your rating in {}: {e}", dir.display()))
    };
    std::fs::create_dir_all(dir).map_err(failed)?;
    let text = serde_json::to_vec_pretty(&Saved { games }).map_err(|e| failed(e.into()))?;
    write_file(&dir.join(FILE), &text).map_err(failed)
}

/// The rating at `speed`, and how many games it's from.
pub fn current(games: &[PlayRatedGameDto], speed: Speed) -> (u16, usize) {
    let mut at = games.iter().filter(|g| g.speed == speed.into());
    let count = at.clone().count();
    (at.next_back().map_or(FIRST_RATING, |g| g.after), count)
}

pub fn is_provisional(games: usize) -> bool {
    games < PROVISIONAL_GAMES
}

pub fn overview(games: &[PlayRatedGameDto]) -> PlayRatingsDto {
    let rating = |speed: Speed| {
        let (rating, count) = current(games, speed);
        let scored =
            |score| games.iter().filter(|g| g.speed == speed.into() && g.score == score).count() as u32;
        PlayRatingDto {
            speed: speed.into(),
            rating,
            provisional: is_provisional(count),
            games: count as u32,
            won: scored(PlayScoreDto::Won),
            drawn: scored(PlayScoreDto::Drawn),
            lost: scored(PlayScoreDto::Lost),
        }
    };
    PlayRatingsDto {
        speeds: Speed::ALL.map(rating).into(),
        games: games.iter().rev().take(SHOWN).cloned().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::play::PlaySpeedDto;

    fn game(speed: PlaySpeedDto, score: PlayScoreDto, after: u16) -> PlayRatedGameDto {
        PlayRatedGameDto {
            date: "2026.12.31".into(),
            speed,
            time: "300".into(),
            white: true,
            opponent: "Stockfish 19".into(),
            elo: 1500,
            score,
            how: "by checkmate".into(),
            before: 1500,
            after,
        }
    }

    #[test]
    fn each_time_control_has_its_rating() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().join("data");
        assert!(load(&dir).unwrap().is_empty());
        add(&dir, &game(PlaySpeedDto::Blitz, PlayScoreDto::Won, 1600)).unwrap();
        add(&dir, &game(PlaySpeedDto::Rapid, PlayScoreDto::Lost, 1400)).unwrap();
        add(&dir, &game(PlaySpeedDto::Blitz, PlayScoreDto::Drawn, 1590)).unwrap();
        let games = load(&dir).unwrap();
        assert_eq!(current(&games, Speed::Blitz), (1590, 2));
        assert_eq!(current(&games, Speed::Rapid), (1400, 1));
        assert_eq!(current(&games, Speed::Bullet), (FIRST_RATING, 0));
        let all = overview(&games);
        assert_eq!(all.games[0].after, 1590, "the newest first");
        let blitz = &all.speeds[1];
        assert_eq!((blitz.won, blitz.drawn, blitz.lost, blitz.provisional), (1, 1, 0, true));
    }

    #[test]
    fn a_file_that_cant_be_read_isnt_written_over() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "{ broken").unwrap();
        assert!(add(dir.path(), &game(PlaySpeedDto::Blitz, PlayScoreDto::Won, 1600)).is_err());
        assert_eq!(std::fs::read(dir.path().join(FILE)).unwrap(), b"{ broken");
    }
}
