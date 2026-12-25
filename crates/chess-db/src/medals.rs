//! Medals on games (GAME-11), in `games.medals`.
//!
//! A medal is a small marker on a game: best game, novelty, endgame… A game
//! has any set of the sixteen, ChessBase's own, in the order of its bits
//! ([`Medals`]), so a `.cbh` import keeps them.
//!
//! They're kept by permanent id in a [`UidTable`]: edits, deletion and
//! compactions don't touch them.

use crate::uid_table::{TableValue, UidTable};

pub(crate) const MEDALS_FILE: &str = "games.medals";
/// The PGN tag that carries a game's medals: their names, comma-separated.
/// Exporting writes it and appending a game reads it.
pub const MEDALS_TAG: &str = "Medals";

/// `games.medals`, read.
pub(crate) type GameMedals = UidTable<Medals>;

impl TableValue for Medals {
    const MAGIC: &'static [u8; 8] = b"CHDBMDL1";
    const WHAT: &'static str = "medals";

    fn bits(self) -> u16 {
        self.0
    }

    fn from_bits(bits: u16) -> Medals {
        Medals(bits)
    }
}

/// A medal; its discriminant is its bit in [`Medals`]. The order is
/// ChessBase's (`docs/io-03-cbh.md`) and part of the file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Medal {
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

impl Medal {
    pub const ALL: [Medal; 16] = [
        Medal::BestGame,
        Medal::DecidedTournament,
        Medal::ModelGame,
        Medal::Novelty,
        Medal::PawnStructure,
        Medal::Strategy,
        Medal::Tactics,
        Medal::WithAttack,
        Medal::Defence,
        Medal::Sacrifice,
        Medal::Material,
        Medal::PiecePlay,
        Medal::Endgame,
        Medal::TacticalBlunder,
        Medal::StrategicalBlunder,
        Medal::UserDefined,
    ];

    /// Its name, as shown and as written in the PGN tag (don't change one:
    /// exported files hold them).
    pub fn name(self) -> &'static str {
        match self {
            Medal::BestGame => "Best game",
            Medal::DecidedTournament => "Decided tournament",
            Medal::ModelGame => "Model game",
            Medal::Novelty => "Novelty",
            Medal::PawnStructure => "Pawn structure",
            Medal::Strategy => "Strategy",
            Medal::Tactics => "Tactics",
            Medal::WithAttack => "With attack",
            Medal::Defence => "Defence",
            Medal::Sacrifice => "Sacrifice",
            Medal::Material => "Material",
            Medal::PiecePlay => "Piece play",
            Medal::Endgame => "Endgame",
            Medal::TacticalBlunder => "Tactical blunder",
            Medal::StrategicalBlunder => "Strategical blunder",
            Medal::UserDefined => "User-defined",
        }
    }
}

/// A set of medals: bit `n` is [`Medal::ALL`]`[n]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Medals(u16);

impl Medals {
    pub const NONE: Medals = Medals(0);
    pub const EVERY: Medals = Medals(u16::MAX);

    pub fn from_bits(bits: u16) -> Medals {
        Medals(bits)
    }

    pub fn bits(self) -> u16 {
        self.0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn contains(self, medal: Medal) -> bool {
        self.0 & (1 << medal as u8) != 0
    }

    /// Whether the two sets share a medal.
    pub fn intersects(self, other: Medals) -> bool {
        self.0 & other.0 != 0
    }

    pub fn with(self, other: Medals) -> Medals {
        Medals(self.0 | other.0)
    }

    pub fn without(self, other: Medals) -> Medals {
        Medals(self.0 & !other.0)
    }

    pub fn iter(self) -> impl Iterator<Item = Medal> {
        Medal::ALL.into_iter().filter(move |&m| self.contains(m))
    }

    /// The value of the PGN tag ([`MEDALS_TAG`]): `Best game, Sacrifice`.
    pub fn to_tag(self) -> String {
        self.iter().map(Medal::name).collect::<Vec<_>>().join(", ")
    }

    /// The medals a PGN tag names, or `None` unless it names only medals:
    /// a tag of the same name that means something else stays a tag.
    pub fn from_tag(value: &str) -> Option<Medals> {
        value
            .split(',')
            .map(|name| Medal::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(name.trim())))
            .collect()
    }
}

impl From<Medal> for Medals {
    fn from(medal: Medal) -> Medals {
        Medals(1 << medal as u8)
    }
}

impl FromIterator<Medal> for Medals {
    fn from_iter<I: IntoIterator<Item = Medal>>(iter: I) -> Medals {
        iter.into_iter().fold(Medals::NONE, |set, m| set.with(m.into()))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use std::collections::HashMap;

    use super::*;
    use crate::uid::{GameUid, mint, tmp_path};
    use crate::uid_table::encode;

    fn set(medals: &[Medal]) -> Medals {
        medals.iter().copied().collect()
    }

    #[test]
    fn bits_are_chessbases() {
        for (i, m) in Medal::ALL.into_iter().enumerate() {
            assert_eq!(Medals::from(m).bits(), 1 << i, "{m:?}");
        }
        assert_eq!(set(&Medal::ALL), Medals::EVERY);
    }

    #[test]
    fn a_tag_that_names_other_things_is_no_medals() {
        let some = set(&[Medal::BestGame, Medal::UserDefined]);
        assert_eq!(some.to_tag(), "Best game, User-defined");
        assert_eq!(Medals::from_tag(" best GAME,User-defined "), Some(some));
        for other in ["", ",", "Gold", "Best game, Gold", "Best game,", "BestGame"] {
            assert_eq!(Medals::from_tag(other), None, "{other:?}");
        }
    }

    proptest! {
        #[test]
        fn tags_round_trip(bits in 1u16..) {
            let medals = Medals::from_bits(bits);
            prop_assert_eq!(Medals::from_tag(&medals.to_tag()), Some(medals));
        }

        /// Any commits, read back after each: the last medals of each game.
        #[test]
        fn commits_round_trip(
            commits in prop::collection::vec(prop::collection::vec((0usize..6, any::<u16>()), 0..5), 1..6)
        ) {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(MEDALS_FILE);
            let uids = mint(6).unwrap();
            let mut medals = GameMedals::open(&path);
            let mut expected = [Medals::NONE; 6];
            for commit in commits {
                let changes: Vec<_> = commit.iter().map(|&(g, bits)| (uids[g], Medals(bits))).collect();
                medals.commit(&changes).unwrap();
                for (g, bits) in commit {
                    expected[g] = Medals(bits);
                }
                for m in [&medals, &GameMedals::open(&path)] {
                    prop_assert_eq!(uids.iter().map(|&u| m.get(u)).collect::<Vec<_>>(), expected);
                    prop_assert_eq!(m.len(), expected.iter().filter(|m| !m.is_empty()).count());
                }
            }
        }
    }

    #[test]
    fn a_commit_cut_short_is_ignored_and_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(MEDALS_FILE);
        let [a, b] = <[GameUid; 2]>::try_from(mint(2).unwrap()).unwrap();
        let mut m = GameMedals::open(&path);
        m.commit(&[]).unwrap();
        assert!(!path.exists(), "no file until a game has a medal");
        m.commit(&[(a, Medal::Novelty.into())]).unwrap();
        // Its entries written, not the count.
        let mut torn = std::fs::read(&path).unwrap();
        torn.extend(encode([(a, Medals::NONE), (b, Medals::EVERY)].into_iter()));
        torn.extend([7; 5]);
        std::fs::write(&path, &torn).unwrap();
        let mut m = GameMedals::open(&path);
        assert_eq!((m.get(a), m.get(b)), (Medal::Novelty.into(), Medals::NONE));
        m.commit(&[(b, Medal::Endgame.into())]).unwrap();
        let m = GameMedals::open(&path);
        assert_eq!((m.get(a), m.get(b)), (Medal::Novelty.into(), Medal::Endgame.into()));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(MEDALS_FILE);
        let uid = mint(1).unwrap()[0];
        GameMedals::open(&path).commit(&[(uid, Medals::EVERY)]).unwrap();
        let good = std::fs::read(&path).unwrap();
        let newer = [&good[..8], &[2], &good[9..]].concat();
        let bad_magic = [b"X", &good[1..]].concat();
        for bytes in [newer, bad_magic, good[..good.len() - 1].to_vec(), good[..10].to_vec()] {
            std::fs::write(&path, &bytes).unwrap();
            let mut m = GameMedals::open(&path);
            assert!(m.check().is_err());
            assert!(m.is_empty() && m.commit(&[(uid, Medals::NONE)]).is_err());
            assert!(!m.write_kept(&dir.path().join("new"), &HashMap::new()).unwrap());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn a_log_mostly_replaced_is_written_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(MEDALS_FILE);
        let uids = mint(20_000).unwrap();
        let all = |bits: u16| uids.iter().map(|&u| (u, Medals(bits))).collect::<Vec<_>>();
        let mut m = GameMedals::open(&path);
        for bits in 1..=5 {
            m.commit(&all(bits)).unwrap();
        }
        // The fifth commit would make 100,000 entries for 20,000 games.
        assert_eq!(m.entries(), 20_000);
        let again = GameMedals::open(&path);
        assert_eq!((again.entries(), again.get(uids[7])), (20_000, Medals(5)));
        assert!(!tmp_path(&path).exists());
    }
}
