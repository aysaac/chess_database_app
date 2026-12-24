//! Medals on games (GAME-11).

use chess_db::{Medal, Medals};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// [`Medal`], in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MedalDto {
    BestGame,
    DecidedTournament,
    ModelGame,
    Novelty,
    PawnStructure,
    Strategy,
    Tactics,
    WithAttack,
    Defence,
    Sacrifice,
    Material,
    PiecePlay,
    Endgame,
    TacticalBlunder,
    StrategicalBlunder,
    UserDefined,
}

impl From<Medal> for MedalDto {
    fn from(m: Medal) -> MedalDto {
        match m {
            Medal::BestGame => MedalDto::BestGame,
            Medal::DecidedTournament => MedalDto::DecidedTournament,
            Medal::ModelGame => MedalDto::ModelGame,
            Medal::Novelty => MedalDto::Novelty,
            Medal::PawnStructure => MedalDto::PawnStructure,
            Medal::Strategy => MedalDto::Strategy,
            Medal::Tactics => MedalDto::Tactics,
            Medal::WithAttack => MedalDto::WithAttack,
            Medal::Defence => MedalDto::Defence,
            Medal::Sacrifice => MedalDto::Sacrifice,
            Medal::Material => MedalDto::Material,
            Medal::PiecePlay => MedalDto::PiecePlay,
            Medal::Endgame => MedalDto::Endgame,
            Medal::TacticalBlunder => MedalDto::TacticalBlunder,
            Medal::StrategicalBlunder => MedalDto::StrategicalBlunder,
            Medal::UserDefined => MedalDto::UserDefined,
        }
    }
}

pub fn medal_dtos(medals: Medals) -> Vec<MedalDto> {
    medals.iter().map(MedalDto::from).collect()
}

/// The set of `medals`.
pub fn medal_set(medals: &[MedalDto]) -> Medals {
    Medal::ALL.into_iter().filter(|&m| medals.contains(&m.into())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_medal_goes_there_and_back() {
        let all = medal_dtos(Medals::EVERY);
        assert_eq!(all.len(), 16);
        assert_eq!(medal_set(&all), Medals::EVERY);
        for m in Medal::ALL {
            assert_eq!(medal_set(&[m.into()]), m.into());
            assert_eq!(format!("{m:?}"), format!("{:?}", MedalDto::from(m)));
        }
    }
}
