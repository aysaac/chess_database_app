//! What the replay training commands (TRN-03) send and take.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{EvalDto, GameViewDto, NotationMoveDto, PvMoveDto};

/// What the board is for while a game is trained.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TrainingModeDto {
    /// Moves on the board are guesses.
    #[default]
    Guess,
    /// Free analysis: moves are tried out on the board.
    Analysis,
    /// The same with the board standing still: the moves are only listed.
    Calculation,
    /// Reading the game with its comments, without guessing.
    Read,
}

/// Which moves are guessed, and with what help.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrainingOptionsDto {
    pub white: bool,
    pub black: bool,
    /// A hint for every move, without asking.
    pub hints: bool,
    /// Variations count as the game's moves too, and all get trained.
    pub repertoire: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum VerdictDto {
    Game,
    Good,
    Inaccurate,
    OffRepertoire,
    Unjudged,
    Mistake,
    Blunder,
    /// The game's move was shown without a guess.
    Shown,
}

/// A move with its evaluation from White's point of view.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct JudgedMoveDto {
    pub san: String,
    pub uci: String,
    pub eval: Option<EvalDto>,
}

/// A guess and how it compares.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GuessDto {
    /// The move before it, to go back there (0: the start).
    pub node: u32,
    pub move_number: u32,
    pub white: bool,
    pub verdict: VerdictDto,
    pub points: u32,
    pub yours: Option<JudgedMoveDto>,
    /// None while another try is open: it would give the answer away.
    pub game: Option<JudgedMoveDto>,
    pub best: Option<JudgedMoveDto>,
    /// The answer to a mistake, from the position after it.
    pub refutation: Vec<PvMoveDto>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrainingScoreDto {
    pub points: u32,
    pub max: u32,
    /// Moves guessed (or shown).
    pub moves: u32,
    /// Of those, the game's move at the first try.
    pub found: u32,
    pub tactical_found: u32,
    pub tactical: u32,
    pub losing: u32,
}

/// What the board shows instead of the game's position, while analysing.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrainingBoardDto {
    pub fen: String,
    pub turn: String,
    pub dests: HashMap<String, Vec<String>>,
    pub last_move: Option<Vec<String>>,
    pub check: bool,
    /// The board stands still (calculation): moves are played by clicking
    /// their two squares, and `real_fen` is where they lead.
    pub frozen: bool,
    pub real_fen: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrainingProgressDto {
    pub seen: u32,
    pub total: u32,
}

/// A game's training as it stands.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrainingDto {
    /// Higher for a newer state: replies can overtake each other.
    #[ts(type = "number")]
    pub seq: u64,
    pub session: u32,
    pub options: TrainingOptionsDto,
    pub mode: TrainingModeDto,
    /// The game's cursor this is for.
    pub cursor: u32,
    /// The game position's FEN.
    pub fen: String,
    /// The user is to guess.
    pub your_turn: bool,
    /// No move left on this line.
    pub finished: bool,
    /// A mistake was just made here: another try, or see the game's move.
    pub retry: bool,
    pub in_theory: bool,
    /// The engine that judges; None: moves are only compared with the game's.
    pub engine: Option<String>,
    pub engine_error: Option<String>,
    pub eval: Option<EvalDto>,
    pub depth: Option<u32>,
    pub feedback: Option<GuessDto>,
    pub guesses: Vec<GuessDto>,
    pub score: TrainingScoreDto,
    /// The hints given so far.
    pub hints: Vec<String>,
    /// Squares the hints mark.
    pub hint_squares: Vec<String>,
    pub more_hints: bool,
    /// The position is decided by one move, so no hint comes unasked.
    pub tactical_moment: bool,
    /// The position a few moves on.
    pub radar: Option<String>,
    /// A repertoire's moves trained so far.
    pub progress: Option<TrainingProgressDto>,
    /// While analysing.
    pub board: Option<TrainingBoardDto>,
    pub lines: Vec<NotationMoveDto>,
    pub line_cursor: u32,
    /// While reading: the move just played with its comments.
    pub reading: Option<ReadingDto>,
    /// There are guesses or lines to put into the notation.
    pub can_save: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReadingDto {
    pub san: String,
    pub move_number: u32,
    pub white: bool,
    pub nags: Vec<u8>,
    pub comment_before: String,
    pub comment_after: String,
}

/// The game's view and its training after a command.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrainingStepDto {
    pub view: GameViewDto,
    pub training: Option<TrainingDto>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum TrainingMoveDto {
    Done { step: Box<TrainingStepDto> },
    NeedsPromotion,
    Illegal,
}
