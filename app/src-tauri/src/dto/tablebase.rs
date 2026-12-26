//! Online tablebase lookup (NET-07): what the tablebase says of the position
//! on the board, and of each legal move.

use chess_net::tablebase::{TbCategory, TbMove, TbPosition};
use serde::Serialize;
use ts_rs::TS;

/// A result, for the side it's about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TbCategoryDto {
    Win,
    /// Won, but the 50-move rule makes it a draw.
    CursedWin,
    Draw,
    /// Lost, but the 50-move rule saves it.
    BlessedLoss,
    Loss,
    MaybeWin,
    MaybeLoss,
    Unknown,
}

impl From<TbCategory> for TbCategoryDto {
    fn from(c: TbCategory) -> TbCategoryDto {
        match c {
            TbCategory::Win => TbCategoryDto::Win,
            TbCategory::CursedWin => TbCategoryDto::CursedWin,
            TbCategory::Draw => TbCategoryDto::Draw,
            TbCategory::BlessedLoss => TbCategoryDto::BlessedLoss,
            TbCategory::Loss => TbCategoryDto::Loss,
            TbCategory::MaybeWin => TbCategoryDto::MaybeWin,
            TbCategory::MaybeLoss => TbCategoryDto::MaybeLoss,
            TbCategory::Unknown => TbCategoryDto::Unknown,
        }
    }
}

/// A legal move and what it leads to, for the side that makes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TbMoveDto {
    pub uci: String,
    pub san: String,
    pub category: TbCategoryDto,
    /// Plies to the next capture or pawn move; negative when the mover loses.
    pub dtz: Option<i32>,
    /// Plies to mate, signed the same way.
    pub dtm: Option<i32>,
    /// `dtz` is a rounded figure, not an exact one.
    pub dtz_rounded: bool,
    pub zeroing: bool,
    /// The move mates.
    pub checkmate: bool,
}

impl From<&TbMove> for TbMoveDto {
    fn from(m: &TbMove) -> TbMoveDto {
        TbMoveDto {
            uci: m.uci.clone(),
            san: m.san.clone(),
            category: m.category.into(),
            dtz: m.dtz,
            dtm: m.dtm,
            dtz_rounded: m.dtz_rounded,
            zeroing: m.zeroing,
            checkmate: m.checkmate,
        }
    }
}

/// The tablebase's answer for a position, for the side to move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TbPositionDto {
    pub category: TbCategoryDto,
    pub dtz: Option<i32>,
    pub dtm: Option<i32>,
    /// `dtz` is a rounded figure, not an exact one.
    pub dtz_rounded: bool,
    pub checkmate: bool,
    pub stalemate: bool,
    pub insufficient_material: bool,
    /// The best moves first.
    pub moves: Vec<TbMoveDto>,
}

impl From<&TbPosition> for TbPositionDto {
    fn from(p: &TbPosition) -> TbPositionDto {
        TbPositionDto {
            category: p.category.into(),
            dtz: p.dtz,
            dtm: p.dtm,
            dtz_rounded: p.dtz_rounded,
            checkmate: p.checkmate,
            stalemate: p.stalemate,
            insufficient_material: p.insufficient_material,
            moves: p.moves.iter().map(TbMoveDto::from).collect(),
        }
    }
}

/// The lookup for the position on screen. `position` is none when it has
/// more pieces than the tablebase covers (nothing was asked).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TablebaseDto {
    /// The position the answer is for.
    pub fen: String,
    pub pieces: u32,
    /// The most pieces the tablebase covers.
    pub max_pieces: u32,
    pub position: Option<TbPositionDto>,
}
