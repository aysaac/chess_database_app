//! A small value per game (up to 16 bits), kept in a file of its own by
//! permanent id ([`GameUid`]): medals (GAME-11, `games.medals`) and marks
//! (DB-11, `games.marks`). Edits, deletion and compactions don't touch them,
//! and an app that doesn't know the file can't make it wrong (see
//! `docs/file-format.md` › `games.medals`).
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

const VERSION: u32 = 1;
const HEADER: usize = 32;
/// Where the header holds the committed entry count (u64).
const COUNT_AT: usize = 16;
/// A permanent id and a u16.
const ENTRY: usize = 18;
/// A log this long (just under 1 MB), more than half of it entries replaced
/// since, is written again.
const REWRITE_AT: u64 = 50_000;

/// What a table holds of a game.
pub(crate) trait TableValue: Copy + Default {
    const MAGIC: &'static [u8; 8];
    /// What the values are, for messages.
    const WHAT: &'static str;
    /// 0: nothing, as for a game that isn't in the table.
    fn bits(self) -> u16;
    fn from_bits(bits: u16) -> Self;
}

/// One table, read: the games that have something in it, by permanent id.
#[derive(Debug)]
pub(crate) struct UidTable<V> {
    path: PathBuf,
    /// Whether there's a file (there's none until a game gets something).
    on_disk: bool,
    /// Committed entries in the file; bytes past them are a commit cut
    /// short, which the next one writes over.
    entries: u64,
    live: HashMap<GameUid, V>,
    /// Why the file can't be read (damaged, or a newer version's): the
    /// database works without it then, and the file is left as it is.
    refused: Option<DbError>,
}

fn read_file<V: TableValue>(path: &Path) -> Result<(u64, HashMap<GameUid, V>), DbError> {
    let corrupt = |what: &str| DbError::Corrupt(format!("{}: {what}", path.display()));
    let file = File::open(path)?;
    let mut h = [0u8; HEADER];
    read_exact_at(&file, &mut h, 0).map_err(|_| corrupt("truncated header"))?;
    if &h[..8] != V::MAGIC {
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
        apply(&mut live, uid, V::from_bits(u16_at(e, 16)));
    }
    Ok((entries, live))
}

fn apply<V: TableValue>(live: &mut HashMap<GameUid, V>, uid: GameUid, value: V) {
    if value.bits() == 0 {
        live.remove(&uid);
    } else {
        live.insert(uid, value);
    }
}

pub(crate) fn encode<V: TableValue>(entries: impl Iterator<Item = (GameUid, V)>) -> Vec<u8> {
    let mut out = Vec::new();
    for (uid, value) in entries {
        out.extend_from_slice(&uid.to_bytes());
        out.extend_from_slice(&value.bits().to_le_bytes());
    }
    out
}

/// Writes a whole file at `path` with one entry a game, synced and closed.
fn write_file<V: TableValue>(path: &Path, live: &HashMap<GameUid, V>) -> Result<(), DbError> {
    let mut bytes = vec![0u8; HEADER];
    bytes[..8].copy_from_slice(V::MAGIC);
    bytes[8..12].copy_from_slice(&VERSION.to_le_bytes());
    bytes[COUNT_AT..COUNT_AT + 8].copy_from_slice(&(live.len() as u64).to_le_bytes());
    bytes.extend(encode(live.iter().map(|(u, m)| (*u, *m))));
    let file = File::create(path)?;
    write_all_at(&file, &bytes, 0)?;
    file.sync_all()?;
    Ok(())
}

impl<V: TableValue> UidTable<V> {
    /// Reads the table at `path` (empty if there's no file). It doesn't
    /// fail: one that can't be read doesn't keep the games from opening.
    pub(crate) fn open(path: &Path) -> UidTable<V> {
        let mut table = UidTable {
            path: path.to_path_buf(),
            on_disk: path.exists(),
            entries: 0,
            live: HashMap::new(),
            refused: None,
        };
        if table.on_disk {
            match read_file(path) {
                Ok((entries, live)) => (table.entries, table.live) = (entries, live),
                Err(e) => {
                    log::warn!("opening without its {}: {e}", V::WHAT);
                    table.refused = Some(e);
                }
            }
        }
        table
    }

    /// An error if the file couldn't be read.
    pub(crate) fn check(&self) -> Result<(), DbError> {
        match &self.refused {
            Some(why) => {
                Err(DbError::Invalid(format!("the {} of this database can't be read: {why}", V::WHAT)))
            }
            None => Ok(()),
        }
    }

    /// Why the file couldn't be read, if it couldn't.
    pub(crate) fn refused(&self) -> Option<&DbError> {
        self.refused.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn entries(&self) -> u64 {
        self.entries
    }

    /// How many games have something in it.
    pub(crate) fn len(&self) -> usize {
        self.live.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    pub(crate) fn get(&self, uid: GameUid) -> V {
        self.live.get(&uid).copied().unwrap_or_default()
    }

    /// Gives each game its value here (instead of the one it has) in one
    /// crash-safe commit, all of them or none: the entries are written past
    /// the committed ones and synced, then the new count, synced. The first
    /// ones, and a log that is mostly entries replaced since, make a new
    /// file (temp file + rename). Nothing in memory changes unless it worked.
    pub(crate) fn commit(&mut self, changes: &[(GameUid, V)]) -> Result<(), DbError> {
        if changes.is_empty() {
            return Ok(());
        }
        self.check()?;
        let entries = self.entries + changes.len() as u64;
        let most_live = (self.live.len() + changes.len()) as u64;
        if !self.on_disk || (entries > REWRITE_AT && entries > 2 * most_live) {
            let mut live = self.live.clone();
            for &(uid, value) in changes {
                apply(&mut live, uid, value);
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
        for &(uid, value) in changes {
            apply(&mut self.live, uid, value);
        }
        Ok(())
    }

    /// For a compaction, which keeps the games in `kept`: writes their
    /// entries at `path`. Returns whether there's a file to swap in; one
    /// that can't be read stays as it is (it names no slots, so it stays
    /// right).
    pub(crate) fn write_kept(&self, path: &Path, kept: &HashMap<GameUid, V>) -> Result<bool, DbError> {
        if !self.on_disk || self.refused.is_some() {
            return Ok(false);
        }
        write_file(path, kept)?;
        Ok(true)
    }

    /// The file is now one written whole with `live`.
    pub(crate) fn replaced(&mut self, live: HashMap<GameUid, V>) {
        self.on_disk = true;
        self.entries = live.len() as u64;
        self.live = live;
    }
}
