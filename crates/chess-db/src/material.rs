//! Material search (SRCH-06): the games where some material comes about in
//! the main line. The position index only covers the opening, so this
//! reads the games; [`MaterialQuery::matches_line`] stops in each one as
//! soon as it's found or out of reach.

use std::sync::Mutex;

use chess_core::material::MaterialQuery;

use crate::blob::{mainline, move_at};
use crate::positions::for_each_game;
use crate::{Database, DbError, GameId, GameSet, Progress};

/// Ids of the games (deleted ones included) whose main line has the
/// material of `query`, ascending. With `within`, only those games are read
/// (search within results, SRCH-14). Slow: run it as a job.
///
/// A game whose moves can't be read isn't found, unless the material came
/// before the bad move.
pub fn search_material(
    db: &Mutex<Database>,
    query: &MaterialQuery,
    within: Option<&GameSet>,
    progress: &dyn Progress,
) -> Result<Vec<GameId>, DbError> {
    let (count, compactions) = {
        let db = db.lock().expect("db lock");
        (db.count(), db.compactions())
    };
    let ids: Vec<GameId> = match within {
        Some(w) => w.ids().filter(|&id| id < count).collect(),
        None => (0..count).collect(),
    };
    let mut found = Vec::new();
    let mut next = 0usize;
    let read = for_each_game(
        db,
        &ids,
        progress,
        &|_, _, blob| {
            mainline(blob).is_ok_and(|(setup, moves)| {
                query
                    .matches_line(setup.unwrap_or_default(), moves.len(), |pos, ply| move_at(pos, moves[ply]))
            })
        },
        &mut |batch| {
            found.extend(ids[next..].iter().zip(&batch).filter(|&(_, &hit)| hit).map(|(&id, _)| id));
            next += batch.len();
            Ok(())
        },
    );
    // Reading every game takes long enough for a compaction to come in
    // between, which renumbers the games found (or makes a read fail).
    if !matches!(read, Err(DbError::Cancelled)) && db.lock().expect("db lock").compactions() != compactions {
        return Err(DbError::Invalid("the database was compacted during the search: search again".into()));
    }
    read?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::Path;

    use chess_core::material::{CountRange, MaterialPattern, SideMaterial, Span};

    use super::*;
    use crate::{NoProgress, import_pgn};

    fn rook_ending(either_color: bool) -> MaterialQuery {
        let one = CountRange::exactly(1);
        MaterialQuery {
            pattern: MaterialPattern {
                white: SideMaterial { rooks: one, pawns: one, ..SideMaterial::BARE_KING },
                black: SideMaterial { rooks: one, ..SideMaterial::BARE_KING },
            },
            either_color,
            span: Span::default(),
        }
    }

    fn fixture(dir: &Path) -> Mutex<Database> {
        let db = Mutex::new(Database::create(&dir.join("Material")).unwrap());
        let pgn = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/pgn/material.pgn");
        import_pgn(&db, &pgn, &NoProgress).unwrap();
        db
    }

    #[test]
    fn finds_the_games_with_the_material() {
        let dir = tempfile::tempdir().unwrap();
        let db = fixture(dir.path());
        assert_eq!(db.lock().unwrap().count(), 7);
        let run = |q: &MaterialQuery, within: Option<&[GameId]>| {
            search_material(&db, q, within.map(GameSet::from_ids).as_ref(), &NoProgress).unwrap()
        };
        assert_eq!(run(&rook_ending(false), None), [0, 3]);
        assert_eq!(run(&rook_ending(true), None), [0, 1, 3]);
        assert_eq!(run(&rook_ending(true), Some(&[1, 2, 3, 99])), [1, 3]);
        let span = |span| MaterialQuery { span, ..rook_ending(true) };
        assert_eq!(run(&span(Span { at_end: true, ..Span::default() }), None), [0, 1]);
        assert_eq!(run(&span(Span { min_positions: 4, ..Span::default() }), None), [0]);
        assert_eq!(run(&span(Span { from_move: 60, ..Span::default() }), None), [1]);
        // Everything matches no criteria at all; a variation isn't played.
        assert_eq!(run(&MaterialQuery::default(), None), [0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_compaction_during_the_search_ends_it() {
        struct Compacts<'a>(&'a Mutex<Database>, Cell<bool>);
        impl Progress for Compacts<'_> {
            fn report(&self, _: u64, _: u64) {
                if !self.1.replace(true) {
                    let mut db = self.0.lock().unwrap();
                    db.set_deleted(0, true).unwrap();
                    db.compact(&NoProgress).unwrap();
                }
            }
            fn is_cancelled(&self) -> bool {
                false
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let db = fixture(dir.path());
        let err =
            search_material(&db, &rook_ending(true), None, &Compacts(&db, Cell::new(false))).unwrap_err();
        assert!(err.to_string().contains("compacted"), "{err}");
    }

    #[test]
    fn a_search_can_be_cancelled() {
        struct Stop;
        impl Progress for Stop {
            fn report(&self, _: u64, _: u64) {}
            fn is_cancelled(&self) -> bool {
                true
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let db = fixture(dir.path());
        assert!(matches!(search_material(&db, &rook_ending(true), None, &Stop), Err(DbError::Cancelled)));
    }
}
