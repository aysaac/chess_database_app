//! Copying games from one database to another (DB-06), as dragging games
//! onto a database does (QOL-04).
//!
//! Games are copied as stored: the blob bytes are reused and only the names
//! are looked up again in the target's name tables, so nothing is decoded
//! and a copy is exactly the original. A copy gets its own permanent id in
//! the target, which records the original's as its origin
//! ([`Database::origin`]), and the original's medals (GAME-11).

use std::sync::Mutex;

use crate::{Database, DbError, GameId, Progress};

/// Games per commit to the target, and per read lock on the source.
const CHUNK: usize = 2_000;

/// What [`copy_games`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopySummary {
    /// Source ids of the games copied, in the order asked for. A move marks
    /// these as deleted.
    pub copied: Vec<GameId>,
    /// Games skipped because they're marked as deleted.
    pub skipped_deleted: u64,
    /// Cancelled part way: the games copied so far stay in the target.
    pub cancelled: bool,
}

/// Appends games `ids` of `source` to `target`, in that order, in crash-safe
/// batches. Games marked as deleted are skipped; the copies are never marked
/// deleted. Each database is locked only while a batch is read from it or
/// written to it, and never both at once.
pub fn copy_games(
    source: &Mutex<Database>,
    ids: &[GameId],
    target: &Mutex<Database>,
    progress: &dyn Progress,
) -> Result<CopySummary, DbError> {
    copy(source, ids, target, true, progress)
}

/// [`copy_games`] into a copy of a server's database (NET-03), where an
/// origin is the game's id on the server: these games have none, being new
/// there.
pub fn copy_games_as_new(
    source: &Mutex<Database>,
    ids: &[GameId],
    target: &Mutex<Database>,
    progress: &dyn Progress,
) -> Result<CopySummary, DbError> {
    copy(source, ids, target, false, progress)
}

/// What [`copy_games_once`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OnceSummary {
    pub copy: CopySummary,
    /// Games left out because `target` already holds an identical copy of
    /// them (by origin), or because they were asked for twice.
    pub already_there: u64,
    /// Source ids of games `target` held a copy of that differed (the
    /// original was changed since): `target`'s copy was replaced.
    pub updated: Vec<GameId>,
}

/// [`copy_games`] for a collecting database (DB-14's clip): a game that
/// `target` already holds a live copy of, which names the game's permanent
/// id as its origin, isn't copied again, nor is one asked for twice. If the
/// original has changed since, the copy in `target` is replaced by its
/// current game (its medals stay). A copy marked as deleted in `target`
/// doesn't count, so the game can be added again. The caller must keep other
/// writers to `target` out meanwhile.
pub fn copy_games_once(
    source: &Mutex<Database>,
    ids: &[GameId],
    target: &Mutex<Database>,
    progress: &dyn Progress,
) -> Result<OnceSummary, DbError> {
    if std::ptr::eq(source, target) {
        return Err(DbError::Invalid("the games are already in this database".into()));
    }
    let present = target.lock().expect("db lock").live_games_by_origin()?;
    let mut seen = std::collections::HashSet::new();
    let mut fresh = Vec::with_capacity(ids.len());
    let mut changed = Vec::new();
    {
        let db = source.lock().expect("db lock");
        for &id in ids {
            // A game marked as deleted is left to `copy`, which counts it.
            if db.record(id)?.is_deleted() {
                fresh.push(id);
                continue;
            }
            let uid = db.uid(id)?;
            if !seen.insert(uid) {
                continue;
            }
            match present.get(&uid) {
                None => fresh.push(id),
                Some(&there) => {
                    if db.read_game(id)? != target.lock().expect("db lock").read_game(there)? {
                        changed.push((id, there, db.read_game(id)?));
                    }
                }
            }
        }
    }
    let mut updated = Vec::new();
    {
        let mut t = target.lock().expect("db lock");
        for (id, there, game) in changed {
            t.replace(there, &game)?;
            updated.push(id);
        }
    }
    let already_there = (ids.len() - fresh.len() - updated.len()) as u64;
    let copy = copy(source, &fresh, target, true, progress)?;
    Ok(OnceSummary { copy, already_there, updated })
}

fn copy(
    source: &Mutex<Database>,
    ids: &[GameId],
    target: &Mutex<Database>,
    name_origin: bool,
    progress: &dyn Progress,
) -> Result<CopySummary, DbError> {
    if std::ptr::eq(source, target) {
        return Err(DbError::Invalid("the games are already in this database".into()));
    }
    let mut summary = CopySummary::default();
    let total = ids.len() as u64;
    let mut done = 0u64;
    for chunk in ids.chunks(CHUNK) {
        if progress.is_cancelled() {
            summary.cancelled = true;
            break;
        }
        let mut batch = Vec::with_capacity(chunk.len());
        let mut batch_ids = Vec::with_capacity(chunk.len());
        {
            let db = source.lock().expect("db lock");
            for &id in chunk {
                let rec = db.record(id)?;
                if rec.is_deleted() {
                    summary.skipped_deleted += 1;
                } else {
                    let game = db.prepared_from(&rec)?;
                    let game = if name_origin { game.with_origin(db.uid(id)?) } else { game };
                    batch.push(game.with_medals(db.medals(id)?));
                    batch_ids.push(id);
                }
            }
        }
        target.lock().expect("db lock").append_prepared(&batch)?;
        summary.copied.extend(batch_ids);
        done += chunk.len() as u64;
        progress.report(done, total);
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use chess_core::pgn::read_pgn_str;

    use super::*;
    use crate::NoProgress;

    fn fixture_db(dir: &std::path::Path, name: &str) -> Mutex<Database> {
        let mut db = Database::create(&dir.join(name)).unwrap();
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/pgn");
        for file in ["variations.pgn", "setup.pgn", "lichess.pgn"] {
            for g in read_pgn_str(&std::fs::read_to_string(root.join(file)).unwrap()) {
                db.append(&g).unwrap();
            }
        }
        Mutex::new(db)
    }

    #[test]
    fn copies_games_exactly_and_skips_deleted_ones() {
        let dir = tempfile::tempdir().unwrap();
        let source = fixture_db(dir.path(), "Source");
        let target = Mutex::new(Database::create(&dir.path().join("Target")).unwrap());
        target.lock().unwrap().append(&read_pgn_str("[White \"Zed\"]\n\n1. e4 *\n")[0]).unwrap();
        let n = source.lock().unwrap().count();
        assert!(n >= 5);
        source.lock().unwrap().set_deleted(1, true).unwrap();

        let ids = [4, 1, 0, 2];
        let summary = copy_games(&source, &ids, &target, &NoProgress).unwrap();
        assert_eq!(summary, CopySummary { copied: vec![4, 0, 2], skipped_deleted: 1, cancelled: false });

        let (src, mut dst) = (source.lock().unwrap(), target.lock().unwrap());
        assert_eq!(dst.count(), 4, "appended after the target's own game");
        assert_eq!(dst.origin(0).unwrap(), None);
        for (copy, &id) in (1..).zip(&summary.copied) {
            assert_eq!(dst.read_game(copy).unwrap(), src.read_game(id).unwrap(), "game {id}");
            assert_eq!(dst.read_blob(copy).unwrap(), src.read_blob(id).unwrap(), "same bytes");
            assert_ne!(dst.uid(copy).unwrap(), src.uid(id).unwrap(), "a new permanent id");
            assert_eq!(dst.origin(copy).unwrap(), Some(src.uid(id).unwrap()), "naming the original's");
            let (a, b) = (dst.row(copy).unwrap(), src.row(id).unwrap());
            assert_eq!(
                (a.white, a.date, a.round, a.eco, a.plies),
                (b.white, b.date, b.round, b.eco, b.plies)
            );
            assert!(!a.deleted);
        }
        assert_eq!(src.count(), n, "the source is unchanged");
    }

    #[test]
    fn a_game_is_not_added_twice() {
        let dir = tempfile::tempdir().unwrap();
        let source = fixture_db(dir.path(), "Source");
        let target = Mutex::new(Database::create(&dir.path().join("Clip")).unwrap());
        let once = |ids: &[GameId]| copy_games_once(&source, ids, &target, &NoProgress).unwrap();

        let first = once(&[0, 1, 1, 2]);
        assert_eq!((first.copy.copied, first.already_there), (vec![0, 1, 2], 1), "asked for twice");
        let again = once(&[2, 3, 0]);
        assert_eq!((again.copy.copied, again.already_there), (vec![3], 2), "0 and 2 are there");
        assert!(again.updated.is_empty());
        assert_eq!(target.lock().unwrap().count(), 4);

        // Taking a copy out (marked as deleted) lets the game come back.
        target.lock().unwrap().set_deleted(0, true).unwrap();
        let back = once(&[0]);
        assert_eq!((back.copy.copied, back.already_there), (vec![0], 0));
        assert_eq!(target.lock().unwrap().count(), 5);

        // A game changed in the source since replaces the clip's copy.
        let mut g = source.lock().unwrap().read_game(2).unwrap();
        g.headers.white = "Changed".into();
        source.lock().unwrap().replace(2, &g).unwrap();
        let upd = once(&[2]);
        assert_eq!((upd.updated, upd.already_there, upd.copy.copied.len()), (vec![2], 0, 0));
        assert_eq!(target.lock().unwrap().read_game(2).unwrap().headers.white, "Changed");
        assert_eq!(target.lock().unwrap().count(), 5, "replaced, not added");

        // A game marked as deleted in the source is counted as such.
        source.lock().unwrap().set_deleted(4, true).unwrap();
        let gone = once(&[4]);
        assert_eq!((gone.copy.skipped_deleted, gone.already_there), (1, 0));
        assert!(copy_games_once(&target, &[0], &target, &NoProgress).is_err());
    }

    #[test]
    fn a_database_is_not_copied_into_itself() {
        let dir = tempfile::tempdir().unwrap();
        let db = fixture_db(dir.path(), "Same");
        assert!(matches!(copy_games(&db, &[0], &db, &NoProgress), Err(DbError::Invalid(_))));
        assert!(matches!(
            copy_games(
                &db,
                &[99],
                &Mutex::new(Database::create(&dir.path().join("B")).unwrap()),
                &NoProgress
            ),
            Err(DbError::NotFound(99))
        ));
    }

    /// Cancels after the first report.
    struct CancelAfterFirst(Cell<bool>);

    impl Progress for CancelAfterFirst {
        fn report(&self, _done: u64, _total: u64) {
            self.0.set(true);
        }
        fn is_cancelled(&self) -> bool {
            self.0.get()
        }
    }

    #[test]
    fn cancelling_keeps_the_batches_copied_so_far() {
        let dir = tempfile::tempdir().unwrap();
        let source = fixture_db(dir.path(), "Source");
        let target = Mutex::new(Database::create(&dir.path().join("Target")).unwrap());
        let ids: Vec<GameId> = (0..CHUNK as u32 + 5).map(|i| i % 3).collect();
        let summary = copy_games(&source, &ids, &target, &CancelAfterFirst(Cell::new(false))).unwrap();
        assert!(summary.cancelled);
        assert_eq!(summary.copied.len(), CHUNK);
        assert_eq!(target.lock().unwrap().count(), CHUNK as u32);
    }
}
