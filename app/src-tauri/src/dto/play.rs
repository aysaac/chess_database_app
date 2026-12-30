//! What the Play zone's commands (PLAY-*) send and take.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::dto::EvalDto;

/// One part of a time control (PLAY-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayStageDto {
    /// How many moves it's for; null: the rest of the game.
    pub moves: Option<u32>,
    #[ts(type = "number")]
    pub time_ms: u64,
    #[ts(type = "number")]
    pub inc_ms: u64,
}

/// How long the players have, and the engine thinks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export)]
pub enum PlayPaceDto {
    Clock {
        stages: Vec<PlayStageDto>,
    },
    /// No clocks; the engine takes this long for a move.
    MoveTime {
        #[ts(type = "number")]
        ms: u64,
    },
    /// No clocks; the engine searches this deep.
    Depth {
        depth: u32,
    },
}

/// Where a game starts (PLAY-09): a position and the moves played from it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayStartDto {
    /// Null: the usual start position.
    pub fen: Option<String>,
    /// In UCI notation.
    pub moves: Vec<String>,
    /// The position after them, to show before the game starts (filled in by Rust).
    pub position: String,
    /// The game it's from ("Anand – Carlsen"), if it has a name.
    pub title: String,
}

/// A new game.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlaySetupDto {
    pub start: Option<PlayStartDto>,
    /// The player has White.
    pub white: bool,
    pub pace: PlayPaceDto,
    /// The engine's rating; null: as strong as it is.
    pub elo: Option<u16>,
    /// The coach warns before a mistake (PLAY-04).
    pub coach: bool,
    /// The player's name in the saved game.
    pub name: String,
    /// Today, as `YYYY.MM.DD`.
    pub date: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayMoveDto {
    pub uci: String,
    pub san: String,
    /// The position after it.
    pub fen: String,
    /// It gives check.
    pub check: bool,
    /// What the opponent's engine thought of it, if it's its move.
    pub eval: Option<EvalDto>,
}

/// The clocks when this was sent; the page counts on from there.
#[derive(Debug, Clone, Copy, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayClocksDto {
    #[ts(type = "number")]
    pub white_ms: u64,
    #[ts(type = "number")]
    pub black_ms: u64,
    /// How long the side to move has thought about this move.
    #[ts(type = "number")]
    pub thinking_ms: u64,
    /// The clock of the side to move runs.
    pub running: bool,
    /// The player stopped them.
    pub stopped: bool,
}

/// How a game ended.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayOutcomeDto {
    /// `1-0`, `0-1` or `½-½`.
    pub result: String,
    /// "by checkmate".
    pub how: String,
    /// Whether the player won; null: a draw.
    pub won: Option<bool>,
}

/// The coach's question about a move just made (PLAY-04): it isn't played yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayAskDto {
    pub uci: String,
    pub san: String,
    /// The position after it, to show meanwhile.
    pub fen: String,
    /// The engine's answer to it.
    pub reply_san: Option<String>,
    /// A piece to watch: "knight on f6".
    pub reply_piece: Option<String>,
    pub better_san: String,
}

/// What the engine does in the Play zone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PlayModeDto {
    #[default]
    Play,
    /// It doesn't answer: the player moves both sides.
    Off,
    /// The same, and it shows its lines (infinite analysis).
    Analysis,
}

/// The game's details that are saved with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayDetailsDto {
    pub event: String,
    pub site: String,
    pub round: String,
}

/// The game in the Play zone as it stands.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayDto {
    /// Higher for a newer state: answers and events can overtake each other.
    #[ts(type = "number")]
    pub seq: u64,
    /// Tells it from other games of this run of the app.
    #[ts(type = "number")]
    pub game: u64,
    pub start_fen: String,
    /// White is to move in the start position, which has this move number.
    pub white_first: bool,
    pub first_number: u32,
    pub moves: Vec<PlayMoveDto>,
    /// "white" or "black".
    pub player: String,
    pub turn: String,
    /// The moves of the side to move, either side's: the player can take
    /// over the engine's (PLAY-14).
    pub dests: HashMap<String, Vec<String>>,
    pub pace: PlayPaceDto,
    pub clocks: PlayClocksDto,
    pub mode: PlayModeDto,
    pub details: PlayDetailsDto,
    pub engine: String,
    pub elo: Option<u16>,
    pub coach: bool,
    /// The coach is looking at the move just made.
    pub checking: bool,
    pub ask: Option<PlayAskDto>,
    pub outcome: Option<PlayOutcomeDto>,
    /// Moves were played here, not only given.
    pub started: bool,
    pub can_replay: bool,
    /// The database the game was saved in, once it's over.
    pub saved_in: Option<String>,
    pub save_error: Option<String>,
    /// Why the engine doesn't answer.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export)]
pub enum PlayAnswerDto {
    NeedsPromotion,
    Illegal,
    Played { state: Box<PlayDto> },
}

/// A move the coach suggests, or the opponent's threat (PLAY-04).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayHintDto {
    pub uci: String,
    pub san: String,
    /// "knight on g1".
    pub piece: String,
}
