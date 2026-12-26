//! Medals on games (GAME-11), in `games.medals`.
//!
//! A medal is a small marker on a game: best game, novelty, endgame… A game
//! has any set of the sixteen, ChessBase's own, in the order of its bits
//! ([`Medals`]), so a `.cbh` import keeps them.
//!
//! They're keyed by permanent id ([`GameUid`]), like `games.links`: edits,
//! deletion and compactions don't touch them, and an app that doesn't know
//! the file can't make them wrong (see `docs/file-format.md` ›
//! `games.medals`).
//!
//! The file is a log: a 32-byte header whose entry count is written last,
//! then 18-byte entries, the last for a game winning. It's read when the
//! database is opened; most databases have none. No handle to it is kept.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use crate::DbError;
use crate::bytes::{u16_at, u32_at, u64_at};
use crate::io::{read_exact_at, write_all_at};
use crate::uid::{GameUid, tmp_path};

pub(crate) const MEDALS_FILE: &str = "games.medals";
/// The PGN tag that carries a game's medals: their names, comma-separated.
/// Exporting writes it and appending a game reads it.
pub const MEDALS_TAG: &str = "Medals";

const MAGIC: &[u8; 8] = b"CHDBMDL1";
const VERSION: u32 = 1;
const HEADER: usize = 32;
/// Where the header holds the committed entry count (u64).
const COUNT_AT: usize = 16;
/// A permanent id and a u16 of medal bits.
const ENTRY: usize = 18;
/// A log this long (just under 1 MB), more than half of it entries replaced
/// since, is written again.
const REWRITE_AT: u64 = 50_000;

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

/// `games.medals`, read: the games that have medals, by permanent id.
#[derive(Debug)]
pub(crate) struct GameMedals {
    path: PathBuf,
    /// Whether there's a file (there's none until a game gets a medal).
    on_disk: bool,
    /// Committed entries in the file; bytes past them are a commit cut
    /// short, which the next one writes over.
    entries: u64,
    live: HashMap<GameUid, Medals>,
    /// Why the file can't be read (damaged, or a newer version's): the
    /// database works without medals then, and the file is left as it is.
    refused: Option<String>,
}

fn read_file(path: &Path) -> Result<(u64, HashMap<GameUid, Medals>), DbError> {
    let corrupt = |what: &str| DbError::Corrupt(format!("{}: {what}", path.display()));
    let file = File::open(path)?;
    let mut h = [0u8; HEADER];
    read_exact_at(&file, &mut h, 0).map_err(|_| corrupt("truncated header"))?;
    if &h[..8] != MAGIC {
        return Err(corrupt("bad header"));
    }
    let version = u32_at(&h, 8);
    if version != VERSION {
        return Err(DbError::UnsupportedVersion(version));
    }
    let entries = u64_at(&h, COUNT_AT);
    let room = file.metadata()?.len().saturating_sub(HEADER as u64) / ENTRY as u64;
    if entries > room {
        return Err(corrupt("fewer entries than its header says"));
    }
    let mut buf = vec![0u8; entries as usize * ENTRY];
    read_exact_at(&file, &mut buf, HEADER as u64)?;
    let mut live = HashMap::new();
    for e in buf.as_chunks::<ENTRY>().0 {
        let uid = GameUid::from_bytes(e[..16].try_into().expect("16 bytes"));
        apply(&mut live, uid, Medals(u16_at(e, 16)));
    }
    Ok((entries, live))
}

fn apply(live: &mut HashMap<GameUid, Medals>, uid: GameUid, medals: Medals) {
    if medals.is_empty() {
        live.remove(&uid);
    } else {
        live.insert(uid, medals);
    }
}

fn encode(entries: impl Iterator<Item = (GameUid, Medals)>) -> Vec<u8> {
    let mut out = Vec::new();
    for (uid, medals) in entries {
        out.extend_from_slice(&uid.to_bytes());
        out.extend_from_slice(&medals.0.to_le_bytes());
    }
    out
}

/// Writes a whole file at `path` with one entry a game, synced and closed.
fn write_file(path: &Path, live: &HashMap<GameUid, Medals>) -> Result<(), DbError> {
    let mut bytes = vec![0u8; HEADER];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..12].copy_from_slice(&VERSION.to_le_bytes());
    bytes[COUNT_AT..COUNT_AT + 8].copy_from_slice(&(live.len() as u64).to_le_bytes());
    bytes.extend(encode(live.iter().map(|(u, m)| (*u, *m))));
    let file = File::create(path)?;
    write_all_at(&file, &bytes, 0)?;
    file.sync_all()?;
    Ok(())
}

impl GameMedals {
    /// Reads the medals at `path` (none if there's no file). It doesn't
    /// fail: medals that can't be read don't keep the games from opening.
    pub(crate) fn open(path: &Path) -> GameMedals {
        let mut medals = GameMedals {
            path: path.to_path_buf(),
            on_disk: path.exists(),
            entries: 0,
            live: HashMap::new(),
            refused: None,
        };
        if medals.on_disk {
            match read_file(path) {
                Ok((entries, live)) => (medals.entries, medals.live) = (entries, live),
                Err(e) => {
                    log::warn!("opening without its medals: {e}");
                    medals.refused = Some(e.to_string());
                }
            }
        }
        medals
    }

    /// An error if the file couldn't be read.
    pub(crate) fn check(&self) -> Result<(), DbError> {
        match &self.refused {
            Some(why) => Err(DbError::Invalid(format!("the medals of this database can't be read: {why}"))),
            None => Ok(()),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.live.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    pub(crate) fn get(&self, uid: GameUid) -> Medals {
        self.live.get(&uid).copied().unwrap_or_default()
    }

    /// Gives each game these medals (instead of those it has) in one
    /// crash-safe commit, all of them or none: the entries are written past
    /// the committed ones and synced, then the new count, synced. The first
    /// medals, and a log that is mostly entries replaced since, make a new
    /// file (temp file + rename). Nothing in memory changes unless it worked.
    pub(crate) fn commit(&mut self, changes: &[(GameUid, Medals)]) -> Result<(), DbError> {
        if changes.is_empty() {
            return Ok(());
        }
        self.check()?;
        let entries = self.entries + changes.len() as u64;
        let most_live = (self.live.len() + changes.len()) as u64;
        if !self.on_disk || (entries > REWRITE_AT && entries > 2 * most_live) {
            let mut live = self.live.clone();
            for &(uid, medals) in changes {
                apply(&mut live, uid, medals);
            }
            let tmp = tmp_path(&self.path);
            write_file(&tmp, &live)?;
            std::fs::rename(&tmp, &self.path)?;
            self.replaced(live);
            return Ok(());
        }
        let file = OpenOptions::new().read(true).write(true).open(&self.path)?;
        let at = HEADER as u64 + self.entries * ENTRY as u64;
        write_all_at(&file, &encode(changes.iter().copied()), at)?;
        file.sync_data()?;
        write_all_at(&file, &entries.to_le_bytes(), COUNT_AT as u64)?;
        file.sync_data()?;
        self.entries = entries;
        for &(uid, medals) in changes {
            apply(&mut self.live, uid, medals);
        }
        Ok(())
    }

    /// For a compaction, which keeps the games in `kept`: writes their
    /// medals at `path`. Returns whether there's a file to swap in; one
    /// that can't be read stays as it is (it names no slots, so it stays
    /// right).
    pub(crate) fn write_kept(&self, path: &Path, kept: &HashMap<GameUid, Medals>) -> Result<bool, DbError> {
        if !self.on_disk || self.refused.is_some() {
            return Ok(false);
        }
        write_file(path, kept)?;
        Ok(true)
    }

    /// The file is now one written whole with `live`.
    pub(crate) fn replaced(&mut self, live: HashMap<GameUid, Medals>) {
        self.on_disk = true;
        self.entries = live.len() as u64;
        self.live = live;
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::uid::mint;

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
        assert_eq!(m.entries, 20_000);
        let again = GameMedals::open(&path);
        assert_eq!((again.entries, again.get(uids[7])), (20_000, Medals(5)));
        assert!(!tmp_path(&path).exists());
    }
}
