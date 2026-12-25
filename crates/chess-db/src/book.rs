//! Building a Polyglot opening book (IO-06) from a database's games.
//!
//! The games are replayed rather than read from the position index: a book's
//! keys differ from the index's when an en passant pawn is pinned
//! (`polyglot::key`), the index stops at move 25, and it may be out of date.
//! Memory stays bounded whatever the database: moves are tallied in a
//! buffer, spilled to sorted run files when too many are different, and
//! merged into the book, which needs them in that order anyway.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chess_core::polyglot;
use chess_core::shakmaty::{Color, Position};

use crate::blob::{mainline, move_at};
use crate::bytes::{u16_at, u32_at, u64_at};
use crate::export::temp_path;
use crate::positions::for_each_game;
use crate::record::IndexRecord;
use crate::{Database, DbError, GameId, Progress};

/// Tallies kept in memory (24 bytes each).
const BUFFER: usize = 4 << 20;

/// What a move's weight counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookWeights {
    /// Two for a win of the side that played it, one for a draw or a game
    /// without a result, none for a loss, as Polyglot's own book maker does.
    /// A move that only lost is left out.
    Results,
    /// The games it was played in.
    Games,
}

/// How to build a book.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BookOptions {
    /// Plies of each game that go in.
    pub max_ply: u16,
    /// Games a move must have been played in.
    pub min_games: u32,
    pub weights: BookWeights,
}

/// What a finished book holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BookSummary {
    /// Games read (without the deleted ones).
    pub games: u64,
    pub positions: u64,
    pub moves: u64,
}

/// A move in a position, over the games counted so far. Ordered by
/// position, then move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Tally {
    key: u64,
    mv: u16,
    games: u32,
    weight: u32,
}

impl Tally {
    const SIZE: usize = 18;

    fn same_move(&self, other: &Tally) -> bool {
        (self.key, self.mv) == (other.key, other.mv)
    }

    fn add(&mut self, other: &Tally) {
        self.games += other.games;
        self.weight += other.weight;
    }

    fn write(&self, out: &mut impl Write) -> std::io::Result<()> {
        out.write_all(&self.key.to_le_bytes())?;
        out.write_all(&self.mv.to_le_bytes())?;
        out.write_all(&self.games.to_le_bytes())?;
        out.write_all(&self.weight.to_le_bytes())
    }

    fn read(from: &mut impl Read) -> std::io::Result<Option<Tally>> {
        let mut b = [0; Tally::SIZE];
        match from.read_exact(&mut b) {
            Ok(()) => Ok(Some(Tally {
                key: u64_at(&b, 0),
                mv: u16_at(&b, 8),
                games: u32_at(&b, 10),
                weight: u32_at(&b, 14),
            })),
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// Sorts `tallies` and adds up those of the same move.
fn collapse(tallies: &mut Vec<Tally>) {
    tallies.sort_unstable();
    tallies.dedup_by(|next, kept| {
        let same = next.same_move(kept);
        if same {
            kept.add(next);
        }
        same
    });
}

/// The tallies that didn't fit in memory: sorted files next to the book,
/// deleted when this goes.
struct Runs {
    base: PathBuf,
    paths: Vec<PathBuf>,
}

impl Runs {
    fn spill(&mut self, tallies: &mut Vec<Tally>) -> Result<(), DbError> {
        let mut name = self.base.as_os_str().to_owned();
        name.push(format!(".run{}", self.paths.len()));
        let path = PathBuf::from(name);
        let file = File::create(&path)?;
        self.paths.push(path);
        let mut out = BufWriter::with_capacity(1 << 20, file);
        for t in tallies.iter() {
            t.write(&mut out)?;
        }
        out.flush()?;
        tallies.clear();
        Ok(())
    }

    /// Calls `each` with every move once, in order, its tallies in the runs
    /// and in `rest` (sorted) added up.
    fn merge(
        &self,
        rest: &[Tally],
        mut each: impl FnMut(Tally) -> Result<(), DbError>,
    ) -> Result<(), DbError> {
        let mut rest = rest.iter().copied();
        let mut readers = self
            .paths
            .iter()
            .map(|p| File::open(p).map(|f| BufReader::with_capacity(1 << 18, f)))
            .collect::<Result<Vec<_>, _>>()?;
        // Source `readers.len()` is `rest`.
        let mut next = |source: usize| match readers.get_mut(source) {
            Some(r) => Tally::read(r),
            None => Ok(rest.next()),
        };
        let mut heads = BinaryHeap::new();
        for source in 0..=self.paths.len() {
            heads.extend(next(source)?.map(|t| Reverse((t, source))));
        }
        let mut current: Option<Tally> = None;
        while let Some(Reverse((t, source))) = heads.pop() {
            heads.extend(next(source)?.map(|t| Reverse((t, source))));
            match &mut current {
                Some(c) if c.same_move(&t) => c.add(&t),
                _ => {
                    if let Some(done) = current.replace(t) {
                        each(done)?;
                    }
                }
            }
        }
        current.map_or(Ok(()), each)
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        for p in &self.paths {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The moves of one game's main line, once each however often it repeats a
/// position. `None` for a deleted game.
fn game_tallies(rec: &IndexRecord, blob: &[u8], options: BookOptions) -> Result<Option<Vec<Tally>>, DbError> {
    if rec.is_deleted() {
        return Ok(None);
    }
    let (setup, bytes) = mainline(blob)?;
    let mut pos = setup.unwrap_or_default();
    let mut out: Vec<Tally> = Vec::new();
    for &byte in bytes.iter().take(usize::from(options.max_ply)) {
        let m = move_at(&pos, byte).ok_or_else(|| DbError::Corrupt("bad move".into()))?;
        if let Some(mv) = polyglot::encode_move(m) {
            let weight = match (options.weights, rec.result) {
                (BookWeights::Games, _) => 1,
                (BookWeights::Results, 1) => 2 * u32::from(pos.turn() == Color::White),
                (BookWeights::Results, 2) => 2 * u32::from(pos.turn() == Color::Black),
                (BookWeights::Results, _) => 1,
            };
            let t = Tally { key: polyglot::key(&pos), mv, games: 1, weight };
            if !out.iter().any(|o| o.same_move(&t)) {
                out.push(t);
            }
        }
        pos.play_unchecked(m);
    }
    Ok(Some(out))
}

/// Builds a Polyglot book at `path` from the main lines of `ids` (or of
/// every game when `None`), without the deleted ones. Runs outside the
/// database lock except while reading games. The book replaces `path` only
/// once it's whole.
pub fn build_book(
    db: &Mutex<Database>,
    ids: Option<Vec<GameId>>,
    path: &Path,
    options: BookOptions,
    progress: &dyn Progress,
) -> Result<BookSummary, DbError> {
    build(db, ids, path, options, progress, BUFFER)
}

fn build(
    db: &Mutex<Database>,
    ids: Option<Vec<GameId>>,
    path: &Path,
    options: BookOptions,
    progress: &dyn Progress,
    buffer: usize,
) -> Result<BookSummary, DbError> {
    let (count, compactions) = {
        let db = db.lock().expect("db lock");
        (db.count(), db.compactions())
    };
    let ids = ids.unwrap_or_else(|| (0..count).collect());
    let tmp = temp_path(path);
    let mut runs = Runs { base: tmp.clone(), paths: Vec::new() };
    let mut tallies: Vec<Tally> = Vec::new();
    let mut games = 0;

    let work = |id: GameId, rec: &IndexRecord, blob: &[u8]| {
        game_tallies(rec, blob, options).unwrap_or_else(|e| {
            log::warn!("opening book: skipping game {id}: {e}");
            None
        })
    };
    let read = for_each_game(db, &ids, progress, &work, &mut |batch| {
        for game in batch.into_iter().flatten() {
            games += 1;
            tallies.extend(game);
        }
        if tallies.len() >= buffer {
            collapse(&mut tallies);
            // Mostly different moves: adding them up again and again
            // wouldn't make room.
            if tallies.len() >= buffer / 2 {
                runs.spill(&mut tallies)?;
            }
        }
        Ok(())
    });
    // A compaction gives the games other ids: what was read may be other
    // games, or an id past the end.
    if db.lock().expect("db lock").compactions() != compactions {
        return Err(DbError::Invalid("the database was compacted meanwhile; build the book again".into()));
    }
    read?;
    collapse(&mut tallies);

    let result = write_book(&runs, &tallies, &tmp, options, progress);
    match result {
        Ok((positions, moves)) => {
            std::fs::rename(&tmp, path)?;
            Ok(BookSummary { games, positions, moves })
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Writes the moves played often enough. Returns how many positions and moves.
fn write_book(
    runs: &Runs,
    rest: &[Tally],
    tmp: &Path,
    options: BookOptions,
    progress: &dyn Progress,
) -> Result<(u64, u64), DbError> {
    let mut out = BufWriter::with_capacity(1 << 20, File::create(tmp)?);
    let (mut positions, mut moves, mut seen) = (0u64, 0u64, 0u64);
    let mut key = 0;
    let mut here: Vec<(u16, u64)> = Vec::new();
    let mut finish = |key: u64, here: &mut Vec<(u16, u64)>| -> Result<(), DbError> {
        if !here.is_empty() {
            positions += 1;
            moves += here.len() as u64;
            polyglot::write_position(&mut out, key, here)?;
            here.clear();
        }
        Ok(())
    };
    runs.merge(rest, |t| {
        seen += 1;
        if seen.is_multiple_of(1 << 16) {
            progress.check_cancelled()?;
        }
        if t.key != key {
            finish(key, &mut here)?;
            key = t.key;
        }
        if t.games >= options.min_games && t.weight > 0 {
            here.push((t.mv, u64::from(t.weight)));
        }
        Ok(())
    })?;
    finish(key, &mut here)?;
    if moves == 0 {
        return Err(DbError::Invalid(match options.min_games {
            0 | 1 => "these games have no moves for a book".into(),
            n => format!("no move was played in {n} games or more; build the book with a lower minimum"),
        }));
    }
    out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok((positions, moves))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoProgress;
    use chess_core::notation::uci;
    use chess_core::pgn::read_pgn_str;
    use chess_core::polyglot::Book;
    use chess_core::position::parse_uci;
    use chess_core::shakmaty::Chess;

    const PGN: &str = r#"[Result "1-0"]
1. e4 e5 2. Nf3 Nc6 3. Bb5 Nf6 4. O-O 1-0

[Result "0-1"]
1. e4 c5 2. Nf3 d6 0-1

[Result "1/2-1/2"]
1. Nf3 Nc6 2. e4 e5 1/2-1/2

[Result "*"]
1. d4 d5 *

[Result "0-1"]
1. a3 e5 0-1

[Result "1-0"]
1. Nf3 Nf6 2. Ng1 Ng8 3. Nf3 Nf6 1-0
"#;

    const ALL: BookOptions = BookOptions { max_ply: 100, min_games: 1, weights: BookWeights::Results };

    fn db() -> (tempfile::TempDir, Mutex<Database>) {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Book")).unwrap();
        for g in read_pgn_str(PGN) {
            db.append(&g).unwrap();
        }
        (dir, Mutex::new(db))
    }

    /// The book's moves after `ucis`, as "e2e4:3 d2d4:1".
    fn moves(path: &Path, ucis: &[&str]) -> String {
        let mut pos = Chess::default();
        for u in ucis {
            let m = parse_uci(&pos, u).unwrap();
            pos.play_unchecked(m);
        }
        let found = Book::open(File::open(path).unwrap()).unwrap().moves(&pos).unwrap();
        found.iter().map(|m| format!("{}:{}", uci(m.mv), m.weight)).collect::<Vec<_>>().join(" ")
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("out"))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn weights_count_results_or_games() {
        let (dir, db) = db();
        let path = dir.path().join("out.bin");
        let summary = build_book(&db, None, &path, ALL, &NoProgress).unwrap();
        assert_eq!(summary.games, 6);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), summary.moves * 16);
        // 1.Nf3 drew once and won once (twice in that game, counted once);
        // 1.e4 won and lost; 1.d4 has no result; 1.a3 only lost.
        assert_eq!(moves(&path, &[]), "g1f3:3 e2e4:2 d2d4:1");
        assert_eq!(moves(&path, &["e2e4"]), "c7c5:2");
        // By transposition too, and castling.
        assert_eq!(moves(&path, &["g1f3", "b8c6", "e2e4", "e7e5"]), "f1b5:2");
        let line = ["e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "g8f6"];
        assert_eq!(moves(&path, &line), "e1g1:2");

        let games = BookOptions { weights: BookWeights::Games, ..ALL };
        build_book(&db, None, &path, games, &NoProgress).unwrap();
        // Equal weights: by the packed move.
        assert_eq!(moves(&path, &[]), "g1f3:2 e2e4:2 a2a3:1 d2d4:1");
        assert_eq!(moves(&path, &["e2e4"]), "c7c5:1 e7e5:1");
        assert_eq!(files(dir.path()), ["out.bin"]);
    }

    #[test]
    fn depth_minimum_and_games_limit_the_book() {
        let (dir, db) = db();
        let path = dir.path().join("out.bin");
        build_book(&db, None, &path, BookOptions { max_ply: 1, min_games: 2, ..ALL }, &NoProgress).unwrap();
        assert_eq!(moves(&path, &[]), "g1f3:3 e2e4:2");
        assert_eq!(moves(&path, &["e2e4"]), "");
        // Only the games asked for, and never deleted ones.
        db.lock().unwrap().set_deleted(0, true).unwrap();
        let summary = build_book(&db, Some(vec![0, 1, 3]), &path, ALL, &NoProgress).unwrap();
        assert_eq!(summary.games, 2);
        assert_eq!(moves(&path, &[]), "d2d4:1");
        assert_eq!(moves(&path, &["e2e4"]), "c7c5:2");
    }

    #[test]
    fn spilled_runs_make_the_same_book() {
        let (dir, db) = db();
        // Enough games for several batches, so for several runs.
        {
            let mut db = db.lock().unwrap();
            let games = read_pgn_str(PGN);
            for i in 0..12_000 {
                db.append(&games[i % games.len()]).unwrap();
            }
        }
        let (whole, spilled) = (dir.path().join("out.bin"), dir.path().join("out2.bin"));
        let a = build_book(&db, None, &whole, ALL, &NoProgress).unwrap();
        let b = build(&db, None, &spilled, ALL, &NoProgress, 8).unwrap();
        assert_eq!(a, b);
        assert_eq!(std::fs::read(&whole).unwrap(), std::fs::read(&spilled).unwrap());
        assert_eq!(files(dir.path()), ["out.bin", "out2.bin"]);
    }

    /// Cancels, or compacts the database, once the games are read.
    struct Midway<'a>(&'a Mutex<Database>, bool, std::sync::atomic::AtomicBool);

    impl Progress for Midway<'_> {
        fn report(&self, _done: u64, _total: u64) {
            if self.1 {
                let mut db = self.0.lock().unwrap();
                db.set_deleted(0, true).unwrap();
                db.compact(&NoProgress).unwrap();
            } else {
                self.2.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        fn is_cancelled(&self) -> bool {
            self.2.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    #[test]
    fn a_book_that_fails_leaves_the_old_one() {
        let (dir, db) = db();
        let path = dir.path().join("out.bin");
        std::fs::write(&path, b"old").unwrap();
        let err = build_book(&db, None, &path, BookOptions { min_games: 9, ..ALL }, &NoProgress).unwrap_err();
        assert!(err.to_string().contains("9 games or more"), "{err}");
        {
            let mut db = db.lock().unwrap();
            let game = read_pgn_str(PGN).remove(0);
            for _ in 0..5000 {
                db.append(&game).unwrap();
            }
        }
        let cancel = Midway(&db, false, Default::default());
        assert!(matches!(build(&db, None, &path, ALL, &cancel, 8), Err(DbError::Cancelled)));
        let compact = Midway(&db, true, Default::default());
        let err = build_book(&db, None, &path, ALL, &compact).unwrap_err();
        assert!(err.to_string().contains("compacted"), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert_eq!(files(dir.path()), ["out.bin"]);
    }
}
