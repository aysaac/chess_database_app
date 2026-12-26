//! Marks on games (DB-11, `games.marks`): colours and flags given and taken;
//! kept through edits, deletion, undeletion and compaction and by copies;
//! left out of PGN; a file this version can't read left alone; none left by
//! an upgrade.

use std::path::Path;
use std::sync::Mutex;

use chess_core::game::Game;
use chess_core::pgn::read_pgn_str;
use chess_db::{
    Database, DbError, GameId, Mark, Marks, Medal, Medals, NoProgress, PreparedGame, copy_games, export_pgn,
};

fn game(white: &str) -> Game {
    let mut g = read_pgn_str("1. e4 e5 2. Nf3 { A comment. } *").remove(0);
    g.headers.white = white.into();
    g
}

fn db_with(dir: &Path, name: &str, n: usize) -> Database {
    let mut db = Database::create(&dir.join(name)).unwrap();
    for i in 0..n {
        db.append(&game(&format!("{name}{i}"))).unwrap();
    }
    db
}

fn set(marks: &[Mark]) -> Marks {
    marks.iter().copied().collect()
}

/// Every game's marks, read as the list does and one by one.
fn all(db: &Database) -> Vec<Marks> {
    let ids: Vec<GameId> = (0..db.count()).collect();
    let rows: Vec<Marks> = db.rows(&ids).unwrap().iter().map(|r| r.marks).collect();
    let scattered: Vec<GameId> = ids.iter().rev().copied().collect();
    let mut back: Vec<Marks> = db.rows(&scattered).unwrap().iter().map(|r| r.marks).collect();
    back.reverse();
    assert_eq!(back, rows);
    assert_eq!(ids.iter().map(|&id| db.marks(id).unwrap()).collect::<Vec<_>>(), rows);
    rows
}

const NONE: Marks = Marks::NONE;

#[test]
fn marks_are_given_taken_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Marks", 4);
    let path = db.path().to_path_buf();
    let generation = db.generation();
    assert_eq!(db.change_marks(&[1], NONE, Marks::EVERY).unwrap(), 0);
    assert!(!path.join("games.marks").exists(), "no file until a game gets one");

    assert_eq!(db.change_marks(&[0, 2, 0], Mark::Red.into(), NONE).unwrap(), 2);
    assert_eq!(db.change_marks(&[2, 3], Mark::Favourite.into(), NONE).unwrap(), 2);
    assert_eq!(db.change_marks(&[2, 3], Mark::Favourite.into(), NONE).unwrap(), 0, "they have it");
    assert_eq!(db.change_marks(&[2], Mark::Blue.into(), NONE).unwrap(), 1, "in place of red");
    assert_eq!(db.change_marks(&[3], NONE, Marks::EVERY).unwrap(), 1);
    let expected = [Mark::Red.into(), NONE, set(&[Mark::Blue, Mark::Favourite]), NONE];
    assert_eq!(all(&db), expected);
    assert_eq!(db.info().marks, 2);
    assert_eq!(db.generation(), generation, "the games are as they were");

    // An id that doesn't exist: nothing changes.
    assert!(matches!(db.change_marks(&[1, 4], Mark::Red.into(), NONE), Err(DbError::NotFound(4))));
    assert!(matches!(db.marks(4), Err(DbError::NotFound(4))));
    drop(db);
    assert_eq!(all(&Database::open(&path).unwrap()), expected);
}

#[test]
fn marks_stay_with_their_game_next_to_its_medals() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Stay", 5);
    let path = db.path().to_path_buf();
    let (a, b) = (set(&[Mark::Green, Mark::ToDo]), Mark::Purple.into());
    db.change_marks(&[1, 3], a, NONE).unwrap();
    db.change_marks(&[4], b, NONE).unwrap();
    let novelty = Medal::Novelty.into();
    db.change_medals(&[3], novelty, Medals::NONE).unwrap();

    db.replace(3, &game("Edited")).unwrap();
    db.set_deleted(4, true).unwrap();
    db.set_deleted(4, false).unwrap();
    assert_eq!(all(&db), [NONE, a, NONE, a, b]);

    // Games 0 and 1 go, 1 with its marks.
    db.set_deleted_many(&[0, 1], true).unwrap();
    db.compact(&NoProgress).unwrap();
    assert_eq!(all(&db), [NONE, a, b]);
    assert_eq!((db.info().marks, db.medals(1).unwrap()), (2, novelty));
    assert!(!path.join("games.marks.new").exists());
    // Written to after the swap, then read again.
    db.change_marks(&[0], b, NONE).unwrap();
    drop(db);
    assert_eq!(all(&Database::open(&path).unwrap()), [b, a, b]);
}

/// A crash in a compaction's swap: the next open finishes it, the marks
/// with it; one before the swap leaves them as they were.
#[test]
fn an_interrupted_compaction_keeps_marks() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Crash", 2);
    let path = db.path().to_path_buf();
    let mark = Mark::Yellow.into();
    db.change_marks(&[1], mark, NONE).unwrap();
    drop(db);
    let new = path.join("games.marks.new");
    std::fs::write(&new, b"half written").unwrap();
    assert_eq!(all(&Database::open(&path).unwrap()), [NONE, mark]);
    assert!(!new.exists());
    std::fs::rename(path.join("games.marks"), &new).unwrap();
    std::fs::write(path.join("compact.commit"), b"compact\n").unwrap();
    assert_eq!(all(&Database::open(&path).unwrap()), [NONE, mark]);
    assert!(!new.exists());
}

#[test]
fn copies_have_the_originals_marks() {
    let dir = tempfile::tempdir().unwrap();
    let mut source = db_with(dir.path(), "From", 3);
    let marks = set(&[Mark::Orange, Mark::Checked]);
    source.change_marks(&[2], marks, NONE).unwrap();
    let (source, target) = (Mutex::new(source), Mutex::new(db_with(dir.path(), "To", 1)));
    copy_games(&source, &[2, 0], &target, &NoProgress).unwrap();
    let mut target = target.into_inner().unwrap();
    assert_eq!(all(&target), [NONE, marks, NONE]);
    // The two are apart from then on.
    target.change_marks(&[1], NONE, marks).unwrap();
    assert_eq!(all(&source.lock().unwrap()), [NONE, NONE, marks]);
}

/// They're the user's bookkeeping, not part of the game: a file to pass on
/// is the same with and without them.
#[test]
fn a_pgn_export_leaves_marks_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Out", 2);
    let export = |db: &Mutex<Database>| {
        let pgn = dir.path().join("out.pgn");
        export_pgn(db, None, &pgn, &NoProgress).unwrap();
        std::fs::read(&pgn).unwrap()
    };
    db.change_medals(&[1], Medal::Novelty.into(), Medals::NONE).unwrap();
    let db = Mutex::new(db);
    let before = export(&db);
    db.lock().unwrap().change_marks(&[0, 1], Marks::EVERY, NONE).unwrap();
    assert_eq!(export(&db), before);
}

/// A newer app's file, or a damaged one: the database opens and works
/// without marks, and a compaction leaves the file as it is.
#[test]
fn a_file_that_cannot_be_read_does_not_block_the_games() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Newer", 3);
    let path = db.path().to_path_buf();
    db.change_marks(&[2], Mark::Red.into(), NONE).unwrap();
    drop(db);
    let file = path.join("games.marks");
    let good = std::fs::read(&file).unwrap();
    let mut newer = good.clone();
    newer[8] = 2;
    std::fs::write(&file, &newer).unwrap();

    let mut db = Database::open(&path).unwrap();
    assert_eq!(all(&db), [NONE; 3]);
    assert!(matches!(db.change_marks(&[0], Mark::Red.into(), NONE), Err(DbError::Invalid(_))));
    // Medals are apart.
    db.change_medals(&[0], Medal::Tactics.into(), Medals::NONE).unwrap();
    // Refused before anything is written; without marks, it's appended.
    let count = db.count();
    let prepared = PreparedGame::new(&game("New"));
    assert!(db.append_prepared(&[prepared.clone().with_marks(Mark::Red.into())]).is_err());
    assert_eq!(db.count(), count);
    db.append_prepared(&[prepared]).unwrap();
    db.set_deleted(0, true).unwrap();
    db.compact(&NoProgress).unwrap();
    drop(db);
    assert_eq!(std::fs::read(&file).unwrap(), newer);
    // The newer app finds them on the same game.
    std::fs::write(&file, &good).unwrap();
    assert_eq!(all(&Database::open(&path).unwrap()), [NONE, Mark::Red.into(), NONE]);
}

/// A version 3 database set back to 2 by hand gets new permanent ids: the
/// marks named the old ones.
#[test]
fn an_upgrade_leaves_no_marks_of_the_old_ids() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Old", 2);
    let path = db.path().to_path_buf();
    db.change_marks(&[0], Mark::Red.into(), NONE).unwrap();
    drop(db);
    let meta = std::fs::read_to_string(path.join("db.meta")).unwrap();
    std::fs::write(path.join("db.meta"), meta.replace("chessdb 3", "chessdb 2")).unwrap();
    let db = Database::open(&path).unwrap();
    assert_eq!((all(&db), db.info().marks), (vec![NONE; 2], 0));
    assert!(!path.join("games.marks").exists());
}
