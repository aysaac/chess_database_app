//! A database is a directory `Name.chessdb/` holding:
//!
//! - `db.meta`: text file with format version and a random id.
//! - `games.idx`: 64-byte header + one 64-byte [`IndexRecord`] per game.
//! - `games.blob`: 16-byte header + append-only game blobs.
//! - `players.names`, `events.names`, `sites.names`, `annotators.names`.
//! - `games.ids`, `games.origins`: each game's permanent id, and the id a
//!   copied game has in the database it came from (see [`crate::uid`]).
//! - `games.links`: games linked to Lichess study chapters (NET-13), by
//!   permanent id; only once one was (see [`crate::links`]).
//! - `games.medals`: games' medals (GAME-11), by permanent id; only once
//!   one was given (see [`crate::medals`]).
//! - `games.marks`: the user's marks on games (DB-11), likewise (see
//!   [`crate::marks`]).
//! - `.lock`: held exclusively while the database is open (single writer).
//! - Derived, rebuildable files: the position index and opening
//!   classification (see [`crate::positions`]).
//!
//! Commit protocol (crash safety): blobs → fsync → names → fsync →
//! permanent ids → fsync → origins of copies → fsync → links of games
//! appended linked → fsync → their committed end → fsync → medals of games
//! appended with some, then their marks, likewise → index records → fsync → committed count
//! in the index header → fsync. On open, index records and ids beyond the
//! committed count are truncated; unreferenced blob bytes, and origins,
//! links, medals and marks of ids no game has, are harmless garbage.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chess_core::game::{Game, GameResult, Headers};

use crate::blob::{date_round_eco, decode_game, encode_game};
use crate::bytes::u64_at;
use crate::io::{read_exact_at, write_all_at};
use crate::links::{LINKS_FILE, LinkedGame, Links, StudyLink, check_link};
use crate::marks::{GameMarks, MARKS_FILE, Marks};
use crate::medals::{GameMedals, MEDALS_FILE, MEDALS_TAG, Medals};
use crate::names::NameTable;
use crate::positions::PositionIndex;
use crate::record::{
    FLAG_ANNOTATIONS, FLAG_COMMENTS, FLAG_DELETED, FLAG_SETUP, FLAG_VARIATIONS, IndexRecord, RECORD_SIZE,
    pack_date, pack_eco, pack_round, result_from_u8, result_to_u8, unpack_date, unpack_eco, unpack_round,
};
use crate::sort::{SortKey, SortSpec, list_id};
use crate::uid::{GameUid, IDS_FILE, IdsFile, ORIGINS_FILE, Origins, UidIndex, mint, tmp_path};
use crate::{DbError, GameId};

pub const EXTENSION: &str = "chessdb";
/// Version in `db.meta`. 2: games replaced are recorded in
/// `positions.dirty` (older versions didn't, so they must not open it).
/// 3: every game has a permanent id in `games.ids` (an older version would
/// add, compact or copy games without keeping them, so it must not open
/// it either).
pub(crate) const META_VERSION: u32 = 3;
/// Version in the headers of `games.idx` and `games.blob`.
pub(crate) const FORMAT_VERSION: u32 = 1;

pub(crate) const IDX_MAGIC: &[u8; 8] = b"CHDBIDX1";
pub(crate) const IDX_HEADER: u64 = 64;
pub(crate) const IDX_COUNT_OFFSET: u64 = 16;

pub(crate) const BLOB_MAGIC: &[u8; 8] = b"CHDBBLOB";
pub(crate) const BLOB_HEADER: u64 = 16;

pub(crate) const META_FILE: &str = "db.meta";
pub(crate) const IDX_FILE: &str = "games.idx";
pub(crate) const BLOB_FILE: &str = "games.blob";
const LOCK_FILE: &str = ".lock";
/// Present while a compaction swaps in its new files (see [`Database::compact`]).
pub(crate) const COMPACT_MARKER: &str = "compact.commit";
pub(crate) const NEW_SUFFIX: &str = ".new";

/// Which name table a field uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameKind {
    Player = 0,
    Event = 1,
    Site = 2,
    Annotator = 3,
}

pub(crate) const NAME_FILES: [&str; 4] = ["players.names", "events.names", "sites.names", "annotators.names"];

/// A game list row, resolved from the index record without reading the blob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameRow {
    pub id: GameId,
    pub white: String,
    pub white_elo: Option<u16>,
    pub black: String,
    pub black_elo: Option<u16>,
    pub result: GameResult,
    pub date: String,
    pub event: String,
    pub site: String,
    pub round: String,
    pub eco: String,
    pub annotator: String,
    pub plies: u16,
    pub deleted: bool,
    pub has_variations: bool,
    pub has_comments: bool,
    pub has_annotations: bool,
    pub has_setup: bool,
    /// Opening from the classification (OPEN-11), when the index has it.
    pub opening: Option<&'static chess_core::openings::Opening>,
    pub medals: Medals,
    pub marks: Marks,
}

/// A game ready to be stored: encoded blob plus what the index record
/// needs. Holding these instead of full [`Game`] trees keeps import batches
/// small.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedGame {
    headers: Headers,
    flags: u32,
    plies: u16,
    blob: Vec<u8>,
    /// The permanent id of the game this is a copy of, in its database.
    origin: Option<GameUid>,
    /// Its link to a study chapter (NET-13), committed with it.
    link: Option<Box<StudyLink>>,
    /// Its medals (GAME-11), committed with it.
    medals: Medals,
    /// Its marks (DB-11), committed with it.
    marks: Marks,
}

/// The record flags that say what a game holds.
const CONTENT_FLAGS: u32 = FLAG_VARIATIONS | FLAG_COMMENTS | FLAG_ANNOTATIONS | FLAG_SETUP;

fn content_flags(game: &Game) -> u32 {
    let mut flags = 0;
    if game.has_variations() {
        flags |= FLAG_VARIATIONS;
    }
    if game.has_comments() {
        flags |= FLAG_COMMENTS;
    }
    if game.setup.is_some() {
        flags |= FLAG_SETUP;
    }
    if game.preorder().iter().any(|&id| {
        let n = game.node(id);
        !n.nags.is_empty() || !n.shapes.is_empty()
    }) {
        flags |= FLAG_ANNOTATIONS;
    }
    flags
}

fn plies_of(game: &Game) -> u16 {
    game.mainline_len().min(u16::MAX as usize) as u16
}

/// `rec` with the fields its game's blob also tells (what the game holds,
/// its length, date, round and ECO) as `game`, decoded from it, has them:
/// what the record must be (DB-12).
pub(crate) fn matching_record(rec: &IndexRecord, game: &Game) -> IndexRecord {
    let (round, subround) = pack_round(&game.headers.round);
    IndexRecord {
        flags: rec.flags & !CONTENT_FLAGS | content_flags(game),
        plies: plies_of(game),
        date: pack_date(&game.headers.date),
        round,
        subround,
        eco: pack_eco(&game.headers.eco),
        ..*rec
    }
}

impl PreparedGame {
    /// A `Medals` tag that names medals (as exporting writes it, GAME-11)
    /// becomes the game's medals rather than one of its tags.
    pub fn new(game: &Game) -> PreparedGame {
        let tagged = game.headers.get_extra(MEDALS_TAG).and_then(Medals::from_tag);
        if let Some(medals) = tagged {
            let mut game = game.clone();
            game.headers.extra.retain(|(name, _)| name != MEDALS_TAG);
            return PreparedGame::new(&game).with_medals(medals);
        }
        // Extra tags live in the blob only.
        let headers = Headers { extra: Vec::new(), ..game.headers.clone() };
        PreparedGame {
            headers,
            flags: content_flags(game),
            plies: plies_of(game),
            blob: encode_game(game),
            origin: None,
            link: None,
            medals: Medals::NONE,
            marks: Marks::NONE,
        }
    }

    /// This game as a copy of the game with permanent id `origin` in
    /// another database: appended, it gets its own permanent id, and
    /// [`Database::origin`] gives `origin`.
    pub fn with_origin(self, origin: GameUid) -> PreparedGame {
        PreparedGame { origin: Some(origin), ..self }
    }

    /// This game linked to a study chapter (NET-13): appended, its link is
    /// committed with it, as [`Database::set_link`] would set it, so a
    /// chapter pulled in is never there without its link. A copy
    /// ([`Database::read_prepared`]) has none.
    pub fn with_link(self, link: StudyLink) -> PreparedGame {
        PreparedGame { link: Some(Box::new(link)), ..self }
    }

    /// This game with these medals (GAME-11), instead of any it had.
    pub fn with_medals(self, medals: Medals) -> PreparedGame {
        PreparedGame { medals, ..self }
    }

    /// This game with these marks (DB-11), instead of any it had.
    pub fn with_marks(self, marks: Marks) -> PreparedGame {
        PreparedGame { marks, ..self }
    }
}

/// What the opening tree needs of each game, kept in memory once used so a
/// tree over a million games needs no record reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GameStat {
    pub white_elo: u16,
    pub black_elo: u16,
    pub year: u16,
    /// 0 unknown, 1 White won, 2 Black won, 3 draw.
    pub result: u8,
    pub deleted: bool,
}

impl GameStat {
    fn of(r: &IndexRecord) -> GameStat {
        GameStat {
            white_elo: r.white_elo,
            black_elo: r.black_elo,
            year: (r.date >> 9) as u16,
            result: r.result,
            deleted: r.is_deleted(),
        }
    }
}

/// What [`Database::compact`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactSummary {
    pub kept: u32,
    pub removed: u32,
    pub bytes_before: u64,
    pub bytes_after: u64,
    /// New id of every old game id; `None` for removed (deleted) games.
    pub mapping: Vec<Option<GameId>>,
}

/// Finishes or rolls back a compaction interrupted by a crash: with the
/// commit marker, the new files replace the old ones; without it, the new
/// files are incomplete and are deleted.
fn recover_compaction(dir: &Path) -> Result<(), DbError> {
    let committed = dir.join(COMPACT_MARKER).exists();
    let files = [IDX_FILE, BLOB_FILE, IDS_FILE, ORIGINS_FILE, LINKS_FILE, MEDALS_FILE, MARKS_FILE]
        .into_iter()
        .chain(NAME_FILES);
    for name in files {
        let new = dir.join(format!("{name}{NEW_SUFFIX}"));
        if new.exists() {
            if committed {
                std::fs::rename(&new, dir.join(name))?;
            } else {
                std::fs::remove_file(&new)?;
            }
        }
    }
    if committed {
        log::warn!("finished an interrupted compaction of {}", dir.display());
        PositionIndex::remove_files(dir)?;
        std::fs::remove_file(dir.join(COMPACT_MARKER))?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbInfo {
    pub name: String,
    pub path: PathBuf,
    pub id: String,
    pub games: u32,
    pub players: u32,
    pub events: u32,
    pub size_bytes: u64,
    /// Games with medals (GAME-11).
    pub medals: u32,
    /// Games with marks (DB-11).
    pub marks: u32,
}

/// A database's game count and size on disk, read without opening it
/// ([`Database::summary`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DbSummary {
    pub games: u32,
    pub size_bytes: u64,
}

pub struct Database {
    dir: PathBuf,
    id: String,
    // Held for the lifetime of the database; dropping it releases the lock.
    _lock: DirLock,
    idx: File,
    blob: File,
    names: [NameTable; 4],
    /// Each game's permanent id, by slot.
    ids: IdsFile,
    origins: Origins,
    /// Slots by permanent id, built on first use and kept up to date after.
    uid_index: Option<UidIndex>,
    /// Links to study chapters (NET-13), read on first use.
    links: Option<Links>,
    medals: GameMedals,
    marks: GameMarks,
    /// Bumped when marks change: a list sorted by them is out of date then.
    marks_version: u64,
    count: u32,
    blob_len: u64,
    sorts: HashMap<SortSpec, CachedSort>,
    /// Bumped when cached sort orders become invalid (game replaced).
    sort_epoch: u64,
    generation: u64,
    /// Bumped by each compaction, which renumbers the games: a position
    /// index built across one is stale (SRCH-04, DB-06).
    compactions: u64,
    positions: PositionIndex,
    stats: Option<Vec<GameStat>>,
    /// Games per name id (deleted games excluded), with the generation
    /// they were counted at.
    name_counts: HashMap<NameKind, (u64, Arc<Vec<u32>>)>,
    name_ranks: HashMap<NameKind, (u64, Arc<Vec<u32>>)>,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database").field("dir", &self.dir).field("count", &self.count).finish()
    }
}

fn random_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..2u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()),
        );
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// The lock on a database's folder (its `LOCK_FILE`), held while it's open.
///
/// Dropping it unlocks the file before closing it. Closing alone isn't
/// enough on Unix: a process that another thread is starting holds a copy of
/// every descriptor from its fork until it runs its program, and an flock
/// lasts while any copy is open. The database then stayed locked for that
/// moment, so reopening it right after closing it could fail with `Locked`
/// while an engine started (the `chess-app` tests did, 1 run in 2 at worst;
/// `tests/lock_race.rs`). Unlocking releases it at once, copies or not.
pub(crate) struct DirLock(File);

impl Drop for DirLock {
    fn drop(&mut self) {
        // An error leaves it to the close, which releases it once no copy is left.
        let _ = self.0.unlock();
    }
}

pub(crate) fn lock_dir(dir: &Path) -> Result<DirLock, DbError> {
    let lock =
        OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join(LOCK_FILE))?;
    match lock.try_lock() {
        Ok(()) => Ok(DirLock(lock)),
        Err(std::fs::TryLockError::WouldBlock) => Err(DbError::Locked(dir.to_path_buf())),
        Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

/// Writes a whole small file atomically (temp file + rename).
fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), DbError> {
    let tmp = path.with_extension("tmp");
    {
        let f = File::create(&tmp)?;
        write_all_at(&f, contents, 0)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub(crate) fn header(magic: &[u8; 8], size: u64) -> Vec<u8> {
    let mut h = Vec::with_capacity(size as usize);
    h.extend_from_slice(magic);
    h.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    if size >= 24 {
        h.extend_from_slice(&(RECORD_SIZE as u32).to_le_bytes());
    }
    h.resize(size as usize, 0);
    h
}

/// The format version and id in `dir`'s `db.meta`, if it's a database this
/// version can open.
pub(crate) fn read_meta(dir: &Path) -> Result<(u32, String), DbError> {
    // Only a missing or unreadable-as-text `db.meta` says it isn't a
    // database; a permission or sharing error is an error to report.
    let meta = std::fs::read_to_string(dir.join(META_FILE)).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData => {
            DbError::NotADatabase(dir.to_path_buf())
        }
        _ => DbError::Io(e),
    })?;
    let mut lines = meta.lines();
    let version = lines
        .next()
        .and_then(|l| l.strip_prefix("chessdb "))
        .and_then(|v| v.trim().parse::<u32>().ok())
        .ok_or_else(|| DbError::NotADatabase(dir.to_path_buf()))?;
    if !(1..=META_VERSION).contains(&version) {
        return Err(DbError::UnsupportedVersion(version));
    }
    let id = lines.find_map(|l| l.strip_prefix("id ")).unwrap_or_default().trim().to_owned();
    Ok((version, id))
}

/// The committed game count in an index file's header, checked against the
/// records the file holds, and the length the file should have: records
/// past the count are uncommitted (see the commit protocol above).
fn committed_count(idx: &File) -> Result<(u32, u64), DbError> {
    let mut count_buf = [0u8; 8];
    read_exact_at(idx, &mut count_buf, IDX_COUNT_OFFSET)?;
    let count = u64_at(&count_buf, 0);
    // A damaged count can be anything.
    let expected_len = count.saturating_mul(RECORD_SIZE as u64).saturating_add(IDX_HEADER);
    let idx_len = idx.metadata()?.len();
    if idx_len < expected_len {
        return Err(DbError::Corrupt(format!(
            "index holds {} records but header says {count}",
            idx_len.saturating_sub(IDX_HEADER) / RECORD_SIZE as u64
        )));
    }
    let count = u32::try_from(count).map_err(|_| DbError::Corrupt("game count too large".into()))?;
    Ok((count, expected_len))
}

/// The total size of the files in `dir`, less a compaction's `.new` files:
/// counting them made a database read about twice its size while it was
/// compacted. After a crash in a compaction's swap (until the next open
/// finishes it), that counts the old files of those not renamed yet.
fn dir_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| !e.file_name().to_string_lossy().ends_with(NEW_SUFFIX))
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

fn check_header(file: &File, magic: &[u8; 8], what: &Path) -> Result<(), DbError> {
    let mut buf = [0u8; 12];
    read_exact_at(file, &mut buf, 0)
        .map_err(|_| DbError::Corrupt(format!("{} is truncated", what.display())))?;
    if &buf[..8] != magic {
        return Err(DbError::Corrupt(format!("{} has a bad header", what.display())));
    }
    let version = u32::from_le_bytes(buf[8..12].try_into().expect("4 bytes"));
    if version != FORMAT_VERSION {
        return Err(DbError::UnsupportedVersion(version));
    }
    Ok(())
}

impl Database {
    /// The directory [`create`](Self::create) uses for `path`: `path` with
    /// `.chessdb` added unless it ends in it.
    pub fn dir_for(path: &Path) -> PathBuf {
        if path.extension().is_some_and(|e| e == EXTENSION) {
            path.to_path_buf()
        } else {
            let mut name = path.as_os_str().to_owned();
            name.push(".");
            name.push(EXTENSION);
            PathBuf::from(name)
        }
    }

    /// Creates a new, empty database directory. `path` should end in
    /// `.chessdb`; the extension is added if missing.
    pub fn create(path: &Path) -> Result<Database, DbError> {
        let dir = Database::dir_for(path);
        if dir.exists() {
            return Err(DbError::AlreadyExists(dir));
        }
        std::fs::create_dir_all(&dir)?;
        let lock = lock_dir(&dir)?;
        let id = random_id();
        write_atomic(&dir.join(META_FILE), format!("chessdb {META_VERSION}\nid {id}\n").as_bytes())?;

        let create = |name: &str, contents: &[u8]| -> Result<File, DbError> {
            let f = OpenOptions::new().read(true).write(true).create_new(true).open(dir.join(name))?;
            write_all_at(&f, contents, 0)?;
            f.sync_all()?;
            Ok(f)
        };
        let idx = create(IDX_FILE, &header(IDX_MAGIC, IDX_HEADER))?;
        let blob = create(BLOB_FILE, &header(BLOB_MAGIC, BLOB_HEADER))?;
        let names = [
            NameTable::create(&dir.join(NAME_FILES[0]))?,
            NameTable::create(&dir.join(NAME_FILES[1]))?,
            NameTable::create(&dir.join(NAME_FILES[2]))?,
            NameTable::create(&dir.join(NAME_FILES[3]))?,
        ];
        let ids = IdsFile::create(&dir.join(IDS_FILE))?;
        let origins = Origins::create(&dir.join(ORIGINS_FILE))?;
        let positions = PositionIndex::open(&dir)?;
        let medals = GameMedals::open(&dir.join(MEDALS_FILE));
        let marks = GameMarks::open(&dir.join(MARKS_FILE));
        Ok(Database {
            dir,
            id,
            _lock: lock,
            idx,
            blob,
            names,
            ids,
            origins,
            uid_index: None,
            links: None,
            medals,
            marks,
            marks_version: 0,
            count: 0,
            blob_len: BLOB_HEADER,
            sorts: HashMap::new(),
            sort_epoch: 0,
            generation: 0,
            compactions: 0,
            positions,
            stats: None,
            name_counts: HashMap::new(),
            name_ranks: HashMap::new(),
        })
    }

    pub fn open(path: &Path) -> Result<Database, DbError> {
        let dir = path.to_path_buf();
        // Checked before locking, which would leave a `.lock` in a folder
        // that isn't a database.
        read_meta(&dir)?;
        let lock = lock_dir(&dir)?;
        // Read again under the lock: another handle may have upgraded the
        // database and handed out its permanent ids in between, and an
        // upgrade from the version read before would replace them all.
        let (version, id) = read_meta(&dir)?;
        recover_compaction(&dir)?;
        let open = |name: &str| OpenOptions::new().read(true).write(true).open(dir.join(name));
        let idx = open(IDX_FILE)?;
        let blob = open(BLOB_FILE)?;
        check_header(&idx, IDX_MAGIC, &dir.join(IDX_FILE))?;
        check_header(&blob, BLOB_MAGIC, &dir.join(BLOB_FILE))?;

        let (count, expected_len) = committed_count(&idx)?;
        if idx.metadata()?.len() > expected_len {
            log::warn!("dropping uncommitted index records in {}", dir.display());
            idx.set_len(expected_len)?;
        }
        let blob_len = blob.metadata()?.len();
        for name in
            NAME_FILES.into_iter().chain([IDS_FILE, ORIGINS_FILE, LINKS_FILE, MEDALS_FILE, MARKS_FILE])
        {
            // Left over from a rename interrupted before its swap.
            let _ = std::fs::remove_file(tmp_path(&dir.join(name)));
        }
        for name in [META_FILE, COMPACT_MARKER] {
            // `write_atomic`'s, likewise (`db.tmp`, `compact.tmp`).
            let _ = std::fs::remove_file(dir.join(name).with_extension("tmp"));
        }
        if version < META_VERSION {
            // Version 1 had no position index, version 2 no permanent ids.
            // Every game gets one now. A `games.ids` already there is from
            // an upgrade a crash cut short (before the version below was
            // written), and an older app may have changed the games since:
            // it's replaced. No id was handed out before the version is 3.
            log::info!(
                "upgrading {} to format version {META_VERSION}: permanent ids for {count} games",
                dir.display()
            );
            IdsFile::write_fresh(&dir.join(IDS_FILE), count)?;
            Origins::write_empty(&dir.join(ORIGINS_FILE))?;
            // Study links (NET-13), medals (GAME-11) and marks (DB-11) name
            // the ids made before (a version 3 database set back to 2 by
            // hand): none of them is a game's now.
            for (name, what) in
                [(LINKS_FILE, "links to study chapters"), (MEDALS_FILE, "medals"), (MARKS_FILE, "marks")]
            {
                if dir.join(name).exists() {
                    log::warn!("{}: its {what} named the old ids: dropped", dir.display());
                    std::fs::remove_file(dir.join(name))?;
                }
            }
            write_atomic(&dir.join(META_FILE), format!("chessdb {META_VERSION}\nid {id}\n").as_bytes())?;
        }
        let ids = IdsFile::open(&dir.join(IDS_FILE), count)?;
        let origins = Origins::open(&dir.join(ORIGINS_FILE))?;
        let names = [
            NameTable::open(&dir.join(NAME_FILES[0]))?,
            NameTable::open(&dir.join(NAME_FILES[1]))?,
            NameTable::open(&dir.join(NAME_FILES[2]))?,
            NameTable::open(&dir.join(NAME_FILES[3]))?,
        ];
        let positions = PositionIndex::open(&dir)?;
        let medals = GameMedals::open(&dir.join(MEDALS_FILE));
        let marks = GameMarks::open(&dir.join(MARKS_FILE));
        Ok(Database {
            dir,
            id,
            _lock: lock,
            idx,
            blob,
            names,
            ids,
            origins,
            uid_index: None,
            links: None,
            medals,
            marks,
            marks_version: 0,
            count,
            blob_len,
            sorts: HashMap::new(),
            sort_epoch: 0,
            generation: 0,
            compactions: 0,
            positions,
            stats: None,
            name_counts: HashMap::new(),
            name_ranks: HashMap::new(),
        })
    }

    /// Whether the folder at `path` is a database, going by its `db.meta`
    /// alone: also one of a version this app can't open, so opening it says
    /// so. Safe for a database that's open.
    pub fn is_database(path: &Path) -> bool {
        !matches!(read_meta(path), Err(DbError::NotADatabase(_)))
    }

    /// The game count and size of the database at `path`, as
    /// [`info`](Self::info) gives them, without opening it (DB-07's library
    /// lists them for every recent database). It reads the committed count
    /// in the index header and takes no lock, so it stays quick however
    /// big the database is (opening one of a million games takes about
    /// half a second) and works while another process has it open. It
    /// checks only `db.meta` and the index: it fails on a folder that isn't
    /// a database, a format this version can't read, and an index with a
    /// bad header or fewer records than its count. It doesn't look at
    /// `games.blob` or the name files, so `open` can still fail where it
    /// succeeds.
    ///
    /// It opens `games.idx` for a moment. Don't call it for a database this
    /// process has open: a compaction renames its new files over the old
    /// ones, which Windows can refuse while another handle has one open;
    /// ask the open [`Database`] instead.
    pub fn summary(path: &Path) -> Result<DbSummary, DbError> {
        read_meta(path)?;
        // After a crash during a compaction's swap, the next open finishes
        // it with the new index (see `recover_compaction`).
        let mut idx_path = path.join(IDX_FILE);
        let new_idx = path.join(format!("{IDX_FILE}{NEW_SUFFIX}"));
        if path.join(COMPACT_MARKER).exists() && new_idx.exists() {
            idx_path = new_idx;
        }
        let idx = File::open(&idx_path)?;
        check_header(&idx, IDX_MAGIC, &idx_path)?;
        let (games, _) = committed_count(&idx)?;
        Ok(DbSummary { games, size_bytes: dir_size(path) })
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }

    pub fn name(&self) -> String {
        self.dir.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    /// Increases on every change (append, replace, delete flag).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// How many times this handle compacted the database (see
    /// [`update_position_index`](crate::update_position_index)).
    pub fn compactions(&self) -> u64 {
        self.compactions
    }

    /// Fails with [`DbError::Compacted`] if game ids read when
    /// [`compactions`](Self::compactions) was that many mean other games by
    /// now. For ids kept while the database wasn't locked: checked under the
    /// lock they're used in.
    pub fn check_numbering(&self, compactions: u64) -> Result<(), DbError> {
        if self.compactions == compactions { Ok(()) } else { Err(DbError::Compacted) }
    }

    pub fn names(&self, kind: NameKind) -> &NameTable {
        &self.names[kind as usize]
    }

    /// The position index (possibly not built yet).
    pub fn positions(&self) -> &PositionIndex {
        &self.positions
    }

    pub(crate) fn positions_mut(&mut self) -> &mut PositionIndex {
        &mut self.positions
    }

    pub fn info(&self) -> DbInfo {
        let size_bytes = dir_size(&self.dir);
        DbInfo {
            name: self.name(),
            path: self.dir.clone(),
            id: self.id.clone(),
            games: self.count,
            players: self.names[NameKind::Player as usize].len() as u32 - 1,
            events: self.names[NameKind::Event as usize].len() as u32 - 1,
            size_bytes,
            medals: self.medals.len() as u32,
            marks: self.marks.len() as u32,
        }
    }

    // ---- writing ----------------------------------------------------------

    fn make_record(&mut self, game: &PreparedGame, blob_offset: u64) -> IndexRecord {
        let h = &game.headers;
        let (round, subround) = pack_round(&h.round);
        IndexRecord {
            blob_offset,
            blob_len: game.blob.len() as u32,
            flags: game.flags,
            white: self.names[NameKind::Player as usize].intern(&h.white),
            black: self.names[NameKind::Player as usize].intern(&h.black),
            event: self.names[NameKind::Event as usize].intern(&h.event),
            site: self.names[NameKind::Site as usize].intern(&h.site),
            annotator: self.names[NameKind::Annotator as usize].intern(&h.annotator),
            date: pack_date(&h.date),
            round,
            subround,
            white_elo: h.white_elo.unwrap_or(0),
            black_elo: h.black_elo.unwrap_or(0),
            result: result_to_u8(h.result),
            eco: pack_eco(&h.eco),
            plies: game.plies,
        }
    }

    fn write_blobs(&mut self, blobs: &[&[u8]]) -> Result<Vec<u64>, DbError> {
        let mut offsets = Vec::with_capacity(blobs.len());
        let mut buf = Vec::with_capacity(blobs.iter().map(|b| b.len()).sum());
        for b in blobs {
            offsets.push(self.blob_len + buf.len() as u64);
            buf.extend_from_slice(b);
        }
        write_all_at(&self.blob, &buf, self.blob_len)?;
        self.blob.sync_data()?;
        self.blob_len += buf.len() as u64;
        Ok(offsets)
    }

    fn flush_names(&mut self) -> Result<(), DbError> {
        for t in &mut self.names {
            t.flush()?;
        }
        Ok(())
    }

    fn write_count(&mut self, count: u32) -> Result<(), DbError> {
        write_all_at(&self.idx, &u64::from(count).to_le_bytes(), IDX_COUNT_OFFSET)?;
        self.idx.sync_data()?;
        self.count = count;
        Ok(())
    }

    /// Appends prepared games in one crash-safe commit (the batch path used
    /// by imports).
    pub fn append_prepared(&mut self, games: &[PreparedGame]) -> Result<std::ops::Range<GameId>, DbError> {
        let first = self.count;
        if games.is_empty() {
            return Ok(first..first);
        }
        // Links (NET-13) are checked before anything is written.
        let linked: Vec<(usize, &StudyLink)> =
            games.iter().enumerate().filter_map(|(i, g)| Some((i, g.link.as_deref()?))).collect();
        if !linked.is_empty() {
            self.check_chapters_free(linked.iter().map(|&(_, l)| (None, l)))?;
        }
        if games.iter().any(|g| !g.medals.is_empty()) {
            self.medals.check()?;
        }
        if games.iter().any(|g| !g.marks.is_empty()) {
            self.marks.check()?;
        }
        let blobs: Vec<&[u8]> = games.iter().map(|g| g.blob.as_slice()).collect();
        let offsets = self.write_blobs(&blobs)?;
        let mut records = Vec::with_capacity(games.len() * RECORD_SIZE);
        let mut new_stats = Vec::with_capacity(games.len());
        for (game, offset) in games.iter().zip(offsets) {
            let rec = self.make_record(game, offset);
            new_stats.push(GameStat::of(&rec));
            records.extend_from_slice(&rec.encode());
        }
        self.flush_names()?;
        // New permanent ids, and the origins of copies, before the records:
        // a committed game always has its id.
        let uids = mint(games.len())?;
        self.ids.put(first, &uids)?;
        self.ids.sync()?;
        let origins: Vec<(GameUid, GameUid)> =
            games.iter().zip(&uids).filter_map(|(g, uid)| Some((*uid, g.origin?))).collect();
        if !origins.is_empty() {
            self.origins.append(&origins)?;
        }
        if !linked.is_empty() {
            let changes: Vec<_> = linked.iter().map(|&(i, l)| (uids[i], Some(l))).collect();
            self.commit_links(&changes)?;
        }
        let medals: Vec<_> = games
            .iter()
            .zip(&uids)
            .filter(|(g, _)| !g.medals.is_empty())
            .map(|(g, u)| (*u, g.medals))
            .collect();
        self.medals.commit(&medals)?;
        let marks: Vec<_> = games
            .iter()
            .zip(&uids)
            .filter(|(g, _)| !g.marks.is_empty())
            .map(|(g, u)| (*u, g.marks))
            .collect();
        self.marks.commit(&marks)?;
        if !marks.is_empty() {
            self.marks_version += 1;
        }
        write_all_at(&self.idx, &records, IDX_HEADER + u64::from(first) * RECORD_SIZE as u64)?;
        self.idx.sync_data()?;
        self.write_count(first + games.len() as u32)?;
        if let Some(stats) = &mut self.stats {
            stats.extend(new_stats);
        }
        if let Some(index) = &mut self.uid_index {
            for (uid, slot) in uids.into_iter().zip(first..) {
                index.insert(uid, slot);
            }
        }
        self.generation += 1;
        Ok(first..self.count)
    }

    pub fn append(&mut self, game: &Game) -> Result<GameId, DbError> {
        Ok(self.append_prepared(&[PreparedGame::new(game)])?.start)
    }

    /// Replaces a game: the new blob is appended and the record repointed.
    /// The deleted flag is kept, and so are its marks ([`marks`](Self::marks))
    /// and its medals ([`medals`](Self::medals)): a `Medals` tag in `game`,
    /// there since it was read from PGN, is dropped.
    pub fn replace(&mut self, id: GameId, game: &Game) -> Result<(), DbError> {
        let old = self.record(id)?;
        let prepared = PreparedGame::new(game);
        let offset = self.write_blobs(&[&prepared.blob])?[0];
        let mut rec = self.make_record(&prepared, offset);
        rec.flags |= old.flags & FLAG_DELETED;
        self.flush_names()?;
        // Before the record points at the new game: the index must never
        // trust entries of a changed game.
        self.positions.mark_dirty(id)?;
        // Header edits may change any sort order.
        self.update_records(true, |db, tried| {
            *tried += 1;
            db.put_record(id, &rec)
        })?;
        Ok(())
    }

    /// Replaces games whose annotations changed (evaluations, symbols,
    /// comments, variations, the annotator) but not their moves, in one
    /// crash-safe commit: a batch analysis (ANL-03) stores many games one
    /// after the other. Unlike [`replace`](Self::replace) it keeps the
    /// position index's entries, and the sort orders unless a header they
    /// sort by changed, so the list and the tree stay as fast while it runs.
    /// Fails, writing nothing, if a game's main line is another one. Deleted
    /// flags are kept.
    pub fn replace_annotations(&mut self, games: &[(GameId, Game)]) -> Result<(), DbError> {
        if games.is_empty() {
            return Ok(());
        }
        let mut headers = false;
        let mut writes = Vec::with_capacity(games.len());
        for (id, game) in games {
            let old = self.record(*id)?;
            let prepared = PreparedGame::new(game);
            if crate::blob::mainline(&self.blob_of(&old)?)? != crate::blob::mainline(&prepared.blob)? {
                return Err(DbError::Invalid(format!("game {id}'s moves changed, not only its annotations")));
            }
            let mut rec = self.make_record(&prepared, 0);
            rec.flags |= old.flags & FLAG_DELETED;
            // No sort order depends on these.
            headers |= old
                != IndexRecord {
                    blob_offset: old.blob_offset,
                    blob_len: old.blob_len,
                    flags: old.flags,
                    annotator: old.annotator,
                    ..rec
                };
            writes.push((*id, Some(prepared.blob), rec));
        }
        // An annotator's new name before the records that point at it.
        self.flush_names()?;
        self.write_records(&mut writes, headers)
    }

    /// Rewrites games' index records, with a new blob for some, in one
    /// crash-safe commit: a kept duplicate taking the fields it lacks from
    /// its copies before they're deleted (DB-08). The new blobs are appended
    /// (fsync), the games whose result changes are marked in the position
    /// index (fsync), then the records are written (fsync). Each record is
    /// written whole, so after a crash every game has its old record or its
    /// new one. A new blob must hold the same moves as the old one: the
    /// position index keeps a game's entries unless its result changes.
    /// Sets the records' blob offsets and lengths for the new blobs.
    pub(crate) fn rewrite_records(
        &mut self,
        writes: &mut [(GameId, Option<Vec<u8>>, IndexRecord)],
    ) -> Result<(), DbError> {
        self.write_records(writes, true)
    }

    /// [`rewrite_records`](Self::rewrite_records); `headers`: whether a
    /// header may change that a sort order depends on.
    fn write_records(
        &mut self,
        writes: &mut [(GameId, Option<Vec<u8>>, IndexRecord)],
        headers: bool,
    ) -> Result<(), DbError> {
        let mut dirty = Vec::new();
        for (id, _, rec) in writes.iter() {
            if self.record(*id)?.result != rec.result {
                dirty.push(*id);
            }
        }
        if writes.is_empty() {
            return Ok(());
        }
        let blobs: Vec<&[u8]> = writes.iter().filter_map(|(_, blob, _)| blob.as_deref()).collect();
        if !blobs.is_empty() {
            let mut offsets = self.write_blobs(&blobs)?.into_iter();
            for (_, blob, rec) in writes.iter_mut() {
                if let Some(blob) = blob {
                    rec.blob_offset = offsets.next().expect("one offset per blob");
                    rec.blob_len = blob.len() as u32;
                }
            }
        }
        // Before the records change (see `replace`).
        self.positions.mark_dirty_many(&dirty)?;
        self.update_records(headers, |db, tried| {
            for (id, _, rec) in writes.iter() {
                *tried += 1;
                db.put_record(*id, rec)?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Puts back games' earlier index records, `(game, current, earlier)`
    /// in order, each only if the game's record is still `current` but for
    /// the deleted flag, which it keeps (else the game changed since, and
    /// stays as it is): DB-08's Restore undoing what
    /// [`rewrite_records`](Self::rewrite_records) wrote. An earlier record's
    /// blob stays in `games.blob` until a compaction. One commit, like
    /// `rewrite_records`. Returns whether each record was put back.
    pub(crate) fn revert_records(
        &mut self,
        reverts: &[(GameId, IndexRecord, IndexRecord)],
    ) -> Result<Vec<bool>, DbError> {
        let unflagged = |r: &IndexRecord| IndexRecord { flags: r.flags & !FLAG_DELETED, ..*r };
        // Each game's record as the reverts before leave it.
        let mut now: HashMap<GameId, IndexRecord> = HashMap::new();
        let mut done = Vec::with_capacity(reverts.len());
        let mut dirty = Vec::new();
        for (id, current, earlier) in reverts {
            let rec = match now.get(id) {
                Some(rec) => *rec,
                None => self.record(*id)?,
            };
            let back = unflagged(&rec) == unflagged(current);
            if back {
                let end = earlier.blob_offset.checked_add(u64::from(earlier.blob_len));
                if end.is_none_or(|end| earlier.blob_offset < BLOB_HEADER || end > self.blob_len) {
                    return Err(DbError::Corrupt(format!(
                        "game {id}'s earlier record points outside the blob file"
                    )));
                }
                if rec.result != earlier.result {
                    dirty.push(*id);
                }
                now.insert(
                    *id,
                    IndexRecord { flags: unflagged(earlier).flags | (rec.flags & FLAG_DELETED), ..*earlier },
                );
            }
            done.push(back);
        }
        if now.is_empty() {
            return Ok(done);
        }
        self.positions.mark_dirty_many(&dirty)?;
        self.update_records(true, |db, tried| {
            for (id, rec) in &now {
                *tried += 1;
                db.put_record(*id, rec)?;
            }
            Ok(())
        })?;
        Ok(done)
    }

    pub fn set_deleted(&mut self, id: GameId, deleted: bool) -> Result<(), DbError> {
        self.set_deleted_many(&[id], deleted).map(|_| ())
    }

    /// Marks games as deleted, or restores them, with one fsync for all of
    /// them. Each record is written whole, so a crash leaves every game
    /// either changed or not. Returns how many games changed. Nothing is
    /// written if an id doesn't exist.
    pub fn set_deleted_many(&mut self, ids: &[GameId], deleted: bool) -> Result<u32, DbError> {
        if let Some(&bad) = ids.iter().find(|&&id| id >= self.count) {
            return Err(DbError::NotFound(bad));
        }
        self.update_records(false, |db, changed| {
            for &id in ids {
                let mut rec = db.record(id)?;
                if rec.is_deleted() == deleted {
                    continue;
                }
                rec.flags ^= FLAG_DELETED;
                *changed += 1;
                db.put_record(id, &rec)?;
            }
            Ok(())
        })
    }

    /// Marks games as deleted from their records just read (`(game, record)`,
    /// under the same borrow, so they are current), with one fsync:
    /// [`set_deleted_many`](Self::set_deleted_many) without reading each
    /// record again (DB-08 deletes a million copies at once). Returns how
    /// many changed.
    pub(crate) fn mark_deleted(&mut self, games: &[(GameId, IndexRecord)]) -> Result<u32, DbError> {
        if let Some(&(bad, _)) = games.iter().find(|&&(id, _)| id >= self.count) {
            return Err(DbError::NotFound(bad));
        }
        self.update_records(false, |db, changed| {
            for (id, rec) in games.iter().filter(|(_, rec)| !rec.is_deleted()) {
                *changed += 1;
                db.put_record(*id, &IndexRecord { flags: rec.flags | FLAG_DELETED, ..*rec })?;
            }
            Ok(())
        })
    }

    /// Rewrites index records in place: `write` puts them
    /// ([`put_record`](Self::put_record)), counting each in `tried` before
    /// it does, then they're synced with one fsync. However that ends (an
    /// I/O error partway leaves some records written, R5-4), once one was
    /// tried the generation moves on, and with `headers` (fields other than
    /// the deleted flag) the cached sort orders go (not those by marks, which
    /// aren't in the records), so nothing made from the
    /// records as they were is trusted after. After an error the cached
    /// per-game stats go too, to be read again from what is on disk.
    /// Returns how many were tried (all of them, unless it fails).
    fn update_records(
        &mut self,
        headers: bool,
        write: impl FnOnce(&mut Database, &mut u32) -> Result<(), DbError>,
    ) -> Result<u32, DbError> {
        let mut tried = 0;
        let mut out = write(self, &mut tried);
        if out.is_ok() && tried > 0 {
            out = self.idx.sync_data().map_err(DbError::from);
        }
        if tried > 0 {
            if headers {
                self.drop_header_sorts();
            }
            self.generation += 1;
            if out.is_err() {
                self.stats = None;
            }
        }
        out.map(|()| tried)
    }

    /// Writes a record without syncing (the caller syncs).
    fn put_record(&mut self, id: GameId, rec: &IndexRecord) -> Result<(), DbError> {
        write_all_at(&self.idx, &rec.encode(), IDX_HEADER + u64::from(id) * RECORD_SIZE as u64)?;
        if let Some(stat) = self.stats.as_mut().and_then(|s| s.get_mut(id as usize)) {
            *stat = GameStat::of(rec);
        }
        Ok(())
    }

    // ---- reading ----------------------------------------------------------

    pub fn record(&self, id: GameId) -> Result<IndexRecord, DbError> {
        if id >= self.count {
            return Err(DbError::NotFound(id));
        }
        let mut buf = [0u8; RECORD_SIZE];
        read_exact_at(&self.idx, &mut buf, IDX_HEADER + u64::from(id) * RECORD_SIZE as u64)?;
        Ok(IndexRecord::decode(&buf))
    }

    /// Records `start..start+len` (clamped to the game count) in one read.
    pub fn records(&self, start: GameId, len: u32) -> Result<Vec<IndexRecord>, DbError> {
        let end = start.saturating_add(len).min(self.count);
        if start >= end {
            return Ok(Vec::new());
        }
        let mut buf = vec![0u8; (end - start) as usize * RECORD_SIZE];
        read_exact_at(&self.idx, &mut buf, IDX_HEADER + u64::from(start) * RECORD_SIZE as u64)?;
        Ok(buf.as_chunks::<RECORD_SIZE>().0.iter().map(|c| IndexRecord::decode(c)).collect())
    }

    /// Number of (non-deleted) games per id of a name table; for players,
    /// games with either colour. Cached until the database changes.
    pub fn name_counts(&mut self, kind: NameKind) -> Result<Arc<Vec<u32>>, DbError> {
        if let Some((generation, counts)) = self.name_counts.get(&kind)
            && *generation == self.generation
        {
            return Ok(counts.clone());
        }
        let mut counts = vec![0u32; self.names[kind as usize].len()];
        let mut bump = |id: u32| {
            if let Some(c) = counts.get_mut(id as usize) {
                *c += 1;
            }
        };
        let mut start = 0;
        while start < self.count {
            for r in self.records(start, 64 * 1024)?.iter().filter(|r| !r.is_deleted()) {
                match kind {
                    NameKind::Player => {
                        bump(r.white);
                        if r.black != r.white {
                            bump(r.black);
                        }
                    }
                    NameKind::Event => bump(r.event),
                    NameKind::Site => bump(r.site),
                    NameKind::Annotator => bump(r.annotator),
                }
            }
            start += 64 * 1024;
        }
        let counts = Arc::new(counts);
        self.name_counts.insert(kind, (self.generation, counts.clone()));
        Ok(counts)
    }

    /// Alphabetical rank of every name id (see [`NameTable::ranks`]), cached
    /// until the database changes.
    pub fn name_ranks(&mut self, kind: NameKind) -> Arc<Vec<u32>> {
        if let Some((generation, ranks)) = self.name_ranks.get(&kind)
            && *generation == self.generation
            && ranks.len() == self.names[kind as usize].len()
        {
            return ranks.clone();
        }
        let ranks = Arc::new(self.names[kind as usize].ranks());
        self.name_ranks.insert(kind, (self.generation, ranks.clone()));
        ranks
    }

    /// Renames a player, event, site or annotator in every game at once
    /// (DB-04). If `new_name` already exists, the two merge: games using
    /// `id` are repointed to it. Returns the number of games repointed.
    pub fn rename_name(&mut self, kind: NameKind, id: u32, new_name: &str) -> Result<u64, DbError> {
        let new_name = new_name.trim();
        let table = &mut self.names[kind as usize];
        if id == 0 || id as usize >= table.len() {
            return Err(DbError::Invalid("there is no such name".into()));
        }
        if new_name.is_empty() {
            return Err(DbError::Invalid("the new name is empty".into()));
        }
        let mut repointed = 0;
        match table.id_of(new_name) {
            Some(existing) if existing == id => return Ok(0),
            Some(existing) => {
                // Merge: rewrite the records that use `id`, chunk by chunk.
                const CHUNK: u32 = 64 * 1024;
                let mut start = 0;
                while start < self.count {
                    let mut recs = self.records(start, CHUNK)?;
                    let mut changed = false;
                    for r in &mut recs {
                        let fields: &mut [&mut u32] = match kind {
                            NameKind::Player => &mut [&mut r.white, &mut r.black],
                            NameKind::Event => &mut [&mut r.event],
                            NameKind::Site => &mut [&mut r.site],
                            NameKind::Annotator => &mut [&mut r.annotator],
                        };
                        for f in fields.iter_mut().filter(|f| ***f == id) {
                            **f = existing;
                            changed = true;
                            repointed += 1;
                        }
                    }
                    if changed {
                        let bytes: Vec<u8> = recs.iter().flat_map(|r| r.encode()).collect();
                        write_all_at(&self.idx, &bytes, IDX_HEADER + u64::from(start) * RECORD_SIZE as u64)?;
                    }
                    start += CHUNK;
                }
                self.idx.sync_data()?;
            }
            None => table.rename(id, new_name)?,
        }
        // Name order and cached lists changed.
        self.drop_header_sorts();
        self.generation += 1;
        Ok(repointed)
    }

    /// Compacts the database (DB-06): drops deleted games, the space old
    /// versions of edited games took, and names no game uses any more.
    /// Game ids (slots) change (see the mapping in the summary); permanent
    /// ids don't, and the map from them to slots follows. The position
    /// index is deleted and needs rebuilding.
    ///
    /// Crash safety: the new files are written next to the old ones as
    /// `*.new` and fsynced; then `compact.commit` is written, the `.new`
    /// files are renamed over the old ones and the marker is removed. Opening
    /// a database finishes the renames if the marker exists, and deletes
    /// `.new` files otherwise.
    pub fn compact(&mut self, progress: &dyn crate::Progress) -> Result<CompactSummary, DbError> {
        const CHUNK: u32 = 16 * 1024;
        self.flush_names()?;
        recover_compaction(&self.dir)?;
        // Study links (NET-13) of the games kept are kept. A file this
        // version can't read (a newer one's) stays as it is: keyed by
        // permanent id, it stays right, and only holds links of games
        // removed here too, which nothing finds.
        let links = match self.links_loaded() {
            Ok(links) => links.has_file().then(|| !links.is_empty()),
            Err(e) => {
                log::warn!("compacting {}: its study links stay as they are: {e}", self.dir.display());
                None
            }
        };
        // Which origins and links to keep is found through the map of ids.
        // Built here only for that, it goes after (8 bytes a game nothing
        // asked for).
        let keep_map = self.uid_index.is_some();
        if !self.origins.is_empty() || links == Some(true) {
            self.ensure_uid_index()?;
        }
        let bytes_before = self.info().size_bytes;
        let new_path = |name: &str| self.dir.join(format!("{name}{NEW_SUFFIX}"));
        let create = |path: &Path, contents: &[u8]| -> Result<File, DbError> {
            let f = OpenOptions::new().read(true).write(true).create_new(true).open(path)?;
            write_all_at(&f, contents, 0)?;
            Ok(f)
        };
        let new_idx = create(&new_path(IDX_FILE), &header(IDX_MAGIC, IDX_HEADER))?;
        let new_blob = create(&new_path(BLOB_FILE), &header(BLOB_MAGIC, BLOB_HEADER))?;
        let mut new_names = [
            NameTable::create(&new_path(NAME_FILES[0]))?,
            NameTable::create(&new_path(NAME_FILES[1]))?,
            NameTable::create(&new_path(NAME_FILES[2]))?,
            NameTable::create(&new_path(NAME_FILES[3]))?,
        ];
        let new_ids = IdsFile::create(&new_path(IDS_FILE))?;
        let mut new_origins = None;

        let mut new_medals = HashMap::new();
        let mut new_marks = HashMap::new();

        let mut mapping = Vec::with_capacity(self.count as usize);
        let mut blob_len = BLOB_HEADER;
        let mut kept = 0u32;
        let mut start = 0;
        let (mut swap_medals, mut swap_marks) = (false, false);
        let result = (|| -> Result<(), DbError> {
            while start < self.count {
                progress.check_cancelled()?;
                let recs = self.records(start, CHUNK)?;
                let uids = self.ids.range(start, recs.len() as u32)?;
                let mut blobs = Vec::new();
                let mut out_recs = Vec::new();
                let mut out_uids = Vec::new();
                for (r, uid) in recs.iter().zip(uids) {
                    if r.is_deleted() {
                        mapping.push(None);
                        continue;
                    }
                    out_uids.push(uid);
                    let medals = self.medals.get(uid);
                    if !medals.is_empty() {
                        new_medals.insert(uid, medals);
                    }
                    let marks = self.marks.get(uid);
                    if !marks.is_empty() {
                        new_marks.insert(uid, marks);
                    }
                    let mut blob = vec![0u8; r.blob_len as usize];
                    read_exact_at(&self.blob, &mut blob, r.blob_offset)?;
                    let mut n = *r;
                    n.blob_offset = blob_len + blobs.len() as u64;
                    blobs.extend_from_slice(&blob);
                    let remap = |t: &mut NameTable, old: &NameTable, id: u32| t.intern(old.get(id));
                    n.white = remap(&mut new_names[0], &self.names[0], r.white);
                    n.black = remap(&mut new_names[0], &self.names[0], r.black);
                    n.event = remap(&mut new_names[1], &self.names[1], r.event);
                    n.site = remap(&mut new_names[2], &self.names[2], r.site);
                    n.annotator = remap(&mut new_names[3], &self.names[3], r.annotator);
                    out_recs.extend_from_slice(&n.encode());
                    mapping.push(Some(kept));
                    kept += 1;
                }
                write_all_at(&new_blob, &blobs, blob_len)?;
                blob_len += blobs.len() as u64;
                let first_new = kept - (out_recs.len() / RECORD_SIZE) as u32;
                write_all_at(&new_idx, &out_recs, IDX_HEADER + u64::from(first_new) * RECORD_SIZE as u64)?;
                new_ids.put(first_new, &out_uids)?;
                start = start.saturating_add(CHUNK);
                progress.report(u64::from(start.min(self.count)), u64::from(self.count));
            }
            write_all_at(&new_idx, &u64::from(kept).to_le_bytes(), IDX_COUNT_OFFSET)?;
            new_idx.sync_all()?;
            new_blob.sync_all()?;
            new_ids.sync()?;
            for t in &mut new_names {
                t.flush()?;
            }
            // Those of the games kept.
            let kept = |uid| match self.uid_index.as_ref() {
                Some(index) => Ok(index
                    .find(uid, |slot| self.ids.get(slot))?
                    .is_some_and(|s| mapping[s as usize].is_some())),
                None => Ok(false),
            };
            if !self.origins.is_empty() {
                new_origins = Some(self.origins.write_kept(&new_path(ORIGINS_FILE), kept)?);
            }
            if links.is_some() {
                self.links.as_ref().expect("read above").write_kept(&new_path(LINKS_FILE), kept)?;
            }
            swap_medals = self.medals.write_kept(&new_path(MEDALS_FILE), &new_medals)?;
            swap_marks = self.marks.write_kept(&new_path(MARKS_FILE), &new_marks)?;
            Ok(())
        })();
        if let Err(e) = result {
            if !keep_map {
                self.uid_index = None;
            }
            drop((new_idx, new_blob, new_names, new_ids, new_origins));
            recover_compaction(&self.dir)?;
            return Err(e);
        }

        // Put back, renumbered, once the swap is done, if it was there
        // before: a swap cut short leaves no map of the old slots behind.
        let uid_index = self.uid_index.take().filter(|_| keep_map);
        // Commit: from here on, opening the database finishes the swap.
        write_atomic(&self.dir.join(COMPACT_MARKER), b"compact\n")?;
        // Swap handles first (closing the old files: Windows can't replace
        // open files), then the files.
        self.idx = new_idx;
        self.blob = new_blob;
        self.names = new_names;
        self.ids = new_ids;
        let mut swapped = vec![IDX_FILE, BLOB_FILE, IDS_FILE];
        if let Some(origins) = new_origins {
            self.origins = origins;
            swapped.push(ORIGINS_FILE);
        }
        if links.is_some() {
            // Read again from the new file on next use.
            self.links = None;
            swapped.push(LINKS_FILE);
        }
        if swap_medals {
            self.medals.replaced(new_medals);
            swapped.push(MEDALS_FILE);
        }
        if swap_marks {
            self.marks.replaced(new_marks);
            swapped.push(MARKS_FILE);
        }
        for name in swapped.into_iter().chain(NAME_FILES) {
            std::fs::rename(new_path(name), self.dir.join(name))?;
        }
        for (table, name) in self.names.iter_mut().zip(NAME_FILES) {
            table.set_path(&self.dir.join(name));
        }
        // The index refers to old game ids: close its files, then delete them.
        self.positions = PositionIndex::empty(&self.dir);
        self.compactions += 1;
        PositionIndex::remove_files(&self.dir)?;
        std::fs::remove_file(self.dir.join(COMPACT_MARKER))?;

        let removed = self.count - kept;
        self.count = kept;
        self.blob_len = blob_len;
        self.sorts.clear();
        self.sort_epoch += 1;
        self.generation += 1;
        self.stats = None;
        self.name_counts.clear();
        self.name_ranks.clear();
        self.uid_index = uid_index.map(|mut index| {
            index.remap(&mapping);
            index
        });
        let bytes_after = self.info().size_bytes;
        Ok(CompactSummary { kept, removed, bytes_before, bytes_after, mapping })
    }

    // ---- permanent ids ----------------------------------------------------

    /// The permanent id of game `id`: it stays with the game through edits,
    /// deletion, undeletion and compaction, and no other game, here or in
    /// any other database, has it. Copying the game to another database
    /// gives the copy a new one there ([`origin`](Self::origin)).
    pub fn uid(&self, id: GameId) -> Result<GameUid, DbError> {
        if id >= self.count {
            return Err(DbError::NotFound(id));
        }
        self.ids.get(id)
    }

    /// The permanent ids of games `start..start+len` (clamped to the game
    /// count), in one read.
    pub fn uids(&self, start: GameId, len: u32) -> Result<Vec<GameUid>, DbError> {
        let end = start.saturating_add(len).min(self.count);
        if start >= end {
            return Ok(Vec::new());
        }
        self.ids.range(start, end - start)
    }

    fn ensure_uid_index(&mut self) -> Result<(), DbError> {
        if self.uid_index.is_none() {
            self.uid_index = Some(self.ids.index(self.count)?);
        }
        Ok(())
    }

    /// The game whose permanent id is `uid`, if this database has it:
    /// deleted games too, until a compaction removes them. The first call
    /// reads every game's id and keeps a map of 8 bytes a game, which then
    /// follows appends and compactions until the database is closed.
    pub fn game_by_uid(&mut self, uid: GameUid) -> Result<Option<GameId>, DbError> {
        self.ensure_uid_index()?;
        let index = self.uid_index.as_ref().expect("just built");
        index.find(uid, |slot| self.ids.get(slot))
    }

    /// For a game copied in from another database ([`crate::copy_games`],
    /// or appended [`with_origin`](PreparedGame::with_origin)), the
    /// permanent id of the game it was copied from, there; `None` for any
    /// other game (imported, entered, saved here).
    pub fn origin(&mut self, id: GameId) -> Result<Option<GameUid>, DbError> {
        let uid = self.uid(id)?;
        self.origins.get(uid)
    }

    // ---- study links (NET-13) ---------------------------------------------

    /// `games.links`, read on first use.
    fn links_loaded(&mut self) -> Result<&mut Links, DbError> {
        if self.links.is_none() {
            self.links = Some(Links::open(&self.dir.join(LINKS_FILE))?);
        }
        Ok(self.links.as_mut().expect("just read"))
    }

    /// Commits link changes, then writes the file again if it's mostly
    /// entries replaced since. That rewrite is housekeeping: if it fails,
    /// the file is the old one or the new one, whole, and is read again.
    fn commit_links(&mut self, changes: &[(GameUid, Option<&StudyLink>)]) -> Result<(), DbError> {
        let links = self.links_loaded()?;
        links.commit(changes)?;
        if links.wants_rewrite()
            && let Err(e) = links.rewrite()
        {
            log::warn!("couldn't tidy the study links of {}: {e}", self.dir.display());
            self.links = None;
        }
        Ok(())
    }

    /// Checks links about to be set (`(game, link)`, `None` for games about
    /// to be appended): each can be stored, one game per chapter among them,
    /// and no chapter linked to another game here already. A link held by
    /// a game this database doesn't have (see [`links`](Self::links)) is
    /// free: setting its chapter takes it.
    fn check_chapters_free<'a>(
        &mut self,
        links: impl Iterator<Item = (Option<GameUid>, &'a StudyLink)>,
    ) -> Result<(), DbError> {
        let links: Vec<_> = links.collect();
        let mut chapters: HashMap<(&str, &str), Option<GameUid>> = HashMap::new();
        for &(uid, link) in &links {
            check_link(link)?;
            let key = (link.study.as_str(), link.chapter.as_str());
            if chapters.insert(key, uid).is_some() {
                return Err(DbError::Invalid(format!(
                    "two games for the chapter {}/{}: a chapter is linked to one game",
                    link.study, link.chapter
                )));
            }
        }
        let moving: Vec<GameUid> = links.iter().filter_map(|&(uid, _)| uid).collect();
        for ((study, chapter), uid) in chapters {
            let Some(holder) = self.links_loaded()?.holder(study, chapter) else { continue };
            if Some(holder) == uid || moving.contains(&holder) || self.game_by_uid(holder)?.is_none() {
                continue;
            }
            return Err(DbError::Invalid(format!(
                "the chapter {study}/{chapter} is linked to another game already"
            )));
        }
        Ok(())
    }

    /// The link to a study chapter of the game with permanent id `uid`, its
    /// base and layer with it, if it's linked. `None` too for an id no game
    /// here has (a link left by a commit cut short, or by an older app's
    /// compaction).
    pub fn link(&mut self, uid: GameUid) -> Result<Option<StudyLink>, DbError> {
        if self.game_by_uid(uid)?.is_none() {
            return Ok(None);
        }
        self.links_loaded()?.get(uid)
    }

    /// Links a game to a study chapter, or changes its link (a new base and
    /// layer after a sync, another mode), in one crash-safe commit. See
    /// [`set_links`](Self::set_links).
    pub fn set_link(&mut self, uid: GameUid, link: &StudyLink) -> Result<(), DbError> {
        self.set_links(&[(uid, link.clone())])
    }

    /// Sets games' links in one crash-safe commit, all of them or none. Each
    /// game must be here (deleted ones too), and each chapter linked to one
    /// game: a chapter another game here is linked to is refused (remove
    /// that link first), but games' chapters can be swapped in one call. A
    /// game's link stays through edits, deletion, undeletion and
    /// compactions; a copy of the game isn't linked.
    pub fn set_links(&mut self, links: &[(GameUid, StudyLink)]) -> Result<(), DbError> {
        if links.is_empty() {
            return Ok(());
        }
        for (uid, _) in links {
            if self.game_by_uid(*uid)?.is_none() {
                return Err(DbError::Invalid(format!("no game in this database has the id {uid}")));
            }
        }
        let mut seen = std::collections::HashSet::new();
        if let Some((uid, _)) = links.iter().find(|(u, _)| !seen.insert(*u)) {
            return Err(DbError::Invalid(format!("two links for the game {uid}: a game has one")));
        }
        self.check_chapters_free(links.iter().map(|(u, l)| (Some(*u), l)))?;
        let changes: Vec<_> = links.iter().map(|(u, l)| (*u, Some(l))).collect();
        self.commit_links(&changes)
    }

    /// Unlinks a game. Returns whether it was linked.
    pub fn remove_link(&mut self, uid: GameUid) -> Result<bool, DbError> {
        Ok(self.remove_links(&[uid])? == 1)
    }

    /// Unlinks games, in one crash-safe commit. Returns how many were
    /// linked. Their games stay as they are.
    pub fn remove_links(&mut self, uids: &[GameUid]) -> Result<u32, DbError> {
        let links = self.links_loaded()?;
        let mut gone: Vec<GameUid> = uids.iter().copied().filter(|u| links.meta(*u).is_some()).collect();
        gone.sort_unstable();
        gone.dedup();
        let changes: Vec<_> = gone.iter().map(|u| (*u, None)).collect();
        self.commit_links(&changes)?;
        Ok(gone.len() as u32)
    }

    /// The game linked to this chapter, if one here is.
    pub fn link_by_chapter(&mut self, study: &str, chapter: &str) -> Result<Option<LinkedGame>, DbError> {
        let Some(uid) = self.links_loaded()?.holder(study, chapter) else { return Ok(None) };
        self.linked_game(uid)
    }

    /// Unlinks the game linked to this chapter. Returns whether one was.
    pub fn remove_chapter_link(&mut self, study: &str, chapter: &str) -> Result<bool, DbError> {
        match self.links_loaded()?.holder(study, chapter) {
            Some(uid) => self.remove_link(uid),
            None => Ok(false),
        }
    }

    /// The games linked to the chapters of a study, by slot.
    pub fn links_of_study(&mut self, study: &str) -> Result<Vec<LinkedGame>, DbError> {
        let uids: Vec<GameUid> =
            self.links_loaded()?.all().filter(|(_, m)| m.study == study).map(|(u, _)| u).collect();
        self.linked_games(uids)
    }

    /// Every linked game, by slot. Links of games this database doesn't have
    /// (one appended linked whose commit a crash cut short, or one an older
    /// app compacted away) aren't listed; the next compaction drops them.
    pub fn links(&mut self) -> Result<Vec<LinkedGame>, DbError> {
        let uids: Vec<GameUid> = self.links_loaded()?.all().map(|(u, _)| u).collect();
        self.linked_games(uids)
    }

    fn linked_game(&mut self, uid: GameUid) -> Result<Option<LinkedGame>, DbError> {
        let Some(game) = self.game_by_uid(uid)? else { return Ok(None) };
        let Some(m) = self.links_loaded()?.meta(uid) else { return Ok(None) };
        Ok(Some(LinkedGame {
            uid,
            game,
            study: m.study.clone(),
            chapter: m.chapter.clone(),
            mode: m.mode,
            last_modified: m.last_modified.clone(),
        }))
    }

    fn linked_games(&mut self, uids: Vec<GameUid>) -> Result<Vec<LinkedGame>, DbError> {
        let mut out = Vec::with_capacity(uids.len());
        for uid in uids {
            out.extend(self.linked_game(uid)?);
        }
        out.sort_by_key(|l| l.game);
        Ok(out)
    }

    // ---- medals (GAME-11) --------------------------------------------------

    /// The medals of game `id`. They stay with it through edits, deletion,
    /// undeletion and compactions.
    pub fn medals(&self, id: GameId) -> Result<Medals, DbError> {
        Ok(self.medals_of(id, 1)?.first().copied().unwrap_or_default())
    }

    /// The medals of games `start..start+len`, all of them games here. It
    /// reads their permanent ids, unless no game has a medal.
    pub(crate) fn medals_of(&self, start: GameId, len: u32) -> Result<Vec<Medals>, DbError> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let last = start.saturating_add(len - 1);
        if last >= self.count {
            return Err(DbError::NotFound(last));
        }
        if self.medals.is_empty() {
            return Ok(vec![Medals::NONE; len as usize]);
        }
        Ok(self.ids.range(start, len)?.into_iter().map(|uid| self.medals.get(uid)).collect())
    }

    /// An error if `games.medals` can't be read (damaged, or a newer
    /// version's): the games have no medals then, and can't get any.
    pub(crate) fn check_medals(&self) -> Result<(), DbError> {
        self.medals.check()
    }

    /// Gives games the medals `add` and takes `remove` from them, in one
    /// crash-safe commit. Returns how many games changed. Nothing is written
    /// if an id doesn't exist. The [`generation`](Self::generation) stays:
    /// the games and all that is made from them are as they were.
    pub fn change_medals(&mut self, ids: &[GameId], add: Medals, remove: Medals) -> Result<u32, DbError> {
        if let Some(&bad) = ids.iter().find(|&&id| id >= self.count) {
            return Err(DbError::NotFound(bad));
        }
        self.medals.check()?;
        let mut changes = HashMap::new();
        for &id in ids {
            let uid = self.ids.get(id)?;
            let old = self.medals.get(uid);
            let new = old.without(remove).with(add);
            if new != old {
                changes.insert(uid, new);
            }
        }
        let changes: Vec<(GameUid, Medals)> = changes.into_iter().collect();
        self.medals.commit(&changes)?;
        Ok(changes.len() as u32)
    }

    // ---- marks (DB-11) -----------------------------------------------------

    /// The marks of game `id`. They stay with it as its medals do.
    pub fn marks(&self, id: GameId) -> Result<Marks, DbError> {
        Ok(self.marks_of(id, 1)?.first().copied().unwrap_or_default())
    }

    /// The marks of games `start..start+len`, all of them games here. It
    /// reads their permanent ids, unless no game has a mark.
    pub(crate) fn marks_of(&self, start: GameId, len: u32) -> Result<Vec<Marks>, DbError> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let last = start.saturating_add(len - 1);
        if last >= self.count {
            return Err(DbError::NotFound(last));
        }
        if self.marks.is_empty() {
            return Ok(vec![Marks::NONE; len as usize]);
        }
        Ok(self.ids.range(start, len)?.into_iter().map(|uid| self.marks.get(uid)).collect())
    }

    /// An error if `games.marks` can't be read, as for medals.
    pub(crate) fn check_marks(&self) -> Result<(), DbError> {
        self.marks.check()
    }

    /// The files of medals and marks that couldn't be read, and why.
    pub(crate) fn refused_tables(&self) -> Vec<(&'static str, &'static str, &DbError)> {
        let medals = self.medals.refused().map(|why| (MEDALS_FILE, "medals", why));
        let marks = self.marks.refused().map(|why| (MARKS_FILE, "marks", why));
        medals.into_iter().chain(marks).collect()
    }

    /// Takes the marks `remove` from games and gives them `add` (a colour
    /// replaces the one a game has), in one crash-safe commit. Returns how
    /// many games changed. Nothing is written if an id doesn't exist. As with
    /// [`change_medals`](Self::change_medals) the generation stays. A list
    /// sorted by marks keeps its order until it's sorted again
    /// ([`sort_is_current`](Self::sort_is_current)): rows don't move away
    /// from under the user marking them.
    pub fn change_marks(&mut self, ids: &[GameId], add: Marks, remove: Marks) -> Result<u32, DbError> {
        if let Some(&bad) = ids.iter().find(|&&id| id >= self.count) {
            return Err(DbError::NotFound(bad));
        }
        self.marks.check()?;
        let mut changes = HashMap::new();
        for &id in ids {
            let uid = self.ids.get(id)?;
            let old = self.marks.get(uid);
            let new = old.changed(add, remove);
            if new != old {
                changes.insert(uid, new);
            }
        }
        let changes: Vec<(GameUid, Marks)> = changes.into_iter().collect();
        if !changes.is_empty() {
            self.marks.commit(&changes)?;
            self.marks_version += 1;
        }
        Ok(changes.len() as u32)
    }

    /// Notes that game `id` is now also the game `origin` of another
    /// database: one made here and sent there (NET-03).
    pub fn set_origin(&mut self, id: GameId, origin: GameUid) -> Result<(), DbError> {
        let uid = self.uid(id)?;
        self.origins.append(&[(uid, origin)])
    }

    /// The games of a copy that its source doesn't have, by their permanent
    /// ids here, in game order: live ones with no origin. Games before the
    /// first one with an origin were here before the database was a copy,
    /// or came before origins were kept, and are left out unless `all`.
    pub fn games_without_origin(&self, all: bool) -> Result<Vec<GameUid>, DbError> {
        let known: HashSet<GameUid> = self.origins.all()?.into_iter().map(|(id, _)| id).collect();
        let (mut out, mut copied) = (Vec::new(), all);
        let mut start = 0;
        while start < self.count {
            let n = (self.count - start).min(64 * 1024);
            for (uid, rec) in self.ids.range(start, n)?.into_iter().zip(self.records(start, n)?) {
                if known.contains(&uid) {
                    copied = true;
                } else if copied && !rec.is_deleted() {
                    out.push(uid);
                }
            }
            start += n;
        }
        Ok(out)
    }

    /// Every game copied in with an origin ([`origin`](Self::origin)), by
    /// that origin: where a copy of another database (NET-03: a server's)
    /// has each of its games. Reads every game's permanent id and the
    /// origins table (24 bytes a game, in chunks of 1 MB).
    pub fn games_by_origin(&self) -> Result<HashMap<GameUid, GameId>, DbError> {
        let entries = self.origins.all()?;
        if entries.is_empty() {
            return Ok(HashMap::new());
        }
        let mut slots = HashMap::with_capacity(self.count as usize);
        let mut start = 0;
        while start < self.count {
            let n = (self.count - start).min(64 * 1024);
            slots.extend(self.ids.range(start, n)?.into_iter().zip(start..));
            start += n;
        }
        // The last entry for an id wins, as in `origin`; an entry for an id
        // no committed game has is left out.
        Ok(entries.into_iter().filter_map(|(id, origin)| Some((origin, *slots.get(&id)?))).collect())
    }

    /// Like [`games_by_origin`](Self::games_by_origin), but for the live
    /// games only, and every origin's last live game: a restored older copy
    /// beside a deleted newer one still counts.
    pub fn live_games_by_origin(&self) -> Result<HashMap<GameUid, GameId>, DbError> {
        let entries = self.origins.all()?;
        if entries.is_empty() {
            return Ok(HashMap::new());
        }
        let mut origin_of = HashMap::with_capacity(entries.len());
        for (id, origin) in entries {
            origin_of.insert(id, origin);
        }
        let mut out = HashMap::new();
        let mut start = 0;
        while start < self.count {
            let n = (self.count - start).min(64 * 1024);
            for (slot, (uid, rec)) in
                (start..).zip(self.ids.range(start, n)?.into_iter().zip(self.records(start, n)?))
            {
                if !rec.is_deleted()
                    && let Some(&origin) = origin_of.get(&uid)
                {
                    out.insert(origin, slot);
                }
            }
            start += n;
        }
        Ok(out)
    }

    // ---- integrity check and repair (DB-12, `crate::check`) ---------------

    /// Bytes in `games.blob`, its header included.
    pub(crate) fn blob_file_len(&self) -> u64 {
        self.blob_len
    }

    /// The slots whose permanent id an earlier slot has too.
    pub(crate) fn repeated_uids(&self) -> Result<Vec<GameId>, DbError> {
        self.ids.index(self.count)?.repeated(|slot| self.ids.get(slot))
    }

    /// Gives games new permanent ids, in place of damaged or repeated ones.
    /// Each is written whole, then all are synced.
    pub(crate) fn renew_uids(&mut self, games: &[GameId]) -> Result<(), DbError> {
        if let Some(&bad) = games.iter().find(|&&id| id >= self.count) {
            return Err(DbError::NotFound(bad));
        }
        let new = mint(games.len())?;
        self.uid_index = None;
        for (&id, uid) in games.iter().zip(new) {
            self.ids.put(id, &[uid])?;
        }
        self.ids.sync()?;
        self.generation += 1;
        Ok(())
    }

    /// Whether the map of permanent ids is in memory.
    pub(crate) fn has_uid_index(&self) -> bool {
        self.uid_index.is_some()
    }

    /// Frees the map of permanent ids (built again when it's needed).
    pub(crate) fn drop_uid_index(&mut self) {
        self.uid_index = None;
    }

    pub(crate) fn origins(&self) -> &Origins {
        &self.origins
    }

    /// Drops the origins of ids no game has (temp file + rename). Returns
    /// how many entries went.
    pub(crate) fn drop_dangling_origins(&mut self) -> Result<u32, DbError> {
        self.ensure_uid_index()?;
        let path = self.dir.join(ORIGINS_FILE);
        let tmp = tmp_path(&path);
        let _ = std::fs::remove_file(&tmp);
        let index = self.uid_index.as_ref().expect("just built");
        let before = self.origins.len();
        let kept =
            self.origins.write_kept(&tmp, |uid| Ok(index.find(uid, |slot| self.ids.get(slot))?.is_some()))?;
        let dropped = before - kept.len();
        // The old file is closed before the new one replaces it (Windows).
        self.origins = kept;
        if let Err(e) = std::fs::rename(&tmp, &path) {
            // Back to the table that's in place.
            self.origins = Origins::open(&path)?;
            return Err(e.into());
        }
        Ok(dropped)
    }

    /// The games `games.links` has a link for, whether they're here or not,
    /// by id.
    pub(crate) fn link_uids(&mut self) -> Result<Vec<GameUid>, DbError> {
        let mut uids: Vec<GameUid> = self.links_loaded()?.all().map(|(u, _)| u).collect();
        uids.sort_unstable();
        Ok(uids)
    }

    /// Writes the name tables with damaged names again. Returns how many
    /// names that was.
    pub(crate) fn rewrite_damaged_names(&mut self) -> Result<u32, DbError> {
        let mut n = 0;
        for table in self.names.iter_mut().filter(|t| !t.damaged().is_empty()) {
            n += table.damaged().len() as u32;
            table.rewrite()?;
        }
        Ok(n)
    }

    /// Per-game stats for every game, loaded on first use.
    pub fn game_stats(&mut self) -> Result<&[GameStat], DbError> {
        if self.stats.is_none() {
            let mut stats = Vec::with_capacity(self.count as usize);
            let mut start = 0;
            while start < self.count {
                stats.extend(self.records(start, 64 * 1024)?.iter().map(GameStat::of));
                start += 64 * 1024;
            }
            self.stats = Some(stats);
        }
        Ok(self.stats.as_deref().expect("just loaded"))
    }

    /// The per-game stats [`game_stats`](Self::game_stats) loaded (empty
    /// before then), through a shared borrow so records can be read while
    /// they're in use.
    pub(crate) fn loaded_stats(&self) -> &[GameStat] {
        self.stats.as_deref().unwrap_or_default()
    }

    /// The encoded game (see [`crate::blob`]).
    pub fn read_blob(&self, id: GameId) -> Result<Vec<u8>, DbError> {
        self.blob_of(&self.record(id)?)
    }

    /// The encoded game of a record already read.
    pub(crate) fn blob_of(&self, rec: &IndexRecord) -> Result<Vec<u8>, DbError> {
        // Checked first: a damaged length could ask for gigabytes.
        let end = rec.blob_offset.checked_add(u64::from(rec.blob_len));
        if rec.blob_offset < BLOB_HEADER || end.is_none_or(|end| end > self.blob_len) {
            return Err(DbError::Corrupt("a game's moves are outside games.blob".into()));
        }
        let mut blob = vec![0u8; rec.blob_len as usize];
        read_exact_at(&self.blob, &mut blob, rec.blob_offset)?;
        Ok(blob)
    }

    pub fn read_game(&self, id: GameId) -> Result<Game, DbError> {
        let rec = self.record(id)?;
        let blob = self.read_blob(id)?;
        let mut game = decode_game(&blob)?;
        let h = &mut game.headers;
        h.white = self.names[NameKind::Player as usize].get(rec.white).to_owned();
        h.black = self.names[NameKind::Player as usize].get(rec.black).to_owned();
        h.event = self.names[NameKind::Event as usize].get(rec.event).to_owned();
        h.site = self.names[NameKind::Site as usize].get(rec.site).to_owned();
        h.annotator = self.names[NameKind::Annotator as usize].get(rec.annotator).to_owned();
        h.white_elo = (rec.white_elo != 0).then_some(rec.white_elo);
        h.black_elo = (rec.black_elo != 0).then_some(rec.black_elo);
        h.result = result_from_u8(rec.result);
        Ok(game)
    }

    /// [`read_game`](Self::read_game), its medals (GAME-11) with it as a
    /// `Medals` tag: the game as a PGN export writes it.
    pub fn read_game_to_export(&self, id: GameId) -> Result<Game, DbError> {
        let mut game = self.read_game(id)?;
        let medals = self.medals(id)?;
        if !medals.is_empty() {
            game.headers.set(MEDALS_TAG, &medals.to_tag());
        }
        Ok(game)
    }

    /// A game as [`PreparedGame::new`] would prepare it, taken straight from
    /// the stored blob and record without decoding the moves: copying games
    /// to another database (DB-06) is then mostly I/O. The copy isn't marked
    /// deleted.
    pub fn read_prepared(&self, id: GameId) -> Result<PreparedGame, DbError> {
        self.prepared_from(&self.record(id)?)
    }

    pub(crate) fn prepared_from(&self, rec: &IndexRecord) -> Result<PreparedGame, DbError> {
        let mut blob = vec![0u8; rec.blob_len as usize];
        read_exact_at(&self.blob, &mut blob, rec.blob_offset)?;
        let (date, round, eco) = date_round_eco(&blob)?;
        let name = |kind: NameKind, id: u32| self.names[kind as usize].get(id).to_owned();
        let headers = Headers {
            event: name(NameKind::Event, rec.event),
            site: name(NameKind::Site, rec.site),
            date,
            round,
            white: name(NameKind::Player, rec.white),
            black: name(NameKind::Player, rec.black),
            result: result_from_u8(rec.result),
            white_elo: (rec.white_elo != 0).then_some(rec.white_elo),
            black_elo: (rec.black_elo != 0).then_some(rec.black_elo),
            eco,
            annotator: name(NameKind::Annotator, rec.annotator),
            extra: Vec::new(),
        };
        // Not its origin nor its link: a copy is another game, linked to
        // nothing. Its medals and marks aren't in the record: `copy_games`
        // adds them.
        Ok(PreparedGame {
            headers,
            flags: rec.flags & CONTENT_FLAGS,
            plies: rec.plies,
            blob,
            origin: None,
            link: None,
            medals: Medals::NONE,
            marks: Marks::NONE,
        })
    }

    /// The row of a record already read, without its medals and marks (they
    /// need its permanent id: [`row`](Self::row) and [`rows`](Self::rows)
    /// have them).
    pub fn row_from_record(&self, id: GameId, rec: &IndexRecord) -> GameRow {
        let player = &self.names[NameKind::Player as usize];
        GameRow {
            id,
            white: player.get(rec.white).to_owned(),
            white_elo: (rec.white_elo != 0).then_some(rec.white_elo),
            black: player.get(rec.black).to_owned(),
            black_elo: (rec.black_elo != 0).then_some(rec.black_elo),
            result: result_from_u8(rec.result),
            date: unpack_date(rec.date),
            event: self.names[NameKind::Event as usize].get(rec.event).to_owned(),
            site: self.names[NameKind::Site as usize].get(rec.site).to_owned(),
            round: unpack_round(rec.round, rec.subround),
            eco: unpack_eco(rec.eco),
            annotator: self.names[NameKind::Annotator as usize].get(rec.annotator).to_owned(),
            plies: rec.plies,
            deleted: rec.is_deleted(),
            has_variations: rec.flags & FLAG_VARIATIONS != 0,
            has_comments: rec.flags & FLAG_COMMENTS != 0,
            has_annotations: rec.flags & FLAG_ANNOTATIONS != 0,
            has_setup: rec.flags & FLAG_SETUP != 0,
            opening: chess_core::openings::by_id(self.positions.opening_of(id)),
            medals: Medals::NONE,
            marks: Marks::NONE,
        }
    }

    pub fn row(&self, id: GameId) -> Result<GameRow, DbError> {
        let (medals, marks) = (self.medals(id)?, self.marks(id)?);
        Ok(GameRow { medals, marks, ..self.row_from_record(id, &self.record(id)?) })
    }

    /// Rows for arbitrary ids (e.g. a page of a sorted list).
    pub fn rows(&self, ids: &[GameId]) -> Result<Vec<GameRow>, DbError> {
        // Contiguous ascending ids: one read.
        if let (Some(&first), Some(&last)) = (ids.first(), ids.last())
            && last >= first
            && (last - first) as usize + 1 == ids.len()
            && ids.windows(2).all(|w| w[1] == w[0] + 1)
        {
            let recs = self.records(first, ids.len() as u32)?;
            let medals = self.medals_of(first, recs.len() as u32)?;
            let marks = self.marks_of(first, recs.len() as u32)?;
            return Ok((first..)
                .zip(recs.iter().zip(medals.into_iter().zip(marks)))
                .map(|(id, (r, (medals, marks)))| GameRow { medals, marks, ..self.row_from_record(id, r) })
                .collect());
        }
        ids.iter().map(|&id| self.row(id)).collect()
    }

    // ---- sorting ----------------------------------------------------------

    /// Changes whenever cached sort orders are dropped (a game was replaced).
    pub fn sort_epoch(&self) -> u64 {
        self.sort_epoch
    }

    /// True if the permutation for `spec` is built (or not needed).
    pub fn has_sort(&self, spec: SortSpec) -> bool {
        spec.is_natural_order() || self.sorts.contains_key(&spec)
    }

    /// Whether the permutation for `spec`, if there's one, is as the games
    /// are. One by marks (DB-11) isn't once marks changed: pages still come
    /// from it, until [`build_sort`](crate::build_sort) makes it again.
    pub fn sort_is_current(&self, spec: SortSpec) -> bool {
        spec.key != SortKey::Marks
            || self.sorts.get(&spec).is_none_or(|s| s.marks_version == self.marks_version)
    }

    pub(crate) fn marks_version(&self) -> u64 {
        self.marks_version
    }

    pub(crate) fn cached_sort(&self, spec: SortSpec) -> Option<Arc<Vec<GameId>>> {
        self.sorts.get(&spec).map(|s| s.perm.clone())
    }

    /// See [`order_id`](crate::order_id).
    pub(crate) fn cached_sort_id(&self, spec: SortSpec) -> Option<u64> {
        self.sorts.get(&spec).map(|s| s.id)
    }

    /// Keeps a permutation made with the marks of `marks_version`, unless
    /// there's a better one, made meanwhile by another call: with newer marks,
    /// or with these and more games. In place of one that's out of date, what
    /// was made from that one is too, so the [`sort_epoch`](Self::sort_epoch)
    /// goes on.
    pub(crate) fn store_sort(&mut self, spec: SortSpec, perm: Arc<Vec<GameId>>, marks_version: u64) {
        if let Some(old) = self.sorts.get(&spec) {
            // Other orders don't depend on marks.
            let newer = spec.key == SortKey::Marks && old.marks_version > marks_version;
            let as_new = spec.key != SortKey::Marks || old.marks_version == marks_version;
            if newer || (as_new && old.perm.len() > perm.len()) {
                return;
            }
        }
        if !self.sort_is_current(spec) {
            self.sort_epoch += 1;
        }
        let id = list_id(self.compactions, &perm);
        self.sorts.insert(spec, CachedSort { perm, marks_version, id });
    }

    /// Drops the sort orders a change of headers or names can make wrong:
    /// all but those by marks (DB-11), whose rows stay in place until that
    /// order is asked for again.
    fn drop_header_sorts(&mut self) {
        self.sorts.retain(|spec, _| spec.key == SortKey::Marks);
        self.sort_epoch += 1;
    }
}

/// A sort order's permutation ([`build_sort`](crate::build_sort)).
#[derive(Debug)]
struct CachedSort {
    perm: Arc<Vec<GameId>>,
    /// The `Database::marks_version` it was made at.
    marks_version: u64,
    id: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chess_core::pgn::read_pgn_str;

    fn sample_games() -> Vec<Game> {
        read_pgn_str(
            r#"[Event "Club"]
[White "Alice"]
[Black "Bob"]
[Result "1-0"]
[Date "2024.05.06"]
[Round "2.1"]
[WhiteElo "1800"]
[ECO "C20"]

1. e4 e5 (1... c5) 2. Qh5 {threat} Nc6 3. Bc4 Nf6 4. Qxf7# 1-0

[Event "Club"]
[White "Bob"]
[Black "Carol"]
[Result "1/2-1/2"]

1. d4 d5 1/2-1/2
"#,
        )
    }

    #[test]
    fn create_append_read_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let games = sample_games();
        let path;
        {
            let mut db = Database::create(&dir.path().join("Test")).unwrap();
            path = db.path().to_path_buf();
            assert_eq!(path.extension().unwrap(), "chessdb");
            for g in &games {
                db.append(g).unwrap();
            }
            assert_eq!(db.count(), 2);
            assert_eq!(&db.read_game(0).unwrap(), &games[0]);
        }
        let db = Database::open(&path).unwrap();
        assert_eq!(db.count(), 2);
        assert_eq!(&db.read_game(0).unwrap(), &games[0]);
        assert_eq!(&db.read_game(1).unwrap(), &games[1]);
        let row = db.row(0).unwrap();
        assert_eq!(row.white, "Alice");
        assert_eq!(row.white_elo, Some(1800));
        assert_eq!(row.date, "2024.05.06");
        assert_eq!(row.round, "2.1");
        assert_eq!(row.eco, "C20");
        assert_eq!(row.plies, 7);
        assert!(row.has_variations && row.has_comments);
        assert_eq!(db.info().players, 3);
        assert!(matches!(db.read_game(2), Err(DbError::NotFound(2))));
    }

    #[test]
    fn lock_prevents_second_open() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::create(&dir.path().join("Locked.chessdb")).unwrap();
        assert!(matches!(Database::open(db.path()), Err(DbError::Locked(_))));
        let path = db.path().to_path_buf();
        drop(db);
        assert!(Database::open(&path).is_ok());
    }

    #[test]
    fn replace_and_soft_delete() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Edit")).unwrap();
        let games = sample_games();
        db.append(&games[0]).unwrap();
        db.set_deleted(0, true).unwrap();
        let mut edited = games[1].clone();
        edited.headers.white = "Dave".into();
        db.replace(0, &edited).unwrap();
        let path = db.path().to_path_buf();
        drop(db);

        let db = Database::open(&path).unwrap();
        assert_eq!(db.read_game(0).unwrap(), edited);
        let row = db.row(0).unwrap();
        assert!(row.deleted, "replace keeps the deleted flag");
        assert_eq!(row.white, "Dave");
    }

    #[test]
    fn deleting_many_games_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Bulk")).unwrap();
        for g in sample_games().iter().chain(&sample_games()) {
            db.append(g).unwrap();
        }
        assert_eq!(db.game_stats().unwrap().iter().filter(|s| s.deleted).count(), 0);
        let generation = db.generation();
        assert_eq!(db.set_deleted_many(&[0, 2, 3], true).unwrap(), 3);
        assert!(db.generation() > generation);
        assert_eq!(db.set_deleted_many(&[2, 1], true).unwrap(), 1, "2 was deleted already");
        let deleted: Vec<bool> = (0..4).map(|id| db.row(id).unwrap().deleted).collect();
        assert_eq!(deleted, [true, true, true, true]);
        assert!(db.game_stats().unwrap().iter().all(|s| s.deleted), "the cached stats follow");
        // An unknown id changes nothing.
        assert!(matches!(db.set_deleted_many(&[1, 9], false), Err(DbError::NotFound(9))));
        assert!(db.row(1).unwrap().deleted);
        assert_eq!(db.set_deleted_many(&[1, 3], false).unwrap(), 2);
        let path = db.path().to_path_buf();
        drop(db);
        let db = Database::open(&path).unwrap();
        let deleted: Vec<bool> = (0..4).map(|id| db.row(id).unwrap().deleted).collect();
        assert_eq!(deleted, [true, false, true, false]);
    }

    #[test]
    fn read_prepared_matches_preparing_the_decoded_game() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Raw")).unwrap();
        let mut games = sample_games();
        games[1].headers.extra.push(("TimeControl".into(), "600+5".into()));
        games[1].headers.date = "2023.??.??".into();
        games.extend(read_pgn_str(
            "[Event \"Study\"]\n[Round \"4\"]\n[SetUp \"1\"]\n[FEN \"8/8/8/4k3/8/8/4P3/4K3 w - - 0 1\"]\n\n1. Kd2 {a}  *\n",
        ));
        for g in &games {
            db.append(g).unwrap();
        }
        db.set_deleted(1, true).unwrap();
        assert!(db.row(2).unwrap().has_setup);
        for id in 0..3 {
            let raw = db.read_prepared(id).unwrap();
            assert_eq!(raw, PreparedGame::new(&db.read_game(id).unwrap()), "game {id}");
            assert_eq!(raw.flags & FLAG_DELETED, 0, "a copy isn't deleted");
        }
    }

    #[test]
    fn rename_and_merge_names() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Names")).unwrap();
        for g in sample_games() {
            db.append(&g).unwrap();
        }
        let bob = db.names(NameKind::Player).id_of("Bob").unwrap();
        assert_eq!(db.name_counts(NameKind::Player).unwrap()[bob as usize], 2);
        // A plain rename: one table entry changes, every game follows.
        assert_eq!(db.rename_name(NameKind::Player, bob, "Bob Smith").unwrap(), 0);
        assert_eq!(db.row(0).unwrap().black, "Bob Smith");
        assert_eq!(db.row(1).unwrap().white, "Bob Smith");
        // Renaming onto an existing name merges the two.
        let carol = db.names(NameKind::Player).id_of("Carol").unwrap();
        assert_eq!(db.rename_name(NameKind::Player, carol, "Bob Smith").unwrap(), 1);
        assert_eq!(db.row(1).unwrap().black, "Bob Smith");
        let counts = db.name_counts(NameKind::Player).unwrap();
        assert_eq!((counts[bob as usize], counts[carol as usize]), (2, 0));
        assert!(matches!(db.rename_name(NameKind::Player, 0, "x"), Err(DbError::Invalid(_))));
        let path = db.path().to_path_buf();
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(db.row(1).unwrap().black, "Bob Smith");
        assert_eq!(db.row(0).unwrap().black, "Bob Smith");
    }

    #[test]
    fn compaction_drops_deleted_games_and_garbage() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Pack")).unwrap();
        let games = sample_games();
        for g in &games {
            db.append(g).unwrap();
        }
        db.append(&games[0]).unwrap();
        db.set_deleted(1, true).unwrap();
        let mut edited = games[0].clone();
        edited.headers.white = "Zoe".into();
        db.replace(0, &edited).unwrap(); // leaves the old blob behind
        let before = std::fs::metadata(db.path().join(BLOB_FILE)).unwrap().len();
        let s = db.compact(&crate::NoProgress).unwrap();
        assert_eq!((s.kept, s.removed), (2, 1));
        assert_eq!(s.mapping, [Some(0), None, Some(1)]);
        assert!(std::fs::metadata(db.path().join(BLOB_FILE)).unwrap().len() < before);
        assert_eq!(db.count(), 2);
        assert_eq!(db.read_game(0).unwrap(), edited);
        assert_eq!(db.read_game(1).unwrap(), games[0]);
        // "Carol" only played in the deleted game: the name is gone.
        assert_eq!(db.names(NameKind::Player).id_of("Carol"), None);
        // Writing after a compaction works, and it all survives a reopen.
        db.append(&games[1]).unwrap();
        let path = db.path().to_path_buf();
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(db.count(), 3);
        assert_eq!(db.read_game(2).unwrap(), games[1]);
        assert!(!path.join(COMPACT_MARKER).exists());
    }

    #[test]
    fn interrupted_compaction_is_finished_or_undone_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Crash")).unwrap();
        for g in sample_games() {
            db.append(&g).unwrap();
        }
        let path = db.path().to_path_buf();
        drop(db);
        let size = Database::summary(&path).unwrap().size_bytes;
        // Crash before the commit: stray .new files are deleted.
        std::fs::write(path.join("games.idx.new"), b"partial").unwrap();
        let summary = Database::summary(&path).unwrap();
        assert_eq!(summary.games, 2, "the old index stands");
        assert_eq!(summary.size_bytes, size, "a compaction's new files aren't counted");
        let db = Database::open(&path).unwrap();
        assert_eq!(db.count(), 2);
        assert!(!path.join("games.idx.new").exists());
        drop(db);
        // Crash after the commit: the .new files replace the old ones.
        let files = [IDX_FILE, BLOB_FILE, IDS_FILE, ORIGINS_FILE].into_iter().chain(NAME_FILES);
        let copy = tempfile::tempdir().unwrap();
        let uid = {
            let mut other = Database::create(&copy.path().join("Other")).unwrap();
            other.append(&sample_games()[1]).unwrap();
            for name in files.clone() {
                std::fs::copy(other.path().join(name), path.join(format!("{name}{NEW_SUFFIX}"))).unwrap();
            }
            other.uid(0).unwrap()
        };
        std::fs::write(path.join(COMPACT_MARKER), b"compact\n").unwrap();
        assert_eq!(Database::summary(&path).unwrap().games, 1, "the new index, as opening will make it");
        let db = Database::open(&path).unwrap();
        assert_eq!(db.count(), 1);
        assert_eq!(db.row(0).unwrap().white, "Bob");
        assert_eq!(db.uids(0, 9).unwrap(), [uid], "with the new ids");
        assert!(!path.join(COMPACT_MARKER).exists());
        for name in files {
            assert!(!path.join(format!("{name}{NEW_SUFFIX}")).exists(), "{name}");
        }
    }

    #[test]
    fn permanent_ids_stay_through_edits_deletion_and_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Ids")).unwrap();
        for g in sample_games() {
            db.append(&g).unwrap();
        }
        let uids = db.uids(0, 2).unwrap();
        assert_ne!(uids[0], uids[1]);
        assert_eq!(db.uid(1).unwrap(), uids[1]);
        assert!(matches!(db.uid(2), Err(DbError::NotFound(2))));
        assert_eq!(db.uids(1, 5).unwrap(), [uids[1]], "clamped to the count");
        assert_eq!(db.game_by_uid(uids[1]).unwrap(), Some(1));

        let mut edited = sample_games()[1].clone();
        edited.headers.white = "Dave".into();
        db.replace(0, &edited).unwrap();
        db.set_deleted(1, true).unwrap();
        assert_eq!(db.uids(0, 2).unwrap(), uids, "an edit and a delete keep them");
        assert_eq!(db.game_by_uid(uids[1]).unwrap(), Some(1), "a deleted game is found");
        db.set_deleted(1, false).unwrap();
        assert_eq!(db.uid(1).unwrap(), uids[1], "an undelete too");
        let third = db.append(&edited).unwrap();
        let path = db.path().to_path_buf();
        drop(db);

        let mut db = Database::open(&path).unwrap();
        assert_eq!(db.uids(0, 2).unwrap(), uids);
        assert_eq!(db.game_by_uid(db.uid(third).unwrap()).unwrap(), Some(third));
        assert!(!uids.contains(&db.uid(third).unwrap()), "a copy of the same game is another game");
        assert_eq!(db.origin(third).unwrap(), None);
        assert_eq!(std::fs::read_to_string(path.join(META_FILE)).unwrap().lines().next(), Some("chessdb 3"));
    }

    /// A compaction moves games to other slots; their permanent ids stay,
    /// in a handle that had looked them up (its map follows) and in one
    /// that hadn't.
    #[test]
    fn compaction_moves_slots_and_keeps_permanent_ids() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Ids")).unwrap();
        for _ in 0..3 {
            for g in sample_games() {
                db.append(&g).unwrap();
            }
        }
        let uids = db.uids(0, 6).unwrap();
        db.set_deleted_many(&[0, 3, 4], true).unwrap();
        let path = db.path().to_path_buf();
        // The same database, compacted by a handle that had built its map.
        let copy = dir.path().join("Copy.chessdb");
        std::fs::create_dir(&copy).unwrap();
        for entry in std::fs::read_dir(&path).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
        }
        let mut looked_up = Database::open(&copy).unwrap();
        assert_eq!(looked_up.game_by_uid(uids[5]).unwrap(), Some(5));

        for db in [&mut db, &mut looked_up] {
            let summary = db.compact(&crate::NoProgress).unwrap();
            assert_eq!(summary.mapping, [None, Some(0), Some(1), None, None, Some(2)]);
            assert_eq!(db.uids(0, 9).unwrap(), [uids[1], uids[2], uids[5]]);
            for (old, new) in summary.mapping.iter().enumerate() {
                assert_eq!(db.game_by_uid(uids[old]).unwrap(), *new, "game {old}");
            }
            let added = db.append(&sample_games()[0]).unwrap();
            assert_eq!(added, 3);
            assert_eq!(db.game_by_uid(db.uid(added).unwrap()).unwrap(), Some(3));
        }
        drop(db);
        let mut db = Database::open(&path).unwrap();
        assert_eq!(db.uids(0, 3).unwrap(), [uids[1], uids[2], uids[5]]);
        assert_eq!(db.game_by_uid(uids[5]).unwrap(), Some(2));
        assert_eq!(db.game_by_uid(uids[0]).unwrap(), None);
    }

    /// A compaction of a database holding copies builds the map of ids to
    /// find which origins to keep; the map stays only if it was there
    /// before, renumbered.
    #[test]
    fn compaction_keeps_the_map_of_ids_only_if_it_was_built() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Map")).unwrap();
        let origin = mint(1).unwrap()[0];
        for _ in 0..2 {
            let game = &sample_games()[0];
            db.append(game).unwrap();
            db.append_prepared(&[PreparedGame::new(game).with_origin(origin)]).unwrap();
        }
        let copy = db.uid(3).unwrap();
        db.set_deleted(0, true).unwrap();
        db.compact(&crate::NoProgress).unwrap();
        assert!(db.uid_index.is_none(), "nothing had looked an id up");
        assert_eq!(db.origin(2).unwrap(), Some(origin));

        assert_eq!(db.game_by_uid(copy).unwrap(), Some(2));
        db.set_deleted(0, true).unwrap();
        db.compact(&crate::NoProgress).unwrap();
        assert!(db.uid_index.is_some(), "it had been built: it follows");
        assert_eq!(db.game_by_uid(copy).unwrap(), Some(1));
        assert_eq!(db.origin(1).unwrap(), Some(origin));
    }

    /// What a copy has that its source doesn't: live games with no origin,
    /// after the first with one; a game sent there gets its origin.
    #[test]
    fn games_without_an_origin_are_the_ones_made_here() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Copy")).unwrap();
        let game = Game::default();
        let there = mint(2).unwrap();
        db.append(&game).unwrap(); // here before it was a copy
        db.append_prepared(&[PreparedGame::new(&game).with_origin(there[0])]).unwrap();
        db.append(&game).unwrap();
        db.append(&game).unwrap();
        db.set_deleted(3, true).unwrap();
        let (first, made) = (db.uid(0).unwrap(), db.uid(2).unwrap());
        assert_eq!(db.games_without_origin(false).unwrap(), [made]);
        assert_eq!(db.games_without_origin(true).unwrap(), [first, made]);
        db.set_origin(2, there[1]).unwrap();
        assert_eq!(db.origin(2).unwrap(), Some(there[1]));
        assert!(db.games_without_origin(false).unwrap().is_empty());
        let path = db.path().to_path_buf();
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(db.games_by_origin().unwrap()[&there[1]], 2, "kept");
    }

    /// A copy's games by their origin: only those copied in, at their slots,
    /// through a compaction too.
    #[test]
    fn games_are_found_by_their_origin() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Origins")).unwrap();
        assert!(db.games_by_origin().unwrap().is_empty());
        let there = mint(2).unwrap();
        let game = &sample_games()[0];
        db.append(game).unwrap();
        db.append_prepared(&[PreparedGame::new(game).with_origin(there[0])]).unwrap();
        db.append(game).unwrap();
        db.append_prepared(&[PreparedGame::new(game).with_origin(there[1])]).unwrap();
        let map = db.games_by_origin().unwrap();
        assert_eq!(map, HashMap::from([(there[0], 1), (there[1], 3)]));
        db.set_deleted_many(&[0, 1], true).unwrap();
        db.compact(&crate::NoProgress).unwrap();
        assert_eq!(db.games_by_origin().unwrap(), HashMap::from([(there[1], 1)]));
    }

    /// A commit writes its permanent ids, and its copies' origins, before
    /// the records and the count: one whose ids or origins can't be written
    /// (their files are open read-only under the database here) commits
    /// nothing, on disk or in memory, and the next one works.
    #[test]
    fn a_commit_whose_ids_or_origins_fail_commits_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Failing")).unwrap();
        let [a, b] = <[Game; 2]>::try_from(sample_games()).unwrap();
        db.append(&a).unwrap();
        let first = db.uid(0).unwrap();
        assert_eq!(db.game_by_uid(first).unwrap(), Some(0), "the map is built");
        let path = db.path().to_path_buf();
        let committed = |db: &Database| (db.count(), Database::summary(&path).unwrap().games);

        let ids = std::mem::replace(&mut db.ids, IdsFile::read_only(&path.join(IDS_FILE)));
        assert!(db.append(&b).is_err());
        assert_eq!(committed(&db), (1, 1), "a failed id write commits nothing");
        db.ids = ids;

        let copy = || PreparedGame::new(&b).with_origin(first);
        let origins = std::mem::replace(&mut db.origins, Origins::read_only(&path.join(ORIGINS_FILE)));
        assert!(db.append_prepared(&[copy()]).is_err());
        assert_eq!(committed(&db), (1, 1), "nor a failed origin write");
        assert_eq!(db.append(&b).unwrap(), 1, "a game that isn't a copy writes no origin");
        db.origins = origins;
        assert_eq!(db.append_prepared(&[copy()]).unwrap(), 2..3);

        let uids = db.uids(0, 9).unwrap();
        assert_eq!(uids.iter().collect::<std::collections::HashSet<_>>().len(), 3);
        for (slot, uid) in (0..).zip(&uids) {
            assert_eq!(db.game_by_uid(*uid).unwrap(), Some(slot));
        }
        assert_eq!((db.origin(1).unwrap(), db.origin(2).unwrap()), (None, Some(first)));
        drop(db);
        let mut db = Database::open(&path).unwrap();
        assert_eq!(db.uids(0, 9).unwrap(), uids);
        assert_eq!(db.origin(2).unwrap(), Some(first));
    }

    fn study_link(chapter: &str) -> StudyLink {
        StudyLink {
            study: "Stud1234".into(),
            chapter: chapter.into(),
            mode: crate::SyncMode::Follow,
            last_modified: None,
            base: format!("[ChapterURL \"https://lichess.org/study/Stud1234/{chapter}\"]\n\n1. e4 *"),
            layer: vec![9],
        }
    }

    /// A game appended linked (NET-13) commits its link before its record
    /// and the count: when the links can't be written, nothing is committed;
    /// when the records can't be, the link is left for an id no game has,
    /// which nothing finds, and the chapter stays free.
    #[test]
    fn a_game_appended_linked_commits_its_link_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Linked")).unwrap();
        let [a, b] = <[Game; 2]>::try_from(sample_games()).unwrap();
        db.append_prepared(&[PreparedGame::new(&a).with_link(study_link("chap0001"))]).unwrap();
        let path = db.path().to_path_buf();
        let committed = |db: &Database| (db.count(), Database::summary(&path).unwrap().games);

        let links = db.links.take();
        db.links = Some(Links::read_only(&path.join(LINKS_FILE)));
        let linked = || PreparedGame::new(&b).with_link(study_link("chap0002"));
        assert!(db.append_prepared(&[linked()]).is_err());
        assert_eq!(committed(&db), (1, 1), "a failed link write commits nothing");
        db.links = links;
        assert_eq!(db.link_by_chapter("Stud1234", "chap0002").unwrap(), None);

        let idx = std::mem::replace(&mut db.idx, File::open(path.join(IDX_FILE)).unwrap());
        assert!(db.append_prepared(&[linked()]).is_err());
        assert_eq!(committed(&db), (1, 1));
        db.idx = idx;
        assert_eq!(db.link_by_chapter("Stud1234", "chap0002").unwrap(), None, "its game isn't there");
        assert_eq!(db.links().unwrap().len(), 1);
        // The chapter is free: the next append takes it.
        assert_eq!(db.append_prepared(&[linked()]).unwrap(), 1..2);
        let uid = db.uid(1).unwrap();
        assert_eq!(
            db.link_by_chapter("Stud1234", "chap0002").unwrap().map(|l| (l.uid, l.game)),
            Some((uid, 1))
        );
        drop(db);
        let mut db = Database::open(&path).unwrap();
        assert_eq!(db.link(uid).unwrap(), Some(study_link("chap0002")));
        assert_eq!(db.links().unwrap().iter().map(|l| l.game).collect::<Vec<_>>(), [0, 1]);
    }

    /// Chapters already linked are refused before anything is written,
    /// whatever else the batch holds.
    #[test]
    fn an_append_linking_a_linked_chapter_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Taken")).unwrap();
        let g = &sample_games()[0];
        db.append_prepared(&[PreparedGame::new(g).with_link(study_link("chap0001"))]).unwrap();
        let blob = std::fs::metadata(db.path().join(BLOB_FILE)).unwrap().len();
        for batch in [
            vec![PreparedGame::new(g), PreparedGame::new(g).with_link(study_link("chap0001"))],
            vec![
                PreparedGame::new(g).with_link(study_link("chap0002")),
                PreparedGame::new(g).with_link(study_link("chap0002")),
            ],
            vec![PreparedGame::new(g).with_link(StudyLink { study: String::new(), ..study_link("x") })],
        ] {
            assert!(matches!(db.append_prepared(&batch), Err(DbError::Invalid(_))));
            assert_eq!(db.count(), 1);
            assert_eq!(std::fs::metadata(db.path().join(BLOB_FILE)).unwrap().len(), blob);
        }
    }

    #[test]
    fn summary_reads_the_count_and_size_without_opening() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Summary")).unwrap();
        let path = db.path().to_path_buf();
        let empty = Database::summary(&path).unwrap();
        assert_eq!((empty.games, empty.size_bytes), (0, db.info().size_bytes));
        for g in sample_games() {
            db.append(&g).unwrap();
        }
        // While this handle has it open (and locked), as another process might.
        let info = db.info();
        assert_eq!(Database::summary(&path).unwrap(), DbSummary { games: 2, size_bytes: info.size_bytes });
        drop(db);

        // Uncommitted records past the count don't count.
        {
            let idx = OpenOptions::new().append(true).open(path.join(IDX_FILE)).unwrap();
            std::io::Write::write_all(&mut &idx, &[0u8; RECORD_SIZE]).unwrap();
        }
        assert_eq!(Database::summary(&path).unwrap().games, 2);
        assert_eq!(Database::open(&path).unwrap().count(), 2);

        // It fails where opening fails.
        assert!(matches!(Database::summary(dir.path()), Err(DbError::NotADatabase(_))));
        assert!(Database::is_database(&path) && !Database::is_database(dir.path()));
        std::fs::write(path.join(META_FILE), "chessdb 99\n").unwrap();
        assert!(Database::is_database(&path), "a newer version is still a database");
        assert!(matches!(Database::summary(&path), Err(DbError::UnsupportedVersion(99))));
    }

    /// R5-4: an I/O error while records are written in place (here every
    /// write to the index fails: it's open read-only under the database)
    /// still moves the generation on, and drops the cached sort orders where
    /// headers change and the cached stats, whichever writer it is: a
    /// partial write may have changed some records.
    #[test]
    fn a_failed_record_write_still_drops_what_trusted_the_records() {
        type Writer = Box<dyn Fn(&mut Database) -> Result<(), DbError>>;
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Failing")).unwrap();
        for g in sample_games() {
            db.append(&g).unwrap();
        }
        let rec = db.record(0).unwrap();
        let edited = IndexRecord { white_elo: 2000, ..rec };
        let read_write = std::mem::replace(&mut db.idx, File::open(db.dir.join(IDX_FILE)).unwrap());
        let spec = SortSpec::new(crate::SortKey::White, true);
        let writers: [(&str, bool, Writer); 5] = [
            (
                "replace",
                true,
                Box::new(|db| {
                    let game = db.read_game(1)?;
                    db.replace(1, &game)
                }),
            ),
            ("rewrite_records", true, Box::new(move |db| db.rewrite_records(&mut [(0, None, edited)]))),
            ("revert_records", true, Box::new(move |db| db.revert_records(&[(0, rec, edited)]).map(|_| ()))),
            ("set_deleted_many", false, Box::new(|db| db.set_deleted_many(&[0, 1], true).map(|_| ()))),
            ("mark_deleted", false, Box::new(move |db| db.mark_deleted(&[(0, rec)]).map(|_| ()))),
        ];
        for (name, headers, write) in writers {
            db.store_sort(spec, Arc::new(vec![0, 1]), 0);
            db.game_stats().unwrap();
            let (generation, epoch) = (db.generation(), db.sort_epoch());
            assert!(write(&mut db).is_err(), "{name}: the write fails");
            assert_eq!(db.generation(), generation + 1, "{name}");
            assert_eq!((db.has_sort(spec), db.sort_epoch() == epoch), (!headers, !headers), "{name}");
            assert!(db.stats.is_none(), "{name}");
        }
        // Nothing was written; with the index writable again, it all works.
        db.idx = read_write;
        assert_eq!(db.record(0).unwrap(), rec);
        assert_eq!(db.set_deleted_many(&[0, 1], true).unwrap(), 2);
        assert!(db.game_stats().unwrap().iter().all(|s| s.deleted));
    }

    /// ANL-03: annotations are replaced several games at once, keeping the
    /// sort orders and the position index, and only annotations.
    #[test]
    fn replacing_annotations_keeps_sorts_and_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Notes")).unwrap();
        for g in sample_games() {
            db.append(&g).unwrap();
        }
        db.set_deleted(1, true).unwrap();
        let spec = SortSpec::new(crate::SortKey::White, true);
        db.store_sort(spec, Arc::new(vec![0, 1]), 0);
        let (generation, epoch) = (db.generation(), db.sort_epoch());

        let annotated = |db: &Database, id| {
            let mut g = db.read_game(id).unwrap();
            let first = g.root().children[0];
            g.node_mut(first).commands.push(("eval".into(), "0.3".into()));
            g.headers.annotator = "Fake UCI".into();
            (id, g)
        };
        let games = [annotated(&db, 0), annotated(&db, 1)];
        db.replace_annotations(&games).unwrap();
        assert!(db.has_sort(spec) && db.sort_epoch() == epoch && db.generation() == generation + 1);
        assert!(db.record(1).unwrap().is_deleted(), "the deleted flag is kept");

        // Other moves: refused, with nothing written, not even the game
        // before it in the batch.
        let before = db.record(0).unwrap();
        let mut shorter = annotated(&db, 1);
        let first = shorter.1.root().children[0];
        shorter.1.node_mut(first).children.clear();
        assert!(matches!(db.replace_annotations(&[annotated(&db, 0), shorter]), Err(DbError::Invalid(_))));
        assert_eq!(db.record(0).unwrap(), before);

        // A header the list sorts by: the sort orders go.
        let mut other = db.read_game(1).unwrap();
        other.headers.white_elo = Some(1234);
        db.replace_annotations(&[(1, other)]).unwrap();
        assert!(!db.has_sort(spec) && db.sort_epoch() > epoch);

        // Still there after reopening.
        let path = db.path().to_path_buf();
        drop(db);
        let db = Database::open(&path).unwrap();
        for (id, game) in &games {
            let read = db.read_game(*id).unwrap();
            assert_eq!(read.headers.annotator, "Fake UCI");
            assert_eq!(read.node(read.root().children[0]), game.node(game.root().children[0]));
        }
    }

    #[test]
    fn create_refuses_existing_and_open_refuses_non_db() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::create(&dir.path().join("A")).unwrap();
        let path = db.path().to_path_buf();
        drop(db);
        assert!(matches!(Database::create(&path), Err(DbError::AlreadyExists(_))));
        assert!(matches!(Database::open(dir.path()), Err(DbError::NotADatabase(_))));
    }
}
