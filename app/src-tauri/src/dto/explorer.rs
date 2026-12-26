//! Lichess's opening explorer in the Reference tab (OPEN-02).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::dto::{OpeningDto, SpeedDto};

/// Which online database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ExplorerSourceDto {
    Masters,
    Lichess,
}

/// What to look up at the position on the board.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExplorerQueryDto {
    pub source: ExplorerSourceDto,
    /// Time controls of the players' games; empty: all.
    pub speeds: Vec<SpeedDto>,
    /// Rating groups of the players' games, by their lowest rating; empty: all.
    pub ratings: Vec<u16>,
}

/// A move, or all of them. The same fields as `TreeRowDto`, but the
/// players' database has more games than 32 bits count.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExplorerRowDto {
    pub uci: Option<String>,
    pub san: Option<String>,
    #[ts(type = "number")]
    pub games: u64,
    #[ts(type = "number")]
    pub white_wins: u64,
    #[ts(type = "number")]
    pub draws: u64,
    #[ts(type = "number")]
    pub black_wins: u64,
    /// Score for the side to move, 0…1.
    pub score: f64,
    pub avg_elo: Option<u32>,
    /// The opening the move leads to, where that has a name.
    pub opening: Option<OpeningDto>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExplorerGameDto {
    pub id: String,
    pub white: String,
    pub white_elo: Option<u16>,
    pub black: String,
    pub black_elo: Option<u16>,
    pub result: String,
    pub year: Option<u16>,
    /// The time control, for a game of the players' database.
    pub speed: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExplorerDto {
    pub fen: String,
    pub opening: Option<OpeningDto>,
    pub total: ExplorerRowDto,
    pub moves: Vec<ExplorerRowDto>,
    pub top_games: Vec<ExplorerGameDto>,
}

/// What came of a lookup; failures (no connection) are errors.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum ExplorerAnswerDto {
    Found {
        tree: Box<ExplorerDto>,
    },
    NeedsLogin,
    /// Lichess had too many requests: ask again after this many seconds.
    Wait {
        seconds: u32,
    },
    /// The window asked for something else meanwhile, or stopped asking.
    Superseded,
}
