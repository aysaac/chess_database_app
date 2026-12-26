//! Integrity check and repair (DB-12). What "consistent" means is in
//! `docs/file-format.md` › Checking and repairing.
//!
//! Two parts, as opening a database already mends what a crash leaves:
//!
//! - The **files** of a database that isn't open ([`check_path`]), read
//!   without changing them: headers, lengths against the committed count,
//!   name tables, leftovers of interrupted writes. If opening would lose
//!   something, or can't work, the check stops there and says so.
//! - The **games** of an open database ([`check_database`]): every record
//!   and blob, the names and permanent ids they need, origins and links, and
//!   the position index. It streams: games are read in batches under the
//!   database's lock and decoded outside it, and what stays in memory is a
//!   few bits a game, plus 8 bytes a game while permanent ids are compared.
//!   Changes made meanwhile are fine; only the position index can't be
//!   compared then.
//!
//! The position index is compared without rebuilding it: every entry that
//! the games make is hashed and the hashes summed, then those in the index
//! are. The sums agree when the entries do, in any order.
//!
//! A repair ([`repair_path`], [`repair_database`]) checks again itself, so it
//! never acts on an old report, changes only what the check calls repairable
//! ([`Remedy::Repair`]), through the database's own crash-safe commits, says
//! everything it changed, and checks once more. Blobs are never touched. A
//! game that can't be read is marked as deleted, which can be undone until
//! the database is compacted.
//!
//! The format has no checksums: a damaged byte that still makes a legal
//! game (another move, a changed letter) can't be noticed.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::blob::decode_game;
use crate::bytes::u64_at;
use crate::database::{
    BLOB_FILE, BLOB_MAGIC, COMPACT_MARKER, IDX_COUNT_OFFSET, IDX_FILE, IDX_HEADER, IDX_MAGIC, META_FILE,
    META_VERSION, NAME_FILES, NEW_SUFFIX, header, lock_dir, matching_record, read_meta,
};
use crate::io::{read_exact_at, write_all_at};
use crate::links::LINKS_FILE;
use crate::marks::MARKS_FILE;
use crate::medals::MEDALS_FILE;
use crate::names::{self, read_names};
use crate::positions::{PosEntry, game_entries};
use crate::record::{FLAG_DELETED, IndexRecord, RECORD_SIZE};
use crate::uid::{self, GameUid, IDS_FILE, ORIGINS_FILE, tmp_path};
use crate::{
    Database, DbError, GameId, GameSet, IndexPlan, NameKind, Progress, rebuild_position_index,
    update_position_index,
};

/// Examples kept of each kind of problem.
const EXAMPLES: usize = 20;
/// Games a repair names one by one in what it changed.
const DETAILS: usize = 1000;
/// Games read per lock of the database, at most, and bytes of their blobs
/// (a damaged length can be most of the file).
const BATCH: u32 = 4096;
const BATCH_BYTES: usize = 64 << 20;
/// Games repaired per commit.
const REPAIR_BATCH: usize = 4096;
/// Position index entries and origins read per lock.
const ENTRIES: u64 = 64 * 1024;
/// Index entries that take about as long to check as a game, for progress.
const ENTRIES_PER_GAME: u64 = 200;

const DAMAGED_SUFFIX: &str = ".damaged";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    /// Something is damaged or lost, or shows wrong.
    Error,
    /// Harmless: left over, or not up to date.
    Warning,
}

/// In the order a report lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FindingKind {
    /// A file the database can't do without is gone or empty.
    MissingFile,
    /// A file's header isn't what it must be.
    DamagedHeader,
    /// A file is of a version this app doesn't know.
    UnknownVersion,
    /// `games.idx` holds fewer games than its header says.
    IndexCutShort,
    /// `games.ids` or `games.origins` is missing or lost its end.
    IdsLost,
    /// A name table ends before a name games use.
    NamesCutShort,
    /// A name with bytes that aren't text.
    DamagedName,
    /// A commit a crash cut short.
    UncommittedTail,
    /// A temporary file nothing needs any more.
    LeftoverFile,
    /// A compaction a crash cut short after its commit.
    UnfinishedCompaction,
    /// A game whose moves can't be read.
    UnreadableGame,
    /// One that's marked as deleted already.
    UnreadableDeletedGame,
    /// The disk failed to read a game.
    DiskError,
    /// A game's record names a player, event… the name tables don't have.
    UnknownName,
    /// A record that says something else than its game.
    RecordMismatch,
    /// A permanent id that isn't one, or that two games have.
    BadId,
    DanglingOrigin,
    DanglingLink,
    /// A study link whose stored chapter can't be read.
    DamagedLink,
    /// `games.links` can't be read at all.
    LinksUnreadable,
    /// `games.medals` or `games.marks` can't be read.
    TagsUnreadable,
    /// The position index doesn't cover all games yet.
    IndexBehind,
    /// The position index says something else than the games.
    IndexMismatch,
}

/// What can be done about a finding, in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Remedy {
    /// What a repair does.
    Repair(String),
    /// Opening the database for this check did it.
    Done(String),
    /// Nothing here can; what the user can do.
    Manual(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub kind: FindingKind,
    pub severity: Severity,
    /// How many games, names, links or files it's about.
    pub count: u64,
    /// What's wrong, a sentence without its full stop.
    pub what: String,
    pub remedy: Remedy,
    /// The first ones (at most 20). Games are numbered as lists show them,
    /// from 1.
    pub examples: Vec<String>,
}

impl Finding {
    fn new(kind: FindingKind, severity: Severity, count: u64, what: String, remedy: Remedy) -> Finding {
        Finding { kind, severity, count, what, remedy, examples: Vec::new() }
    }

    fn with(mut self, examples: Vec<String>) -> Finding {
        self.examples = examples;
        self.examples.truncate(EXAMPLES);
        self
    }

    pub fn repairable(&self) -> bool {
        matches!(self.remedy, Remedy::Repair(_))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckReport {
    /// Errors first. Empty for a sound database.
    pub findings: Vec<Finding>,
    /// The games were read. False when the files alone show damage that
    /// opening the database would make worse, or that keeps it from opening.
    pub complete: bool,
    pub games: u32,
    /// Those of them marked as deleted.
    pub deleted: u32,
    /// Position index entries compared with the games.
    pub positions: u64,
    /// The position index wasn't compared: the database changed meanwhile.
    pub index_skipped: bool,
    /// Bytes of `games.blob` no game uses (earlier versions of edited
    /// games), which a compaction frees.
    pub unused_bytes: u64,
}

impl CheckReport {
    pub fn errors(&self) -> usize {
        self.findings.iter().filter(|f| f.severity == Severity::Error).count()
    }

    pub fn warnings(&self) -> usize {
        self.findings.len() - self.errors()
    }

    /// Whether a repair would change anything.
    pub fn repairable(&self) -> bool {
        // Not while something keeps the database from opening for good.
        (self.complete || !self.findings.iter().any(blocks)) && self.findings.iter().any(Finding::repairable)
    }

    pub fn finding(&self, kind: FindingKind) -> Option<&Finding> {
        self.findings.iter().find(|f| f.kind == kind)
    }

    fn sort(&mut self) {
        self.findings.sort_by_key(|f| (f.severity == Severity::Warning, f.kind));
    }
}

/// Whether a finding about the files means no repair can open the database.
fn blocks(f: &Finding) -> bool {
    f.severity == Severity::Error && matches!(f.remedy, Remedy::Manual(_))
}

/// Something a repair changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub what: String,
    /// The games it's about, one by one (the first 1,000).
    pub details: Vec<String>,
}

impl Change {
    fn new(what: impl Into<String>) -> Change {
        Change { what: what.into(), details: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairOutcome {
    pub changes: Vec<Change>,
    /// Why it stopped partway, if it did: `changes` were made, the rest not.
    pub failed: Option<String>,
    /// The check after it; `None` if it was stopped or failed.
    pub report: Option<CheckReport>,
}

/// `1 game`, `1,234 games`.
fn count(n: u64, one: &str, many: &str) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    format!("{out} {}", if n == 1 { one } else { many })
}

fn games(n: u64) -> String {
    count(n, "game", "games")
}

fn backup() -> Remedy {
    Remedy::Manual("Restore the database from a backup.".into())
}

// ---- the files of a database that isn't open -------------------------------

/// What opening the database does about a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opening {
    /// Mends it, losing nothing.
    Mends,
    /// Fails, or loses something: the user decides first.
    Stops,
    /// Nothing; the check of the open database finds it again.
    Leaves,
}

/// A change to a file before the database is opened.
enum FileFix {
    /// Writes the header again.
    Header { path: PathBuf, bytes: Vec<u8>, what: String },
    /// Writes the committed count.
    Count { path: PathBuf, count: u64, what: String },
    /// Keeps a copy of a file opening will cut.
    KeepCopy(PathBuf),
    /// Removes a file without any whole entry; opening makes a new one.
    Remove { path: PathBuf },
    /// Nothing before; opening does this.
    ByOpening(String),
}

#[derive(Default)]
struct Files {
    findings: Vec<(Finding, Opening)>,
    fixes: Vec<FileFix>,
    games: u32,
}

impl Files {
    fn add(&mut self, opening: Opening, finding: Finding) {
        self.findings.push((finding, opening));
    }

    fn stops(&self) -> bool {
        self.findings.iter().any(|(_, o)| *o == Opening::Stops)
    }
}

enum HeaderState {
    Fine,
    Missing,
    /// Shorter than its header.
    Short,
    Damaged,
    Version(u32),
}

fn header_state(path: &Path, magic: &[u8; 8], size: u64) -> Result<HeaderState, DbError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HeaderState::Missing),
        Err(e) => return Err(e.into()),
    };
    if file.metadata()?.len() < size {
        return Ok(HeaderState::Short);
    }
    let mut h = [0u8; 12];
    read_exact_at(&file, &mut h, 0)?;
    // Every file's version is 1 so far.
    Ok(match (&h[..8] == magic, u32::from_le_bytes([h[8], h[9], h[10], h[11]])) {
        (false, _) => HeaderState::Damaged,
        (true, 1) => HeaderState::Fine,
        (true, version) => HeaderState::Version(version),
    })
}

/// Files an interrupted write left. While the database is open, a position
/// index build may be using its temporary files, and opening the database
/// removes those: they're looked for only in a closed one.
fn leftovers(dir: &Path, open: bool) -> Result<Vec<PathBuf>, DbError> {
    let mut found = Vec::new();
    let mut look = |path: PathBuf| {
        if path.is_file() {
            found.push(path);
        }
    };
    for name in NAME_FILES.into_iter().chain([IDS_FILE, ORIGINS_FILE, LINKS_FILE, MEDALS_FILE, MARKS_FILE]) {
        look(tmp_path(&dir.join(name)));
        look(dir.join(format!("{name}{NEW_SUFFIX}")));
    }
    for name in [IDX_FILE, BLOB_FILE] {
        look(dir.join(format!("{name}{NEW_SUFFIX}")));
    }
    for name in [META_FILE, COMPACT_MARKER] {
        look(dir.join(name).with_extension("tmp"));
    }
    if !open {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if (name.starts_with("positions") || name.starts_with("openings")) && name.ends_with(".tmp") {
                look(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn leftover_finding(found: &[PathBuf]) -> Finding {
    let n = found.len() as u64;
    Finding::new(
        FindingKind::LeftoverFile,
        Severity::Warning,
        n,
        format!("{} left over from an interrupted write", count(n, "temporary file", "temporary files")),
        Remedy::Repair(
            if n == 1 { "Delete it; nothing uses it." } else { "Delete them; nothing uses them." }.into(),
        ),
    )
    .with(found.iter().map(|p| file_name(p)).collect())
}

fn tail_finding(file: &str, bytes: u64, what: &str) -> Finding {
    Finding::new(
        FindingKind::UncommittedTail,
        Severity::Warning,
        1,
        format!("{file} ends in {what} ({}) of a write that was interrupted", count(bytes, "byte", "bytes")),
        Remedy::Repair("Cut it off, as opening the database does; it was never part of the database.".into()),
    )
}

/// The highest id of each name table (by [`NameKind`]) the first `n`
/// records of the index use.
fn names_used(idx: &File, n: u64) -> Result<[u32; 4], DbError> {
    let mut max = [0u32; 4];
    let mut start = 0;
    let mut buf = Vec::new();
    while start < n {
        let len = (n - start).min(64 * 1024);
        buf.resize(len as usize * RECORD_SIZE, 0);
        read_exact_at(idx, &mut buf, IDX_HEADER + start * RECORD_SIZE as u64)?;
        for b in buf.as_chunks::<RECORD_SIZE>().0 {
            let r = IndexRecord::decode(b);
            for (max, id) in max.iter_mut().zip([r.white.max(r.black), r.event, r.site, r.annotator]) {
                *max = id.max(*max);
            }
        }
        start += len;
    }
    Ok(max)
}

/// Checks the files of the database in `dir`, which isn't open (its lock is
/// held), reading them only.
fn check_files(dir: &Path) -> Result<Files, DbError> {
    use FindingKind::*;
    let mut out = Files::default();
    let version = match read_meta(dir) {
        Ok((version, _)) => version,
        Err(DbError::NotADatabase(_)) if dir.join(IDX_FILE).exists() => {
            let what = format!("{META_FILE}, which says this folder is a database, is missing or damaged");
            out.add(Opening::Stops, Finding::new(MissingFile, Severity::Error, 1, what, backup()));
            return Ok(out);
        }
        Err(e) => return Err(e),
    };
    if dir.join(COMPACT_MARKER).exists() {
        // Some files are the new ones, some still the old: nothing to
        // compare until opening finishes it.
        let what = "A compaction was interrupted while it put its new files in place".to_owned();
        let remedy = Remedy::Repair("Finish it, as opening the database does.".into());
        out.add(Opening::Mends, Finding::new(UnfinishedCompaction, Severity::Warning, 1, what, remedy));
        return Ok(out);
    }
    let left = leftovers(dir, false)?;
    if !left.is_empty() {
        out.add(Opening::Mends, leftover_finding(&left));
    }

    // Headers.
    let mut fine = Vec::new();
    // Name tables to look into: also those whose header is written again.
    let mut readable = Vec::new();
    let ids_here = version >= META_VERSION;
    let files = [(IDX_FILE, IDX_MAGIC, IDX_HEADER), (BLOB_FILE, BLOB_MAGIC, 16)]
        .into_iter()
        .chain(NAME_FILES.map(|n| (n, names::MAGIC, 16)))
        .chain(
            [(IDS_FILE, uid::IDS_MAGIC, 16), (ORIGINS_FILE, uid::ORIGINS_MAGIC, 16)]
                .into_iter()
                .filter(|_| ids_here),
        );
    for (name, magic, size) in files {
        let path = dir.join(name);
        let state = header_state(&path, magic, size)?;
        let derived = matches!(name, IDS_FILE | ORIGINS_FILE);
        match state {
            HeaderState::Fine => {
                fine.push(name);
                readable.push(name);
            }
            HeaderState::Missing | HeaderState::Short if derived => {
                let short = matches!(state, HeaderState::Short);
                let gone = if short { "is empty" } else { "is missing" };
                let (lost, remedy) = if name == IDS_FILE {
                    (
                        "the games' permanent ids are lost",
                        "Give every game a new permanent id. Study links and copies of a server's or cloud \
                         database lose track of their games, and the games lose their medals and marks.",
                    )
                } else {
                    (
                        "games copied in from other databases no longer say which game they're a copy of",
                        "Start an empty one.",
                    )
                };
                let what = format!("{name} {gone}: {lost}");
                out.add(
                    Opening::Stops,
                    Finding::new(IdsLost, Severity::Error, 1, what, Remedy::Repair(remedy.into())),
                );
                if short {
                    out.fixes.push(FileFix::Remove { path });
                }
                out.fixes.push(FileFix::ByOpening(if name == IDS_FILE {
                    "Gave every game a new permanent id".into()
                } else {
                    format!("Started an empty {name}")
                }));
            }
            HeaderState::Missing | HeaderState::Short => {
                let gone = if matches!(state, HeaderState::Missing) { "missing" } else { "empty" };
                let what = format!("{name} is {gone}");
                out.add(Opening::Stops, Finding::new(MissingFile, Severity::Error, 1, what, backup()));
            }
            HeaderState::Version(v) => {
                let what = format!("{name} is of version {v}, which this app doesn't know");
                let remedy = Remedy::Manual(
                    "Open the database with a newer version of the app, or restore it from a backup.".into(),
                );
                out.add(Opening::Stops, Finding::new(UnknownVersion, Severity::Error, 1, what, remedy));
            }
            HeaderState::Damaged => {
                readable.push(name);
                let what = format!("The first bytes of {name}, which say what the file is, are damaged");
                let remedy = Remedy::Repair("Write them again; what follows is then checked.".into());
                out.add(Opening::Stops, Finding::new(DamagedHeader, Severity::Error, 1, what, remedy));
                let mut bytes = header(magic, size);
                if name == IDX_FILE {
                    // Its count can't be trusted either: every whole record.
                    let len = std::fs::metadata(&path)?.len();
                    let held = (len - IDX_HEADER) / RECORD_SIZE as u64;
                    bytes[IDX_COUNT_OFFSET as usize..][..8].copy_from_slice(&held.to_le_bytes());
                }
                let what = format!("Wrote the header of {name} again");
                out.fixes.push(FileFix::Header { path, bytes, what });
            }
        }
    }

    // The committed count, which everything else is measured by.
    let idx_path = dir.join(IDX_FILE);
    let len = std::fs::metadata(&idx_path).map_or(0, |m| m.len());
    if len < IDX_HEADER {
        return Ok(out);
    }
    let idx = File::open(&idx_path)?;
    let held = (len - IDX_HEADER) / RECORD_SIZE as u64;
    let mut games_here = held;
    if fine.contains(&IDX_FILE) {
        let mut buf = [0u8; 8];
        read_exact_at(&idx, &mut buf, IDX_COUNT_OFFSET)?;
        let committed = u64_at(&buf, 0);
        if committed > held {
            let lost = committed - held;
            let what = format!(
                "games.idx, the list of games, holds {} but should hold {committed}: the end is cut off",
                games(held)
            );
            let remedy = Remedy::Repair(format!(
                "Keep the {} it holds. The other {} can't be brought back from here: if you have a \
                 backup, restore that instead.",
                games(held),
                count(lost, "entry", "entries"),
            ));
            out.add(Opening::Stops, Finding::new(IndexCutShort, Severity::Error, lost, what, remedy));
            let what = format!(
                "Set the number of games to the {held} the list holds ({} lost)",
                count(lost, "entry was", "entries were")
            );
            out.fixes.push(FileFix::Count { path: idx_path, count: held, what });
        } else {
            games_here = committed;
            let extra = len - IDX_HEADER - committed * RECORD_SIZE as u64;
            if extra > 0 {
                out.add(Opening::Mends, tail_finding(IDX_FILE, extra, "uncommitted games"));
            }
        }
    }
    out.games = u32::try_from(games_here).unwrap_or(u32::MAX);

    // Names: a torn end is harmless only while no game uses what it cuts.
    let used = names_used(&idx, games_here)?;
    for (name, used) in NAME_FILES.into_iter().zip(used) {
        if !readable.contains(&name) {
            continue;
        }
        let path = dir.join(name);
        let table = read_names(&path)?;
        if table.names.first().is_none_or(|n| !n.is_empty()) {
            let what = format!("{name} doesn't start as a table of names does");
            out.add(Opening::Stops, Finding::new(DamagedHeader, Severity::Error, 1, what, backup()));
            continue;
        }
        if !table.damaged.is_empty() {
            let shown = table.damaged.iter().map(|&i| table.names[i as usize].as_str());
            out.add(Opening::Leaves, damaged_names(table.damaged.len() as u64, shown));
        }
        if table.torn > 0 && used as usize >= table.names.len() {
            let lost = u64::from(used) + 1 - table.names.len() as u64;
            let what = format!(
                "{name} is damaged after {}: at least {} that games use can't be read",
                count(table.names.len() as u64 - 1, "name", "names"),
                count(lost, "more", "more"),
            );
            let remedy = Remedy::Repair(format!(
                "Leave those names empty in their games. The file as it is now is kept as \
                 {name}{DAMAGED_SUFFIX}."
            ));
            out.add(Opening::Stops, Finding::new(NamesCutShort, Severity::Error, lost, what, remedy));
            out.fixes.push(FileFix::KeepCopy(path));
        } else if table.torn > 0 {
            out.add(Opening::Mends, tail_finding(name, table.torn, "part of a name"));
        }
    }

    // Permanent ids and the tables keyed by them.
    if fine.contains(&IDS_FILE) {
        let len = std::fs::metadata(dir.join(IDS_FILE))?.len();
        let want = uid::HEADER + games_here * uid::UID_LEN;
        if len < want {
            let lost = games_here - (len - uid::HEADER) / uid::UID_LEN;
            let what = format!("games.ids is cut off: {} lost their permanent ids", games(lost));
            let remedy =
                Remedy::Repair("Give them new ones. Study links, medals and marks they had are lost.".into());
            out.add(Opening::Stops, Finding::new(IdsLost, Severity::Error, lost, what, remedy));
            out.fixes.push(FileFix::ByOpening(format!("Gave {} new permanent ids", games(lost))));
        } else if len > want {
            out.add(Opening::Mends, tail_finding(IDS_FILE, len - want, "ids"));
        }
    }
    if fine.contains(&ORIGINS_FILE) {
        let len = std::fs::metadata(dir.join(ORIGINS_FILE))?.len();
        let torn = (len - uid::HEADER) % uid::ORIGIN_LEN;
        if torn > 0 {
            out.add(Opening::Mends, tail_finding(ORIGINS_FILE, torn, "part of an entry"));
        }
    }
    let links = dir.join(LINKS_FILE);
    if ids_here && links.exists() {
        let file = File::open(&links)?;
        // Any other trouble with it is for the open database's check.
        if let Ok(end) = crate::links::read_header(&file, &links) {
            let len = file.metadata()?.len();
            if len > end {
                out.add(Opening::Mends, tail_finding(LINKS_FILE, len - end, "uncommitted links"));
            }
        }
    }
    Ok(out)
}

fn damaged_names<'a>(n: u64, shown: impl Iterator<Item = &'a str>) -> Finding {
    Finding::new(
        FindingKind::DamagedName,
        Severity::Error,
        n,
        format!("{} with bytes that aren't text", count(n, "name", "names")),
        Remedy::Repair(
            "Store them as shown here, with \u{FFFD} for what can't be read; then rename them.".into(),
        ),
    )
    .with(shown.take(EXAMPLES).map(str::to_owned).collect())
}

/// Copies `path` next to itself (`players.names.damaged`, `….damaged2`…).
fn keep_copy(path: &Path) -> Result<String, DbError> {
    let name = file_name(path);
    let mut kept = path.with_file_name(format!("{name}{DAMAGED_SUFFIX}"));
    let mut n = 2;
    while kept.exists() {
        kept = path.with_file_name(format!("{name}{DAMAGED_SUFFIX}{n}"));
        n += 1;
    }
    std::fs::copy(path, &kept)?;
    OpenOptions::new().read(true).write(true).open(&kept)?.sync_all()?;
    Ok(file_name(&kept))
}

impl FileFix {
    fn apply(self) -> Result<Option<Change>, DbError> {
        let write = |path: &Path, bytes: &[u8], at: u64| -> Result<(), DbError> {
            let file = OpenOptions::new().read(true).write(true).open(path)?;
            write_all_at(&file, bytes, at)?;
            file.sync_all()?;
            Ok(())
        };
        Ok(Some(Change::new(match self {
            FileFix::Header { path, bytes, what } => {
                write(&path, &bytes, 0)?;
                what
            }
            FileFix::Count { path, count, what } => {
                write(&path, &count.to_le_bytes(), IDX_COUNT_OFFSET)?;
                what
            }
            FileFix::KeepCopy(path) => {
                let copy = keep_copy(&path)?;
                format!("Cut the damaged end off {} (kept whole as {copy})", file_name(&path))
            }
            FileFix::Remove { path } => {
                std::fs::remove_file(&path)?;
                return Ok(None);
            }
            FileFix::ByOpening(what) => what,
        })))
    }
}

/// Opens the database whose files were checked: the app shares one it has
/// open, others just open it.
type Open<'a> = &'a mut dyn FnMut(&Path) -> Result<Arc<Mutex<Database>>, DbError>;

/// Checks the database at `path`, which isn't open: its files first, without
/// changing them. If they show no damage that opening could make worse, it's
/// opened with `open`, which tidies what a crash left (the report says what)
/// and upgrades an older format as always, and its games are checked.
pub fn check_path(path: &Path, open: Open<'_>, progress: &dyn Progress) -> Result<CheckReport, DbError> {
    let files = {
        read_meta_or_index(path)?;
        let _lock = lock_dir(path)?;
        check_files(path)?
    };
    if files.stops() {
        let mut report = CheckReport { games: files.games, ..CheckReport::default() };
        report.findings = files.findings.into_iter().map(|(f, _)| f).collect();
        report.sort();
        return Ok(report);
    }
    let mut report = check_database(&*open(path)?, progress)?;
    let mended = files.findings.into_iter().filter(|(_, o)| *o == Opening::Mends).map(|(f, _)| Finding {
        remedy: Remedy::Done("Opening the database for this check tidied it up.".into()),
        ..f
    });
    report.findings.extend(mended);
    report.sort();
    Ok(report)
}

/// Fails unless `path` is a database this app can read, or one whose
/// `db.meta` is lost: a lock file isn't left in any other folder.
fn read_meta_or_index(path: &Path) -> Result<(), DbError> {
    match read_meta(path) {
        Err(DbError::NotADatabase(_)) if path.join(IDX_FILE).exists() => Ok(()),
        other => other.map(|_| ()),
    }
}

/// Repairs the database at `path`, which isn't open: its files as far as it
/// takes to open it with `open`, then as [`repair_database`]. Refused, with
/// nothing changed, when something can't be repaired that keeps it from
/// opening.
pub fn repair_path(path: &Path, open: Open<'_>, progress: &dyn Progress) -> Result<RepairOutcome, DbError> {
    let mut changes = Vec::new();
    {
        read_meta_or_index(path)?;
        let _lock = lock_dir(path)?;
        let files = check_files(path)?;
        if let Some((f, _)) = files.findings.iter().find(|(f, o)| *o == Opening::Stops && blocks(f)) {
            return Err(DbError::Invalid(format!(
                "{}. The database can't be repaired; nothing was changed.",
                f.what
            )));
        }
        for fix in files.fixes {
            match fix.apply() {
                Ok(change) => changes.extend(change),
                Err(e) => return Ok(RepairOutcome { changes, failed: Some(e.to_string()), report: None }),
            }
        }
        for (f, _) in files.findings.iter().filter(|(_, o)| *o == Opening::Mends) {
            changes.push(match f.kind {
                FindingKind::LeftoverFile => Change {
                    what: format!("Deleted {}", count(f.count, "leftover file", "leftover files")),
                    details: f.examples.clone(),
                },
                FindingKind::UnfinishedCompaction => Change::new("Finished the interrupted compaction"),
                _ => Change::new(format!("{}: cut off", f.what)),
            });
        }
    }
    let rest = open(path).and_then(|db| repair_database(&db, progress));
    Ok(match rest {
        Ok(mut outcome) => {
            changes.append(&mut outcome.changes);
            RepairOutcome { changes, ..outcome }
        }
        Err(DbError::Cancelled) if changes.is_empty() => return Err(DbError::Cancelled),
        Err(e) => RepairOutcome { changes, failed: Some(e.to_string()), report: None },
    })
}

// ---- the games of an open database -----------------------------------------

/// What a repair of an open database has to do.
#[derive(Default)]
struct Fixes {
    leftovers: Vec<PathBuf>,
    /// Games whose record changes: unreadable, with unknown names, or with
    /// fields that don't match.
    records: Vec<GameId>,
    ids: Vec<GameId>,
    names: bool,
    origins: bool,
    links: Vec<GameUid>,
    index: Option<IndexFix>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IndexFix {
    Update,
    Rebuild,
}

/// A blob as it was read.
enum Read {
    Bytes(Vec<u8>),
    /// The record points outside the blob file.
    Outside,
    Failed(std::io::Error),
}

fn read_blob(db: &Database, rec: &IndexRecord) -> Read {
    match db.blob_of(rec) {
        Ok(bytes) => Read::Bytes(bytes),
        Err(DbError::Io(e)) => Read::Failed(e),
        Err(_) => Read::Outside,
    }
}

/// What a game must be compared with, read together under one lock.
struct Item {
    id: GameId,
    rec: IndexRecord,
    blob: Read,
    /// Its opening in the position index, if the index has it.
    opening: Option<u16>,
}

/// One game's check.
#[derive(Default)]
struct Verdict {
    unreadable: Option<String>,
    disk: Option<String>,
    unknown_name: bool,
    mismatch: Option<&'static str>,
    /// Its entries in the position index, hashed and summed.
    sum: u64,
    entries: u64,
    opening_differs: bool,
}

/// A 64-bit mix (splitmix64's finalizer), so that sums of hashes of
/// different entries differ.
fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn hash_entry(e: &PosEntry) -> u64 {
    let rest =
        u64::from(e.game) << 32 | u64::from(e.ply) << 16 | u64::from(e.next) << 8 | u64::from(e.result);
    mix(mix(e.key).wrapping_add(rest).wrapping_add(0x9e37_79b9_7f4a_7c15))
}

/// The name ids of `rec`, with their tables.
fn name_ids(rec: &IndexRecord) -> [(NameKind, u32); 5] {
    [
        (NameKind::Player, rec.white),
        (NameKind::Player, rec.black),
        (NameKind::Event, rec.event),
        (NameKind::Site, rec.site),
        (NameKind::Annotator, rec.annotator),
    ]
}

fn has_unknown_name(rec: &IndexRecord, tables: &[usize; 4]) -> bool {
    name_ids(rec).iter().any(|&(kind, id)| id as usize >= tables[kind as usize])
}

fn table_sizes(db: &Database) -> [usize; 4] {
    [NameKind::Player, NameKind::Event, NameKind::Site, NameKind::Annotator].map(|k| db.names(k).len())
}

/// The error's text without the crate's own "database is corrupt".
fn reason(e: DbError) -> String {
    match e {
        DbError::Corrupt(what) => what,
        other => other.to_string(),
    }
}

/// The first field in which a record differs from what its game says.
fn differs(rec: &IndexRecord, right: &IndexRecord) -> Option<&'static str> {
    if rec.result > 3 {
        Some("the result")
    } else if rec.plies != right.plies {
        Some("the number of moves")
    } else if rec.date != right.date {
        Some("the date")
    } else if (rec.round, rec.subround) != (right.round, right.subround) {
        Some("the round")
    } else if rec.eco != right.eco {
        Some("the ECO code")
    } else if rec.flags != right.flags {
        Some("whether it has variations, comments or symbols")
    } else {
        None
    }
}

fn examine(item: &Item, tables: &[usize; 4], max_ply: u16, entries: &mut Vec<PosEntry>) -> Verdict {
    let mut v = Verdict { unknown_name: has_unknown_name(&item.rec, tables), ..Verdict::default() };
    let blob = match &item.blob {
        Read::Bytes(bytes) => bytes,
        Read::Outside => {
            v.unreadable = Some("its moves are outside games.blob".into());
            return v;
        }
        Read::Failed(e) => {
            v.disk = Some(e.to_string());
            return v;
        }
    };
    let game = match decode_game(blob) {
        Ok(game) => game,
        Err(e) => {
            v.unreadable = Some(reason(e));
            return v;
        }
    };
    v.mismatch = differs(&item.rec, &matching_record(&item.rec, &game));
    if let Some(stored) = item.opening {
        entries.clear();
        match game_entries(item.id, &item.rec, blob, Some(max_ply), entries) {
            Ok(opening) => {
                v.opening_differs = opening != stored;
                v.entries = entries.len() as u64;
                v.sum = entries.iter().fold(0u64, |sum, e| sum.wrapping_add(hash_entry(e)));
            }
            // It decoded above, so the index has no less.
            Err(e) => v.unreadable = Some(reason(e)),
        }
    }
    v
}

/// `Game 13: Carlsen, Magnus – Caruana, Fabiano, Sinquefield Cup 2014.??.??`.
fn label(db: &Database, id: GameId, rec: &IndexRecord) -> String {
    let row = db.row_from_record(id, rec);
    let or = |s: String| if s.is_empty() { "?".to_owned() } else { s };
    let mut out = format!("Game {}: {} – {}", u64::from(id) + 1, or(row.white), or(row.black));
    for part in [row.event, row.date] {
        if !part.is_empty() {
            out.push_str(", ");
            out.push_str(&part);
        }
    }
    out
}

/// A count with its first examples.
#[derive(Default)]
struct Tally {
    n: u64,
    examples: Vec<String>,
}

impl Tally {
    fn add(&mut self, example: impl FnOnce() -> String) {
        self.n += 1;
        if self.examples.len() < EXAMPLES {
            self.examples.push(example());
        }
    }

    fn report(
        self,
        to: &mut CheckReport,
        kind: FindingKind,
        severity: Severity,
        text: impl FnOnce(u64) -> (String, Remedy),
    ) {
        if self.n > 0 {
            let (what, remedy) = text(self.n);
            to.findings.push(Finding::new(kind, severity, self.n, what, remedy).with(self.examples));
        }
    }
}

struct Scan<'a> {
    db: &'a Mutex<Database>,
    compactions: u64,
    /// The generation and index segments at the start: while they're the
    /// same, the index can be compared.
    generation: u64,
    segments: Vec<u64>,
}

impl Scan<'_> {
    /// The database, unless a compaction renumbered its games meanwhile.
    fn lock(&self) -> Result<MutexGuard<'_, Database>, DbError> {
        let db = self.db.lock().expect("db lock");
        if db.compactions() != self.compactions {
            return Err(DbError::Invalid(
                "The database was compacted while it was checked. Check it again.".into(),
            ));
        }
        Ok(db)
    }

    fn unchanged(&self, db: &Database) -> bool {
        db.generation() == self.generation && db.positions().generations() == self.segments
    }
}

/// Checks an open database: every game, its names and permanent id, the
/// origins, study links and the position index. See the module docs.
pub fn check_database(db: &Mutex<Database>, progress: &dyn Progress) -> Result<CheckReport, DbError> {
    Ok(scan(db, progress)?.0)
}

fn scan(shared: &Mutex<Database>, progress: &dyn Progress) -> Result<(CheckReport, Fixes), DbError> {
    use FindingKind::*;
    use Severity::*;
    let mut report = CheckReport { complete: true, ..CheckReport::default() };
    let mut fixes = Fixes::default();

    let (scan, dir, total, covered, max_ply, dirty, classified, plan, entries, had_uid_index);
    {
        let db = shared.lock().expect("db lock");
        let index = db.positions();
        dir = db.path().to_path_buf();
        if dir.join(COMPACT_MARKER).exists() {
            let what = "A compaction stopped while it put its new files in place".to_owned();
            let remedy = Remedy::Manual(
                "Close the database everywhere and check it again: opening it finishes that.".into(),
            );
            report.complete = false;
            report.findings.push(Finding::new(UnfinishedCompaction, Error, 1, what, remedy));
            return Ok((report, fixes));
        }
        total = db.count();
        covered = index.covered();
        max_ply = index.max_ply();
        dirty = GameSet::from_ids(index.dirty());
        classified = index.classified();
        plan = index.plan(total);
        entries = index.segments().iter().map(|s| s.len()).sum::<u64>();
        had_uid_index = db.has_uid_index();
        scan = Scan {
            db: shared,
            compactions: db.compactions(),
            generation: db.generation(),
            segments: index.generations(),
        };
        fixes.leftovers = leftovers(&dir, true)?;
        for kind in [NameKind::Player, NameKind::Event, NameKind::Site, NameKind::Annotator] {
            let table = db.names(kind);
            if !table.damaged().is_empty() {
                fixes.names = true;
                let shown = table.damaged().iter().map(|&id| table.get(id));
                report.findings.push(damaged_names(table.damaged().len() as u64, shown));
            }
        }
    }
    report.games = total;
    if !fixes.leftovers.is_empty() {
        report.findings.push(leftover_finding(&fixes.leftovers));
    }
    let steps = u64::from(total) + entries / ENTRIES_PER_GAME;

    // 1. Every game.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
    let (mut unreadable, mut unreadable_deleted, mut disk) =
        (Tally::default(), Tally::default(), Tally::default());
    let (mut unknown, mut mismatch, mut bad_ids) = (Tally::default(), Tally::default(), Tally::default());
    // Games the index isn't compared for: they can't be read, so what it
    // should say isn't known.
    let mut skipped = GameSet::default();
    let (mut sum, mut expected, mut openings_wrong) = (0u64, 0u64, 0u64);
    let mut used_bytes = 0u64;
    let mut blob_bytes = 0;
    let mut next = 0;
    while next < total {
        progress.check_cancelled()?;
        let (items, tables) = {
            let db = scan.lock()?;
            let recs = db.records(next, BATCH.min(total - next))?;
            let mut items = Vec::with_capacity(recs.len());
            let mut bytes = 0;
            for (id, rec) in (next..).zip(recs) {
                let blob = read_blob(&db, &rec);
                if let Read::Bytes(b) = &blob {
                    bytes += b.len();
                }
                let indexed = id < covered && (id as usize) < classified && !dirty.contains(id);
                items.push(Item { id, rec, blob, opening: indexed.then(|| db.positions().opening_of(id)) });
                if bytes >= BATCH_BYTES {
                    break;
                }
            }
            for (item, uid) in items.iter().zip(db.uids(next, items.len() as u32)?) {
                if !uid.is_valid() {
                    fixes.ids.push(item.id);
                    bad_ids.add(|| label(&db, item.id, &item.rec));
                }
            }
            blob_bytes = db.blob_file_len();
            (items, table_sizes(&db))
        };
        let part = items.len().div_ceil(threads).max(1);
        let verdicts: Vec<Verdict> = std::thread::scope(|s| {
            let handles: Vec<_> = items
                .chunks(part)
                .map(|items| {
                    s.spawn(move || {
                        let mut entries = Vec::new();
                        items.iter().map(|i| examine(i, &tables, max_ply, &mut entries)).collect::<Vec<_>>()
                    })
                })
                .collect();
            handles.into_iter().flat_map(|h| h.join().expect("check worker panicked")).collect()
        });
        let mut db = None;
        for (item, v) in items.iter().zip(verdicts) {
            let rec = &item.rec;
            report.deleted += u32::from(rec.is_deleted());
            if let Read::Bytes(b) = &item.blob {
                used_bytes += b.len() as u64;
            }
            sum = sum.wrapping_add(v.sum);
            expected += v.entries;
            openings_wrong += u64::from(v.opening_differs);
            if v.unreadable.is_none() && v.disk.is_none() && !v.unknown_name && v.mismatch.is_none() {
                continue;
            }
            // Only for the labels, and only when there's something to label.
            if db.is_none() {
                db = Some(scan.lock()?);
            }
            let label = || label(db.as_ref().expect("just locked"), item.id, rec);
            let mut fix = false;
            if let Some(why) = v.disk {
                skipped.insert(item.id);
                disk.add(|| format!("{}: {why}", label()));
            }
            if let Some(why) = v.unreadable {
                skipped.insert(item.id);
                let example = || format!("{}: {why}", label());
                if rec.is_deleted() {
                    unreadable_deleted.add(example);
                } else {
                    fix = true;
                    unreadable.add(example);
                }
            }
            if v.unknown_name {
                fix = true;
                unknown.add(label);
            }
            if let Some(field) = v.mismatch {
                fix = true;
                mismatch.add(|| format!("{}: {field}", label()));
            }
            if fix {
                fixes.records.push(item.id);
            }
        }
        next += items.len() as u32;
        progress.report(u64::from(next), steps);
    }
    report.unused_bytes = blob_bytes.saturating_sub(16 + used_bytes);

    // 2. Permanent ids, and the tables keyed by them.
    {
        let db = scan.lock()?;
        for id in db.repeated_uids()? {
            fixes.ids.push(id);
            let rec = db.record(id)?;
            bad_ids.add(|| format!("{}: another game has its id too", label(&db, id, &rec)));
        }
    }
    let mut origins = 0u64;
    let mut start = 0;
    loop {
        progress.check_cancelled()?;
        let mut db = scan.lock()?;
        let n = (db.origins().len().saturating_sub(start)).min(ENTRIES as u32);
        if n == 0 {
            break;
        }
        for (uid, _) in db.origins().range(start, n)? {
            origins += u64::from(db.game_by_uid(uid)?.is_none());
        }
        start += n;
    }
    let mut damaged_links = Tally::default();
    {
        let mut db = scan.lock()?;
        match db.link_uids() {
            Ok(uids) => {
                for uid in uids {
                    let Some(id) = db.game_by_uid(uid)? else {
                        fixes.links.push(uid);
                        continue;
                    };
                    if let Err(e) = db.link(uid) {
                        let rec = db.record(id)?;
                        damaged_links.add(|| format!("{}: {}", label(&db, id, &rec), reason(e)));
                    }
                }
            }
            Err(DbError::UnsupportedVersion(v)) => {
                let what = format!("The study links are of version {v}, which this app doesn't know");
                let remedy =
                    Remedy::Manual("A newer version of the app wrote them; use that to sync.".into());
                report.findings.push(Finding::new(UnknownVersion, Warning, 1, what, remedy));
            }
            Err(e) => {
                let what = format!("The study links can't be read ({})", reason(e));
                let remedy = Remedy::Manual(
                    "The games themselves are fine. Restore games.links from a backup, or close the \
                     database, delete that file and link the games to their study again."
                        .into(),
                );
                report.findings.push(Finding::new(LinksUnreadable, Error, 1, what, remedy));
            }
        }
        for (file, what, why) in db.refused_tables() {
            if let DbError::UnsupportedVersion(v) = why {
                let what = format!("The games' {what} are of version {v}, which this app doesn't know");
                let remedy =
                    Remedy::Manual("A newer version of the app wrote them; use that to see them.".into());
                report.findings.push(Finding::new(UnknownVersion, Warning, 1, what, remedy));
                continue;
            }
            let remedy = format!(
                "The games themselves are fine. Restore {file} from a backup, or close the database, \
                 delete that file and give the games their {what} again."
            );
            let why = match why {
                DbError::Corrupt(why) => why.clone(),
                other => other.to_string(),
            };
            let what = format!("The games' {what} can't be read ({why})");
            report.findings.push(Finding::new(TagsUnreadable, Error, 1, what, Remedy::Manual(remedy)));
        }
        if !had_uid_index {
            db.drop_uid_index();
        }
    }

    // 3. The position index.
    let index_problem = if covered == 0 || (classified as u32) < covered {
        // Not built, or without its openings: it's built whole anyway.
        None
    } else {
        compare_index(&scan, &dirty, &skipped, total, (sum, expected), steps, &mut report, progress)?
    };
    let index_problem = index_problem.or_else(|| {
        (openings_wrong > 0).then(|| format!("{} classified under another opening", games(openings_wrong)))
    });
    if report.index_skipped {
        // Nothing can be said of it.
    } else if let Some(why) = index_problem {
        fixes.index = Some(IndexFix::Rebuild);
        let what = format!("The position index doesn't match the games ({why})");
        let remedy = Remedy::Repair("Build it again from the games.".into());
        report.findings.push(Finding::new(IndexMismatch, Error, 1, what, remedy));
    } else if plan != IndexPlan::UpToDate {
        fixes.index = Some(IndexFix::Update);
        let missing = u64::from(total - covered.min(total));
        let what = if missing > 0 {
            format!("The position index doesn't have {} yet", games(missing))
        } else {
            "The position index is due to be built again".to_owned()
        };
        let remedy =
            Remedy::Repair("Bring it up to date. The app also does that when it opens the database.".into());
        report.findings.push(Finding::new(IndexBehind, Warning, missing, what, remedy));
    }

    unreadable.report(&mut report, UnreadableGame, Error, |n| {
        let what = format!("{} can't be read", games(n));
        let remedy = "Mark them as deleted, so nothing trips over them. Restore in the game list undoes that, \
                      until you compact the database, which removes them for good. A backup may still have them whole.";
        (what, Remedy::Repair(remedy.into()))
    });
    disk.report(&mut report, DiskError, Error, |n| {
        let remedy = "The disk may be failing. Copy the database to another one now, and check the copy.";
        (format!("The disk couldn't read {}", games(n)), Remedy::Manual(remedy.into()))
    });
    unknown.report(&mut report, UnknownName, Error, |n| {
        let what =
            format!("{} with a player, event, site or annotator that isn't in the name lists", games(n));
        let remedy = "Leave those fields empty: else the next new name would show up there.";
        (what, Remedy::Repair(remedy.into()))
    });
    mismatch.report(&mut report, RecordMismatch, Error, |n| {
        let what = format!("{} listed with something else than the game itself says", games(n));
        (what, Remedy::Repair("Correct the list from the games.".into()))
    });
    fixes.ids.sort_unstable();
    fixes.ids.dedup();
    bad_ids.report(&mut report, BadId, Error, |n| {
        let what = format!("{} with a permanent id that is damaged or another game's", games(n));
        (what, Remedy::Repair("Give them new ones. A study link, medals and marks they had are lost.".into()))
    });
    damaged_links.report(&mut report, DamagedLink, Error, |n| {
        let what = format!("{} whose stored study chapter can't be read", games(n));
        (what, Remedy::Manual("The games are fine. Link them to their study again.".into()))
    });
    if origins > 0 {
        fixes.origins = true;
        let what = format!("{} of games that aren't in the database", count(origins, "origin", "origins"));
        let remedy = Remedy::Repair("Drop them; nothing uses them.".into());
        report.findings.push(Finding::new(DanglingOrigin, Warning, origins, what, remedy));
    }
    if !fixes.links.is_empty() {
        let n = fixes.links.len() as u64;
        let what = format!("{} to games that aren't in the database", count(n, "study link", "study links"));
        let remedy = Remedy::Repair("Drop them; nothing uses them.".into());
        report.findings.push(
            Finding::new(DanglingLink, Warning, n, what, remedy)
                .with(fixes.links.iter().take(EXAMPLES).map(|u| u.to_string()).collect()),
        );
    }
    unreadable_deleted.report(&mut report, UnreadableDeletedGame, Warning, |n| {
        let what = format!("{} marked as deleted can't be read", games(n));
        (what, Remedy::Manual("Compact the database to remove them for good.".into()))
    });
    report.sort();
    progress.report(steps, steps);
    Ok((report, fixes))
}

/// Compares the position index with what the games make (`games`: the sum
/// and number of their entries), and checks that it's in order. What's wrong
/// with it, if anything; `report.index_skipped` if it changed meanwhile.
#[allow(clippy::too_many_arguments)]
fn compare_index(
    scan: &Scan<'_>,
    dirty: &GameSet,
    skipped: &GameSet,
    total: GameId,
    games: (u64, u64),
    steps: u64,
    report: &mut CheckReport,
    progress: &dyn Progress,
) -> Result<Option<String>, DbError> {
    let (mut sum, mut n) = (0u64, 0u64);
    let mut seen = 0u64;
    for s in 0..scan.segments.len() {
        let mut at = 0;
        let mut last: Option<PosEntry> = None;
        loop {
            progress.check_cancelled()?;
            let db = scan.lock()?;
            if !scan.unchanged(&db) {
                report.index_skipped = true;
                return Ok(None);
            }
            let index = db.positions();
            let segment = &index.segments()[s];
            if segment.games().end > total {
                return Ok(Some("it lists games past the last one".into()));
            }
            let entries = segment.entries(at, ENTRIES)?;
            if entries.is_empty() {
                break;
            }
            for (i, e) in (at..).zip(&entries) {
                let in_order = last.is_none_or(|l| l < *e);
                if !in_order || !segment.games().contains(&e.game) || !segment.fence_fits(i, e) {
                    return Ok(Some("it isn't in order".into()));
                }
                last = Some(*e);
                if !dirty.contains(e.game) && !skipped.contains(e.game) {
                    sum = sum.wrapping_add(hash_entry(e));
                    n += 1;
                }
            }
            at += entries.len() as u64;
            seen += entries.len() as u64;
            drop(db);
            progress.report((u64::from(total) + seen / ENTRIES_PER_GAME).min(steps), steps);
        }
    }
    // Edited since the last segment was read, or games edited while they
    // were (with an index without any entries).
    if !scan.unchanged(&*scan.lock()?) {
        report.index_skipped = true;
        return Ok(None);
    }
    if scan.lock()?.positions().dirty().iter().any(|&g| g >= total) {
        return Ok(Some("it marks games as edited that don't exist".into()));
    }
    report.positions = n;
    if (sum, n) != games {
        return Ok(Some("its positions aren't those of the games".into()));
    }
    Ok(None)
}

// ---- repairing an open database --------------------------------------------

/// Repairs what [`check_database`] finds repairable, after checking again.
/// It can be cancelled until the first change, and while the position index
/// is built; in between it goes on, so that `changes` always says what was
/// done.
pub fn repair_database(shared: &Mutex<Database>, progress: &dyn Progress) -> Result<RepairOutcome, DbError> {
    let (_, fixes) = scan(shared, progress)?;
    progress.check_cancelled()?;
    let compactions = shared.lock().expect("db lock").compactions();
    let mut changes = Vec::new();
    let failed = match apply(shared, fixes, compactions, &mut changes, progress) {
        Ok(()) => None,
        Err(DbError::Cancelled) => Some("stopped before the position index was built".to_owned()),
        Err(e) => Some(e.to_string()),
    };
    // Checked once more, as proof; stopping that takes nothing back.
    let report = if failed.is_none() { check_database(shared, progress).ok() } else { None };
    Ok(RepairOutcome { changes, failed, report })
}

fn apply(
    shared: &Mutex<Database>,
    fixes: Fixes,
    compactions: u64,
    changes: &mut Vec<Change>,
    progress: &dyn Progress,
) -> Result<(), DbError> {
    let lock = || -> Result<MutexGuard<'_, Database>, DbError> {
        let db = shared.lock().expect("db lock");
        if db.compactions() != compactions {
            return Err(DbError::Invalid("The database was compacted meanwhile. Check it again.".into()));
        }
        Ok(db)
    };
    {
        let mut db = lock()?;
        // Looked for again: under the lock, none can be in use.
        let left: Vec<PathBuf> =
            leftovers(db.path(), true)?.into_iter().filter(|p| fixes.leftovers.contains(p)).collect();
        if !left.is_empty() && !db.path().join(COMPACT_MARKER).exists() {
            for path in &left {
                std::fs::remove_file(path)?;
            }
            changes.push(Change {
                what: format!("Deleted {}", count(left.len() as u64, "leftover file", "leftover files")),
                details: left.iter().map(|p| file_name(p)).collect(),
            });
        }
        if fixes.names {
            let n = db.rewrite_damaged_names()?;
            if n > 0 {
                changes.push(Change::new(format!(
                    "Stored {} as readable text",
                    count(n.into(), "damaged name", "damaged names")
                )));
            }
        }
    }
    repair_records(&lock, &fixes.records, changes)?;
    {
        // Ids first: what then hangs on the damaged ones is dropped below.
        let mut db = lock()?;
        if !fixes.ids.is_empty() {
            db.renew_uids(&fixes.ids)?;
            let mut change =
                Change::new(format!("Gave {} a new permanent id", games(fixes.ids.len() as u64)));
            for &id in fixes.ids.iter().take(DETAILS) {
                change.details.push(label(&db, id, &db.record(id)?));
            }
            changes.push(change);
        }
        if fixes.origins || !fixes.ids.is_empty() {
            let n = db.drop_dangling_origins()?;
            if n > 0 {
                changes.push(Change::new(format!(
                    "Dropped {} of games that aren't here",
                    count(n.into(), "origin", "origins")
                )));
            }
        }
        if !fixes.links.is_empty() || !fixes.ids.is_empty() {
            // One set meanwhile, or whose game came back, stays.
            let mut gone = Vec::new();
            for uid in db.link_uids().unwrap_or_default() {
                if db.game_by_uid(uid)?.is_none() {
                    gone.push(uid);
                }
            }
            let n = if gone.is_empty() { 0 } else { db.remove_links(&gone)? };
            if n > 0 {
                changes.push(Change::new(format!(
                    "Dropped {} to games that aren't here",
                    count(n.into(), "study link", "study links")
                )));
            }
        }
    }
    let built = match fixes.index {
        None => return Ok(()),
        Some(IndexFix::Rebuild) => rebuild_position_index(shared, progress)?,
        Some(IndexFix::Update) => update_position_index(shared, progress)?,
    };
    if built.superseded {
        return Err(DbError::Invalid("The database was compacted meanwhile. Check it again.".into()));
    }
    changes.push(Change::new(match built.plan {
        IndexPlan::UpToDate => return Ok(()),
        IndexPlan::Append(_) => format!("Added {} to the position index", games(built.games.into())),
        IndexPlan::Rebuild => format!("Built the position index again, from {}", games(built.games.into())),
    }));
    Ok(())
}

/// Corrects games' records, from the games as they are now.
fn repair_records<'a>(
    lock: &dyn Fn() -> Result<MutexGuard<'a, Database>, DbError>,
    ids: &[GameId],
    changes: &mut Vec<Change>,
) -> Result<(), DbError> {
    let mut marked = (0u64, Vec::new());
    let mut unnamed = (0u64, Vec::new());
    let mut corrected = (0u64, Vec::new());
    let note = |to: &mut (u64, Vec<String>), label: String| {
        to.0 += 1;
        if to.1.len() < DETAILS {
            to.1.push(label);
        }
    };
    let mut result = Ok(());
    for batch in ids.chunks(REPAIR_BATCH) {
        result = (|| {
            let mut db = lock()?;
            let tables = table_sizes(&db);
            let mut writes = Vec::new();
            let mut notes = Vec::new();
            for &id in batch {
                let rec = db.record(id)?;
                let mut new = rec;
                let mut unread = None;
                match read_blob(&db, &rec) {
                    // Nothing is decided about a game the disk can't read.
                    Read::Failed(_) => continue,
                    Read::Outside => unread = Some("its moves are outside games.blob".to_owned()),
                    Read::Bytes(blob) => match decode_game(&blob) {
                        Ok(game) => new = matching_record(&rec, &game),
                        Err(e) => unread = Some(reason(e)),
                    },
                }
                if unread.is_none() && rec.result > 3 {
                    new.result = 0;
                }
                let fields = new != rec;
                let names = has_unknown_name(&rec, &tables);
                for (kind, id) in [
                    (NameKind::Player, &mut new.white),
                    (NameKind::Player, &mut new.black),
                    (NameKind::Event, &mut new.event),
                    (NameKind::Site, &mut new.site),
                    (NameKind::Annotator, &mut new.annotator),
                ] {
                    if *id as usize >= tables[kind as usize] {
                        *id = 0;
                    }
                }
                let mark = unread.filter(|_| !rec.is_deleted());
                if mark.is_some() {
                    new.flags |= FLAG_DELETED;
                }
                if new != rec {
                    notes.push((label(&db, id, &new), mark, names, fields));
                    writes.push((id, None, new));
                }
            }
            db.rewrite_records(&mut writes)?;
            for (label, mark, names, fields) in notes {
                if let Some(why) = mark {
                    log::warn!("{}: marked as deleted, can't be read: {label}: {why}", db.path().display());
                    note(&mut marked, format!("{label}: {why}"));
                }
                if names {
                    note(&mut unnamed, label.clone());
                }
                if fields {
                    note(&mut corrected, label);
                }
            }
            Ok(())
        })();
        if result.is_err() {
            break;
        }
    }
    // Also after an error: the batches before it were committed.
    for ((n, details), what) in [
        (marked, "marked as deleted (unreadable)"),
        (unnamed, "left without the names that are lost"),
        (corrected, "listed as the game itself says again"),
    ] {
        if n > 0 {
            changes.push(Change { what: format!("{} {what}", games(n)), details });
        }
    }
    result
}
