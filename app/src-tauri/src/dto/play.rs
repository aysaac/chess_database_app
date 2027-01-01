//! What the Play zone's commands (PLAY-*) send and take.

use std::collections::HashMap;

use chess_engine::rating::Speed;
use chess_engine::style::Style;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::dto::medal::MedalDto;
use crate::dto::{EvalDto, OpeningDto};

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
    /// The moves of that position, to start by making one (filled in too).
    #[serde(default)]
    pub dests: HashMap<String, Vec<String>>,
}

/// A move of the line a new game starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayLineMoveDto {
    pub san: String,
    pub move_number: u32,
    pub white: bool,
}

/// A start with what the setup says about it.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayLineDto {
    pub start: PlayStartDto,
    pub moves: Vec<PlayLineMoveDto>,
    /// The last named opening on the way.
    pub opening: Option<OpeningDto>,
}

/// What the tree of openings to start from is made of.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export)]
pub enum PlayTreeSourceDto {
    /// The named openings that come with the app.
    Names,
    /// The games of the reference database (DB-13).
    Reference,
    /// A Polyglot book (IO-06).
    Book { path: String },
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayTreeMoveDto {
    pub uci: String,
    pub san: String,
    /// The opening with exactly the position after it.
    pub opening: Option<OpeningDto>,
    /// Named lines, games, or the book's weight.
    pub count: u32,
    /// The score of the side to move in games, or the book's share, 0…1.
    pub part: Option<f64>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayTreeDto {
    pub moves: Vec<PlayTreeMoveDto>,
    /// False: the database's positions aren't indexed yet.
    pub indexed: bool,
}

/// An opening found by its name.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayOpeningDto {
    pub opening: OpeningDto,
    /// "1. e4 c5".
    pub line: String,
    /// In UCI notation.
    pub moves: Vec<String>,
}

/// An opponent with a playing style (PLAY-05).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PlayOpponentDto {
    Allrounder,
    Attacker,
    Swindler,
    Positional,
    Hypermodern,
    Timid,
    Endgame,
}

impl From<PlayOpponentDto> for Style {
    fn from(o: PlayOpponentDto) -> Style {
        match o {
            PlayOpponentDto::Allrounder => Style::Allrounder,
            PlayOpponentDto::Attacker => Style::Attacker,
            PlayOpponentDto::Swindler => Style::Swindler,
            PlayOpponentDto::Positional => Style::Positional,
            PlayOpponentDto::Hypermodern => Style::Hypermodern,
            PlayOpponentDto::Timid => Style::Timid,
            PlayOpponentDto::Endgame => Style::Endgame,
        }
    }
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
    /// The engine that plays, by its id; null: the default one. One that's
    /// gone is the default one too.
    #[serde(default)]
    pub engine: Option<String>,
    /// The style it plays in; null: its own.
    #[serde(default)]
    pub opponent: Option<PlayOpponentDto>,
    /// More time on the player's clock ("Human bonus").
    #[serde(default)]
    #[ts(type = "number")]
    pub bonus_ms: u64,
    /// The coach warns before a mistake (PLAY-04).
    pub coach: bool,
    /// The player's name in the saved game.
    pub name: String,
    /// Today, as `YYYY.MM.DD`.
    pub date: String,
    /// It counts for the player's rating (PLAY-06): from the usual position,
    /// with clocks and an opponent held to a rating, without a playing style or any help.
    #[serde(default)]
    pub rated: bool,
    /// The engine takes less of its time.
    #[serde(default)]
    pub fast: bool,
}

/// A time control with a rating of its own (PLAY-06).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PlaySpeedDto {
    Bullet,
    Blitz,
    Rapid,
    Classical,
}

impl From<Speed> for PlaySpeedDto {
    fn from(s: Speed) -> PlaySpeedDto {
        match s {
            Speed::Bullet => PlaySpeedDto::Bullet,
            Speed::Blitz => PlaySpeedDto::Blitz,
            Speed::Rapid => PlaySpeedDto::Rapid,
            Speed::Classical => PlaySpeedDto::Classical,
        }
    }
}

/// How a game went for the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PlayScoreDto {
    Won,
    Drawn,
    Lost,
}

/// A rated game that's over. The file of rated games (`ratings.rs`) is made
/// of these too, so a new field needs a default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayRatedGameDto {
    /// `YYYY.MM.DD`.
    pub date: String,
    pub speed: PlaySpeedDto,
    /// As PGN's `TimeControl` has it: "300+3".
    pub time: String,
    /// The player had White.
    pub white: bool,
    pub opponent: String,
    pub elo: u16,
    pub score: PlayScoreDto,
    /// "by checkmate".
    pub how: String,
    /// The player's rating before and after it.
    pub before: u16,
    pub after: u16,
}

/// The player's rating at a time control.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayRatingDto {
    pub speed: PlaySpeedDto,
    pub rating: u16,
    /// From too few games to say much.
    pub provisional: bool,
    pub games: u32,
    pub won: u32,
    pub drawn: u32,
    pub lost: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayRatingsDto {
    /// Every time control, the fastest first.
    pub speeds: Vec<PlayRatingDto>,
    /// The last games, the newest first.
    pub games: Vec<PlayRatedGameDto>,
}

/// The game on the board counts, or counted, for the player's rating.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayRatedDto {
    pub speed: PlaySpeedDto,
    /// The player's rating before it.
    pub rating: u16,
    pub provisional: bool,
    /// The one after it, once it's over; none if it ended before it counted.
    pub after: Option<u16>,
    /// That's saved.
    pub recorded: bool,
    /// Why it isn't; it's tried again.
    pub error: Option<String>,
    /// It can still be left without a result.
    pub can_cancel: bool,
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
    pub note: PlayNoteDto,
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

/// What's written about a move (GAME-05, -06).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayNoteDto {
    /// The text after it.
    pub text: String,
    pub nags: Vec<u8>,
}

/// A game to look at in the Play zone.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export)]
pub enum PlaySourceDto {
    /// Pasted PGN.
    Text {
        text: String,
    },
    /// The first game of a PGN file.
    File {
        path: String,
    },
    /// In the database of played games, after the one on the board.
    Next,
    Previous,
}

/// What an editor window does with the game it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum EditorTaskDto {
    BlunderCheck,
    /// Look the position up in the reference database.
    Reference,
}

/// The game an editor window opens, from the Play zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EditorGameDto {
    pub game: u32,
    /// After how many moves; null: at its start.
    pub ply: Option<u32>,
    pub task: Option<EditorTaskDto>,
}

/// A move of a puzzle, and the position it's made in.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PuzzleStepDto {
    pub fen: String,
    pub check: bool,
    pub uci: String,
    pub san: String,
    pub dests: HashMap<String, Vec<String>>,
    /// Other moves that mate at once.
    pub mates: Vec<String>,
}

/// A tactics puzzle (TRN-01). Its first move is the opponent's.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PuzzleDto {
    pub index: u32,
    pub count: u32,
    pub id: String,
    pub rating: u32,
    /// Who solves it: "white" or "black".
    pub player: String,
    pub steps: Vec<PuzzleStepDto>,
    /// The position after them.
    pub end: String,
    pub end_check: bool,
}

/// How good a calculated move is (TRN-08).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PlayGradeDto {
    Best,
    Correct,
    Imprecise,
    Blunder,
    BigBlunder,
}

/// A calculated move. Until it's scored, nothing says whether it's right.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayStepDto {
    /// From 1.
    pub id: u32,
    /// 0: the start.
    pub parent: u32,
    /// Its squares, shown until it's scored: the notation would tell which
    /// piece stands there.
    pub uci: String,
    pub san: String,
    pub number: u32,
    pub white: bool,
    /// Whether it can be played; null: not told yet, or it follows an
    /// illegal move.
    pub legal: Option<bool>,
    pub grade: Option<PlayGradeDto>,
    pub points: Option<i32>,
    /// It's the best answer to a blunder: a point more.
    pub punishes: bool,
    /// The best move there, if this isn't it.
    pub better: Option<String>,
}

/// Lines calculated at a position of the game, without moving the pieces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayCalculationDto {
    pub id: u32,
    /// The position is the one after this many moves.
    pub ply: u32,
    /// Moves are being entered.
    pub open: bool,
    /// The step the next move follows.
    pub at: u32,
    /// The pieces at the start, and after `at` as they were imagined.
    pub start: String,
    pub board: String,
    pub steps: Vec<PlayStepDto>,
    /// How often the player looked at the board.
    pub peeks: u32,
    /// Put away unscored, to go on with later.
    pub minimized: bool,
    pub scored: bool,
    pub scoring: bool,
    pub points: i32,
    pub most: i32,
    pub illegal: u32,
    /// Good first moves that weren't calculated.
    pub missed: Vec<String>,
    pub error: Option<String>,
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
    /// over the engine's (PLAY-14), but not in a rated game.
    pub dests: HashMap<String, Vec<String>>,
    pub pace: PlayPaceDto,
    pub clocks: PlayClocksDto,
    pub mode: PlayModeDto,
    /// The names in the game's headers: "Ana", "Stockfish 19".
    pub white: String,
    pub black: String,
    /// It was opened to look at, not started here; its result if it has one.
    pub loaded: bool,
    pub result: Option<String>,
    /// What's written before the first move.
    pub intro: String,
    pub medals: Vec<MedalDto>,
    pub details: PlayDetailsDto,
    pub engine: String,
    /// The engine that analyses and advises.
    pub helper: String,
    pub elo: Option<u16>,
    pub opponent: Option<PlayOpponentDto>,
    pub coach: bool,
    /// The coach is looking at the move just made.
    pub checking: bool,
    pub ask: Option<PlayAskDto>,
    pub calculations: Vec<PlayCalculationDto>,
    pub outcome: Option<PlayOutcomeDto>,
    /// Null: a casual game.
    pub rated: Option<PlayRatedDto>,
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
