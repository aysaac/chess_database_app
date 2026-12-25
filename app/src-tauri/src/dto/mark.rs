//! Marks on games (DB-11).

use chess_db::{Mark, Marks};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// [`Mark`], in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MarkDto {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Favourite,
    ToDo,
    Checked,
}

impl From<Mark> for MarkDto {
    fn from(m: Mark) -> MarkDto {
        match m {
            Mark::Red => MarkDto::Red,
            Mark::Orange => MarkDto::Orange,
            Mark::Yellow => MarkDto::Yellow,
            Mark::Green => MarkDto::Green,
            Mark::Blue => MarkDto::Blue,
            Mark::Purple => MarkDto::Purple,
            Mark::Favourite => MarkDto::Favourite,
            Mark::ToDo => MarkDto::ToDo,
            Mark::Checked => MarkDto::Checked,
        }
    }
}

pub fn mark_dtos(marks: Marks) -> Vec<MarkDto> {
    marks.iter().map(MarkDto::from).collect()
}

/// The set of `marks`.
pub fn mark_set(marks: &[MarkDto]) -> Marks {
    Mark::ALL.into_iter().filter(|&m| marks.contains(&m.into())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mark_goes_there_and_back() {
        assert_eq!(mark_set(&mark_dtos(Marks::EVERY)), Marks::EVERY);
        for m in Mark::ALL {
            assert_eq!(mark_set(&[m.into()]), m.into());
            assert_eq!(format!("{m:?}"), format!("{:?}", MarkDto::from(m)));
        }
    }
}
