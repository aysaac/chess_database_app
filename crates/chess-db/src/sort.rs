//! Sorted views of the game list. A sort builds a permutation of game ids
//! once (in a background job); pages are then served from it. Games added
//! after the sort was built are listed after the sorted ones, in id order,
//! until the next sort. Likewise a list sorted by marks (DB-11) keeps its
//! order when marks change, until the next sort.

use std::cmp::Reverse;
use std::sync::{Arc, Mutex};

use crate::database::NameKind;
use crate::marks::Marks;
use crate::record::IndexRecord;
use crate::{Database, DbError, GameId, GameSet, Progress};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortKey {
    Id,
    White,
    Black,
    WhiteElo,
    BlackElo,
    Date,
    Event,
    Site,
    Round,
    Result,
    Eco,
    Plies,
    /// The user's marks (DB-11): colours in their order, then flags.
    Marks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SortSpec {
    pub key: SortKey,
    pub descending: bool,
}

impl SortSpec {
    pub const NATURAL: SortSpec = SortSpec { key: SortKey::Id, descending: false };

    pub fn new(key: SortKey, descending: bool) -> SortSpec {
        SortSpec { key, descending }
    }

    /// Sorting by id needs no precomputed permutation.
    pub fn is_natural_order(&self) -> bool {
        self.key == SortKey::Id
    }
}

/// `(unknown, value)`: unknown values sort last in both directions.
/// `marks` are the game's, needed only to sort by them.
pub(crate) fn sort_value(key: SortKey, r: &IndexRecord, marks: Marks, ranks: &[u32]) -> (bool, u64) {
    let rank = |id: u32| u64::from(ranks.get(id as usize).copied().unwrap_or(u32::MAX));
    match key {
        SortKey::Id => (false, 0),
        SortKey::White => (r.white == 0, rank(r.white)),
        SortKey::Black => (r.black == 0, rank(r.black)),
        SortKey::Event => (r.event == 0, rank(r.event)),
        SortKey::Site => (r.site == 0, rank(r.site)),
        SortKey::WhiteElo => (r.white_elo == 0, u64::from(r.white_elo)),
        SortKey::BlackElo => (r.black_elo == 0, u64::from(r.black_elo)),
        SortKey::Date => (r.date == 0, u64::from(r.date)),
        SortKey::Round => (r.round == 0, (u64::from(r.round) << 16) | u64::from(r.subround)),
        SortKey::Result => (r.result == 0, u64::from(r.result)),
        SortKey::Eco => (r.eco == 0, u64::from(r.eco)),
        SortKey::Plies => (false, u64::from(r.plies)),
        SortKey::Marks => marks.sort_value(),
    }
}

/// The name table a key sorts by, if any.
pub(crate) fn name_kind(key: SortKey) -> Option<NameKind> {
    match key {
        SortKey::White | SortKey::Black => Some(NameKind::Player),
        SortKey::Event => Some(NameKind::Event),
        SortKey::Site => Some(NameKind::Site),
        _ => None,
    }
}

/// Builds (or returns the cached) permutation for `spec`. The database lock
/// is only held while reading records, not while sorting.
pub fn build_sort(
    db: &Mutex<Database>,
    spec: SortSpec,
    progress: &dyn Progress,
) -> Result<Arc<Vec<GameId>>, DbError> {
    sort_games(db, spec, false, progress)
}

/// The permutation for `spec` covering every game: like [`build_sort`],
/// but a cached one that games were appended to since (they're listed
/// after it in id order, not sorted in) is built again. Searching several
/// databases at once (SRCH-13) needs every list in true sort order.
pub fn ensure_sort(
    db: &Mutex<Database>,
    spec: SortSpec,
    progress: &dyn Progress,
) -> Result<Arc<Vec<GameId>>, DbError> {
    sort_games(db, spec, true, progress)
}

fn sort_games(
    db: &Mutex<Database>,
    spec: SortSpec,
    complete: bool,
    progress: &dyn Progress,
) -> Result<Arc<Vec<GameId>>, DbError> {
    const CHUNK: u32 = 64 * 1024;
    let (count, ranks, epoch, compactions, marks_version) = {
        let db = db.lock().expect("db lock");
        if let Some(perm) = db.cached_sort(spec)
            && db.sort_is_current(spec)
            && (!complete || perm.len() == db.count() as usize)
        {
            return Ok(perm);
        }
        let ranks = name_kind(spec.key).map(|k| db.names(k).ranks()).unwrap_or_default();
        (db.count(), ranks, db.sort_epoch(), db.compactions(), db.marks_version())
    };

    let mut keyed: Vec<((bool, u64), GameId)> = Vec::with_capacity(count as usize);
    let mut start = 0;
    while start < count {
        progress.check_cancelled()?;
        let (records, marks) = {
            let db = db.lock().expect("db lock");
            let records = db.records(start, CHUNK)?;
            let marks = match spec.key {
                SortKey::Marks => db.marks_of(start, records.len() as u32)?,
                _ => Vec::new(),
            };
            (records, marks)
        };
        for (i, (r, id)) in records.iter().zip(start..).enumerate() {
            let marks = marks.get(i).copied().unwrap_or_default();
            keyed.push((sort_value(spec.key, r, marks, &ranks), id));
        }
        start += CHUNK;
        progress.report(u64::from(start.min(count)), u64::from(count) * 2);
    }
    if spec.descending {
        keyed.sort_unstable_by_key(|&((unknown, v), id)| (unknown, Reverse(v), id));
    } else {
        keyed.sort_unstable_by_key(|&((unknown, v), id)| (unknown, v, id));
    }
    progress.report(u64::from(count) * 2, u64::from(count) * 2);
    let perm = Arc::new(keyed.into_iter().map(|(_, id)| id).collect::<Vec<_>>());

    let mut db = db.lock().expect("db lock");
    // Header edits meanwhile don't touch an order by marks, as they don't one
    // that's built. Thrown away, it would leave the older one in place, with
    // nobody the wiser.
    let holds = match spec.key {
        SortKey::Marks => db.compactions() == compactions,
        _ => db.sort_epoch() == epoch,
    };
    if holds {
        db.store_sort(spec, perm.clone(), marks_version);
    }
    Ok(perm)
}

/// Ids for rows `offset..offset+limit` of the list in `spec` order.
/// Returns [`DbError::NotSorted`] if the permutation hasn't been built.
pub fn page_ids(db: &Database, spec: SortSpec, offset: u32, limit: u32) -> Result<Vec<GameId>, DbError> {
    let count = db.count();
    let end = offset.saturating_add(limit).min(count);
    if offset >= end {
        return Ok(Vec::new());
    }
    if spec.is_natural_order() {
        return Ok(if spec.descending {
            (offset..end).map(|i| count - 1 - i).collect()
        } else {
            (offset..end).collect()
        });
    }
    let perm = db.cached_sort(spec).ok_or(DbError::NotSorted)?;
    let sorted = perm.len() as u32;
    Ok((offset..end).map(|i| if i < sorted { perm[i as usize] } else { i }).collect())
}

/// Which game is on which row of the list in `spec` order, as one number:
/// while it's the same, a row number still means the same game (games added
/// after the others change nothing for the rows before them). A window that
/// refers to games by their rows sends the one its rows came with, because
/// another window can sort, or compact, the same database meanwhile. An order
/// built again that comes out the same has the same one. Fails with
/// [`DbError::NotSorted`] like [`page_ids`].
pub fn order_id(db: &Database, spec: SortSpec) -> Result<u64, DbError> {
    if !spec.is_natural_order() {
        return db.cached_sort_id(spec).ok_or(DbError::NotSorted);
    }
    // Backwards, a game added moves every row.
    let last = if spec.descending { db.count() } else { 0 };
    Ok(list_id(db.compactions(), &[GameId::from(spec.descending), last]))
}

/// [`order_id`] for a list of `ids` that isn't the whole database.
/// `compactions` is the database's: each renumbers the games.
pub fn list_id(compactions: u64, ids: &[GameId]) -> u64 {
    // FxHash's steps, then a mix of the high bits into the low ones. Fast
    // enough for ten million ids, and nobody gains from a collision.
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let step = |h: u64, v: u64| (h.rotate_left(5) ^ v).wrapping_mul(K);
    let h =
        ids.iter().fold(step(step(0, compactions), ids.len() as u64), |h, &id| step(h, u64::from(id) + 1));
    (h ^ (h >> 32)).wrapping_mul(K) ^ (h >> 29)
}

/// `ids` (ascending, e.g. a search result) in `spec` order. Needs the
/// permutation for `spec` (else [`DbError::NotSorted`]); ids added after it
/// was built follow in id order. A caller that just built the permutation
/// passes it to [`subset_in`] instead (it may not have been kept).
pub fn sorted_subset(db: &Database, spec: SortSpec, ids: &[GameId]) -> Result<Vec<GameId>, DbError> {
    if spec.is_natural_order() {
        return Ok(if spec.descending { ids.iter().rev().copied().collect() } else { ids.to_vec() });
    }
    let perm = db.cached_sort(spec).ok_or(DbError::NotSorted)?;
    Ok(subset_in(&perm, ids))
}

/// `ids` (ascending, e.g. a search result) in the order of `perm`, a sort
/// permutation ([`build_sort`], [`ensure_sort`]); ids it doesn't cover
/// (games added after it was built) follow in id order. With a
/// permutation from [`ensure_sort`] made after `ids` were found, that's
/// none of them: the result is in true sort order.
pub fn subset_in(perm: &[GameId], ids: &[GameId]) -> Vec<GameId> {
    let set = GameSet::from_ids(ids);
    let sorted = perm.len() as GameId;
    let mut out: Vec<GameId> = perm.iter().copied().filter(|&id| set.contains(id)).collect();
    out.extend(ids.iter().copied().filter(|&id| id >= sorted));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoProgress;
    use chess_core::pgn::read_pgn_str;

    fn db_with(pgn: &str) -> (tempfile::TempDir, Mutex<Database>) {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Sort")).unwrap();
        for g in read_pgn_str(pgn) {
            db.append(&g).unwrap();
        }
        (dir, Mutex::new(db))
    }

    const PGN: &str = r#"[White "carol"][WhiteElo "2100"][Date "2020.01.01"]
1. e4 *

[White "Alice"][Date "2021.??.??"]
1. d4 d5 *

[White "bob"][WhiteElo "1900"]
1. c4 *

[White "?"][WhiteElo "2500"][Date "2019.06.01"]
1. Nf3 *
"#;

    fn sorted(db: &Mutex<Database>, key: SortKey, desc: bool) -> Vec<GameId> {
        let spec = SortSpec::new(key, desc);
        build_sort(db, spec, &NoProgress).unwrap();
        page_ids(&db.lock().unwrap(), spec, 0, 100).unwrap()
    }

    #[test]
    fn sorts_with_unknown_last() {
        let (_dir, db) = db_with(PGN);
        assert_eq!(sorted(&db, SortKey::White, false), [1, 2, 0, 3]);
        assert_eq!(sorted(&db, SortKey::White, true), [0, 2, 1, 3]);
        assert_eq!(sorted(&db, SortKey::WhiteElo, true), [3, 0, 2, 1]);
        assert_eq!(sorted(&db, SortKey::WhiteElo, false), [2, 0, 3, 1]);
        assert_eq!(sorted(&db, SortKey::Date, false), [3, 0, 1, 2]);
        assert_eq!(sorted(&db, SortKey::Plies, true), [1, 0, 2, 3]);
    }

    #[test]
    fn natural_order_and_paging() {
        let (_dir, db) = db_with(PGN);
        let db = db.lock().unwrap();
        assert_eq!(page_ids(&db, SortSpec::NATURAL, 1, 2).unwrap(), [1, 2]);
        assert_eq!(page_ids(&db, SortSpec::new(SortKey::Id, true), 0, 10).unwrap(), [3, 2, 1, 0]);
        assert_eq!(page_ids(&db, SortSpec::NATURAL, 10, 5).unwrap(), Vec::<GameId>::new());
        assert!(matches!(page_ids(&db, SortSpec::new(SortKey::Eco, false), 0, 1), Err(DbError::NotSorted)));
    }

    #[test]
    fn subsets_follow_the_sort() {
        let (_dir, db) = db_with(PGN);
        let spec = SortSpec::new(SortKey::White, false);
        assert!(matches!(sorted_subset(&db.lock().unwrap(), spec, &[0, 1]), Err(DbError::NotSorted)));
        build_sort(&db, spec, &NoProgress).unwrap();
        let db = db.lock().unwrap();
        assert_eq!(sorted_subset(&db, spec, &[0, 1, 3]).unwrap(), [1, 0, 3]);
        assert_eq!(sorted_subset(&db, SortSpec::new(SortKey::Id, true), &[0, 1, 3]).unwrap(), [3, 1, 0]);
        // With the permutation in hand, nothing is looked up; ids past it follow.
        assert_eq!(subset_in(&[1, 2, 0], &[0, 1, 5, 7]), [1, 0, 5, 7]);
    }

    #[test]
    fn appended_games_follow_sorted_ones_until_resort() {
        let (_dir, db) = db_with(PGN);
        let spec = SortSpec::new(SortKey::White, false);
        build_sort(&db, spec, &NoProgress).unwrap();
        let extra = read_pgn_str("[White \"Aaron\"]\n1. e4 *").remove(0);
        db.lock().unwrap().append(&extra).unwrap();
        assert_eq!(page_ids(&db.lock().unwrap(), spec, 0, 10).unwrap(), [1, 2, 0, 3, 4]);
        assert_eq!(build_sort(&db, spec, &NoProgress).unwrap().len(), 4, "build_sort keeps the old one");
        assert_eq!(*ensure_sort(&db, spec, &NoProgress).unwrap(), [4, 1, 2, 0, 3], "sorted in");
        assert_eq!(page_ids(&db.lock().unwrap(), spec, 0, 10).unwrap(), [4, 1, 2, 0, 3]);

        // Replacing a game invalidates cached sorts.
        let mut g = db.lock().unwrap().read_game(0).unwrap();
        g.headers.white = "Zed".into();
        db.lock().unwrap().replace(0, &g).unwrap();
        assert!(matches!(page_ids(&db.lock().unwrap(), spec, 0, 1), Err(DbError::NotSorted)));
        assert_eq!(sorted(&db, SortKey::White, false), [4, 1, 2, 0, 3]);
    }

    /// By marks (DB-11): the order stays when they change, until it's asked
    /// for again.
    #[test]
    fn marks_sort_until_the_next_sort() {
        use crate::{Mark, Marks};
        let (_dir, db) = db_with(PGN);
        let mark = |ids: &[GameId], mark: Mark| {
            db.lock().unwrap().change_marks(ids, mark.into(), Marks::NONE).unwrap();
        };
        let spec = SortSpec::new(SortKey::Marks, false);
        let page = || page_ids(&db.lock().unwrap(), spec, 0, 100).unwrap();
        mark(&[1, 3], Mark::Blue);
        mark(&[3], Mark::Favourite);
        mark(&[2], Mark::Red);
        assert_eq!(sorted(&db, SortKey::Marks, false), [2, 3, 1, 0]);
        assert_eq!(sorted(&db, SortKey::Marks, true), [1, 3, 2, 0], "unmarked last either way");

        let epoch = db.lock().unwrap().sort_epoch();
        mark(&[0], Mark::Red);
        assert_eq!(page(), [2, 3, 1, 0], "no row moves");
        {
            let db = db.lock().unwrap();
            assert!(db.has_sort(spec) && !db.sort_is_current(spec));
            assert!(db.sort_is_current(SortSpec::new(SortKey::White, false)));
            assert_eq!(db.sort_epoch(), epoch);
        }
        assert_eq!(*build_sort(&db, spec, &NoProgress).unwrap(), [0, 2, 3, 1]);
        assert_eq!(page(), [0, 2, 3, 1]);
        assert!(db.lock().unwrap().sort_epoch() > epoch, "what was made from the old order goes");
        assert!(db.lock().unwrap().sort_is_current(spec));

        // Changed while it was being sorted: shown, but not current.
        struct MarkMeanwhile<'a>(&'a Mutex<Database>);
        impl Progress for MarkMeanwhile<'_> {
            fn report(&self, _done: u64, _total: u64) {
                self.0.lock().unwrap().change_marks(&[1], Mark::Red.into(), Marks::NONE).unwrap();
            }
            fn is_cancelled(&self) -> bool {
                false
            }
        }
        mark(&[1], Mark::Green);
        assert_eq!(*build_sort(&db, spec, &MarkMeanwhile(&db)).unwrap(), [0, 2, 1, 3]);
        assert!(!db.lock().unwrap().sort_is_current(spec));
        assert_eq!(sorted(&db, SortKey::Marks, false), [0, 1, 2, 3]);

        // Two builds at once: the one with older marks doesn't replace the
        // other, whichever ends last.
        struct SortMeanwhile<'a>(&'a Mutex<Database>, SortSpec);
        impl Progress for SortMeanwhile<'_> {
            fn report(&self, done: u64, total: u64) {
                if done == total {
                    self.0.lock().unwrap().change_marks(&[3], Mark::Red.into(), Marks::NONE).unwrap();
                    build_sort(self.0, self.1, &NoProgress).unwrap();
                }
            }
            fn is_cancelled(&self) -> bool {
                false
            }
        }
        let down = SortSpec::new(SortKey::Marks, true);
        build_sort(&db, down, &SortMeanwhile(&db, down)).unwrap();
        let db = db.lock().unwrap();
        assert!(db.sort_is_current(down));
        assert_eq!(page_ids(&db, down, 0, 100).unwrap(), [0, 1, 2, 3]);
    }

    /// DB-11: marks aren't in the headers, so edits of those leave the order
    /// by marks as it is, out of date or not; a compaction doesn't.
    #[test]
    fn header_edits_keep_the_order_by_marks() {
        use crate::{Mark, Marks};
        let (_dir, db) = db_with(PGN);
        let spec = SortSpec::new(SortKey::Marks, false);
        let white = SortSpec::new(SortKey::White, false);
        let mark = |id: GameId| {
            db.lock().unwrap().change_marks(&[id], Mark::Red.into(), Marks::NONE).unwrap();
        };
        mark(2);
        assert_eq!(sorted(&db, SortKey::Marks, false), [2, 0, 1, 3]);
        mark(3);
        let id = order_id(&db.lock().unwrap(), spec).unwrap();
        let kept = |what: &str| {
            let db = db.lock().unwrap();
            assert_eq!(page_ids(&db, spec, 0, 100).unwrap(), [2, 0, 1, 3], "{what}");
            assert_eq!(order_id(&db, spec).unwrap(), id, "{what}");
            assert!(!db.has_sort(white), "{what}: the others go");
        };
        build_sort(&db, white, &NoProgress).unwrap();
        {
            let mut db = db.lock().unwrap();
            let mut game = db.read_game(0).unwrap();
            game.headers.event = "Edited".into();
            db.replace(0, &game).unwrap();
        }
        kept("a game replaced");
        for name in ["Bobby", "Zoe"] {
            build_sort(&db, white, &NoProgress).unwrap();
            let mut db = db.lock().unwrap();
            let bob = db.names(NameKind::Player).id_of(if name == "Zoe" { "Bobby" } else { "bob" }).unwrap();
            db.rename_name(NameKind::Player, bob, name).unwrap();
            drop(db);
            kept("a name changed");
        }
        db.lock().unwrap().compact(&NoProgress).unwrap();
        assert!(!db.lock().unwrap().has_sort(spec), "the games may have other numbers");
    }

    /// DB-11: a game saved while the order by marks is built doesn't leave
    /// the older one in place.
    #[test]
    fn an_edit_meanwhile_keeps_the_new_order_by_marks() {
        use crate::{Mark, Marks};
        struct EditMeanwhile<'a>(&'a Mutex<Database>);
        impl Progress for EditMeanwhile<'_> {
            fn report(&self, _done: u64, _total: u64) {
                let mut db = self.0.lock().unwrap();
                let game = db.read_game(0).unwrap();
                db.replace(0, &game).unwrap();
            }
            fn is_cancelled(&self) -> bool {
                false
            }
        }
        let (_dir, db) = db_with(PGN);
        let spec = SortSpec::new(SortKey::Marks, false);
        for (id, order) in [(3, [3, 0, 1, 2]), (1, [1, 3, 0, 2])] {
            db.lock().unwrap().change_marks(&[id], Mark::Red.into(), Marks::NONE).unwrap();
            build_sort(&db, spec, &EditMeanwhile(&db)).unwrap();
            assert_eq!(page_ids(&db.lock().unwrap(), spec, 0, 100).unwrap(), order);
        }
    }

    /// The same number as long as the rows are the same games.
    #[test]
    fn an_order_is_known_by_its_rows() {
        use crate::{Mark, Marks};
        let (_dir, db) = db_with(PGN);
        let id = |key, desc| order_id(&db.lock().unwrap(), SortSpec::new(key, desc)).unwrap();
        let (up, down) = (id(SortKey::Id, false), id(SortKey::Id, true));
        assert_ne!(up, down);
        assert!(matches!(
            order_id(&db.lock().unwrap(), SortSpec::new(SortKey::White, false)),
            Err(DbError::NotSorted)
        ));
        sorted(&db, SortKey::White, false);
        let white = id(SortKey::White, false);
        // An edit that moves no row: made again, it's the same order.
        {
            let mut db = db.lock().unwrap();
            let game = db.read_game(0).unwrap();
            db.replace(0, &game).unwrap();
        }
        sorted(&db, SortKey::White, false);
        assert_eq!(id(SortKey::White, false), white);
        // One by marks, made again with others.
        db.lock().unwrap().change_marks(&[2], Mark::Red.into(), Marks::NONE).unwrap();
        sorted(&db, SortKey::Marks, false);
        let marks = id(SortKey::Marks, false);
        db.lock().unwrap().change_marks(&[3], Mark::Red.into(), Marks::NONE).unwrap();
        assert_eq!(id(SortKey::Marks, false), marks);
        db.lock().unwrap().change_marks(&[1], Mark::Red.into(), Marks::NONE).unwrap();
        sorted(&db, SortKey::Marks, false);
        assert_ne!(id(SortKey::Marks, false), marks);
        // Games added go last, but first when the list runs backwards.
        {
            let mut db = db.lock().unwrap();
            let game = db.read_game(0).unwrap();
            db.append(&game).unwrap();
        }
        assert_eq!((id(SortKey::Id, false), id(SortKey::White, false)), (up, white));
        assert_ne!(id(SortKey::Id, true), down);
        // A compaction renumbers.
        db.lock().unwrap().set_deleted(0, true).unwrap();
        assert_eq!(id(SortKey::Id, false), up);
        db.lock().unwrap().compact(&NoProgress).unwrap();
        assert_ne!(id(SortKey::Id, false), up);
    }
}
