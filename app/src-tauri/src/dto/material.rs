//! Material search (SRCH-06): what the search dialog asks for and a saved
//! filter keeps.

use chess_core::material::{CountRange, MaterialPattern, MaterialQuery, SideMaterial, Span};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// How many of a piece: `min` to `max`, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CountRangeDto {
    pub min: u8,
    pub max: u8,
}

/// What one side has besides its king; `null` for any number of a piece.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct SideMaterialDto {
    pub queens: Option<CountRangeDto>,
    pub rooks: Option<CountRangeDto>,
    pub bishops: Option<CountRangeDto>,
    pub knights: Option<CountRangeDto>,
    /// Bishops and knights together.
    pub minors: Option<CountRangeDto>,
    pub pawns: Option<CountRangeDto>,
}

/// A material search (SRCH-06): the games where the material comes about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct MaterialQueryDto {
    pub white: SideMaterialDto,
    pub black: SideMaterialDto,
    /// Also with the colours the other way round.
    pub either_color: bool,
    /// Only from this move number on.
    pub from_move: Option<u32>,
    /// On the board for at least this many half-moves in a row.
    pub min_half_moves: Option<u32>,
    /// Only the material the game ends with.
    pub at_end: bool,
}

impl From<SideMaterialDto> for SideMaterial {
    fn from(d: SideMaterialDto) -> SideMaterial {
        let range = |r: Option<CountRangeDto>| r.map_or(CountRange::ANY, |r| CountRange::new(r.min, r.max));
        SideMaterial {
            queens: range(d.queens),
            rooks: range(d.rooks),
            bishops: range(d.bishops),
            knights: range(d.knights),
            minors: range(d.minors),
            pawns: range(d.pawns),
        }
    }
}

impl From<MaterialQueryDto> for MaterialQuery {
    fn from(d: MaterialQueryDto) -> MaterialQuery {
        MaterialQuery {
            pattern: MaterialPattern { white: d.white.into(), black: d.black.into() },
            either_color: d.either_color,
            span: Span {
                from_move: d.from_move.unwrap_or(0),
                min_positions: d.min_half_moves.unwrap_or(0),
                at_end: d.at_end,
            },
        }
    }
}
