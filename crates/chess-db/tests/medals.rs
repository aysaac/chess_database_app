//! Medals on games (GAME-11, `games.medals`): given and taken; kept through
//! edits, deletion, undeletion and compaction, by copies and through PGN; a
//! file this version can't read left alone; none left by an upgrade.

use std::path::Path;
use std::sync::Mutex;

use chess_core::game::Game;
use chess_core::pgn::read_pgn_str;
use chess_db::{
    Database, DbError, GameId, Medal, Medals, NoProgress, PreparedGame, copy_games, export_pgn, import_pgn,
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

fn set(medals: &[Medal]) -> Medals {
    medals.iter().copied().collect()
}

/// Every game's medals, read as the list does and one by one.
fn all(db: &Database) -> Vec<Medals> {
    let ids: Vec<GameId> = (0..db.count()).collect();
    let rows: Vec<Medals> = db.rows(&ids).unwrap().iter().map(|r| r.medals).collect();
    let scattered: Vec<GameId> = ids.iter().rev().copied().collect();
    let mut back: Vec<Medals> = db.rows(&scattered).unwrap().iter().map(|r| r.medals).collect();
    back.reverse();
    assert_eq!(back, rows);
    assert_eq!(ids.iter().map(|&id| db.medals(id).unwrap()).collect::<Vec<_>>(), rows);
    rows
}

const NONE: Medals = Medals::NONE;

#[test]
fn medals_are_given_taken_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Medals", 4);
    let path = db.path().to_path_buf();
    assert_eq!(all(&db), [NONE; 4]);
    let generation = db.generation();
    assert_eq!(db.change_medals(&[1], NONE, Medals::EVERY).unwrap(), 0);
    assert!(!path.join("games.medals").exists(), "no file until a game gets one");

    let (best, novelty) = (Medal::BestGame.into(), Medal::Novelty.into());
    assert_eq!(db.change_medals(&[0, 2, 0], best, NONE).unwrap(), 2);
    assert_eq!(db.change_medals(&[2, 3], novelty, NONE).unwrap(), 2);
    assert_eq!(db.change_medals(&[2, 3], novelty, NONE).unwrap(), 0, "they have it");
    assert_eq!(db.change_medals(&[1, 2, 3], NONE, novelty).unwrap(), 2);
    assert_eq!(db.change_medals(&[2], set(&[Medal::Endgame, Medal::Tactics]), best).unwrap(), 1);
    let expected = [best, NONE, set(&[Medal::Endgame, Medal::Tactics]), NONE];
    assert_eq!(all(&db), expected);
    assert_eq!(db.info().medals, 2);
    assert_eq!(db.generation(), generation, "the games are as they were");

    // An id that doesn't exist: nothing changes.
    assert!(matches!(db.change_medals(&[1, 4], best, NONE), Err(DbError::NotFound(4))));
    assert!(matches!(db.medals(4), Err(DbError::NotFound(4))));
    drop(db);
    assert_eq!(all(&Database::open(&path).unwrap()), expected);
}

#[test]
fn medals_stay_with_their_game() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Stay", 5);
    let path = db.path().to_path_buf();
    let (a, b) = (set(&[Medal::Sacrifice, Medal::BestGame]), Medal::UserDefined.into());
    db.change_medals(&[1, 3], a, NONE).unwrap();
    db.change_medals(&[4], b, NONE).unwrap();

    db.replace(3, &game("Edited")).unwrap();
    db.set_deleted(4, true).unwrap();
    assert_eq!(all(&db), [NONE, a, NONE, a, b]);
    db.set_deleted(4, false).unwrap();
    assert_eq!(all(&db), [NONE, a, NONE, a, b]);

    // Games 0 and 1 go, 1 with its medals.
    db.set_deleted_many(&[0, 1], true).unwrap();
    db.compact(&NoProgress).unwrap();
    assert_eq!(all(&db), [NONE, a, b]);
    assert_eq!(db.info().medals, 2);
    assert!(!path.join("games.medals.new").exists());
    // Written to after the swap, then read again.
    db.change_medals(&[0], b, NONE).unwrap();
    drop(db);
    let mut db = Database::open(&path).unwrap();
    assert_eq!(all(&db), [b, a, b]);
    // Compacting without a deleted game or a medal left.
    db.change_medals(&[0, 1, 2], NONE, Medals::EVERY).unwrap();
    db.compact(&NoProgress).unwrap();
    assert_eq!((all(&db), db.info().medals), (vec![NONE; 3], 0));
}

/// A crash in a compaction's swap: the next open finishes it, the medals
/// with it; one before the swap leaves them as they were.
#[test]
fn an_interrupted_compaction_keeps_medals() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Crash", 2);
    let path = db.path().to_path_buf();
    let medal = Medal::ModelGame.into();
    db.change_medals(&[1], medal, NONE).unwrap();
    drop(db);
    let new = path.join("games.medals.new");
    std::fs::write(&new, b"half written").unwrap();
    assert_eq!(all(&Database::open(&path).unwrap()), [NONE, medal]);
    assert!(!new.exists());
    std::fs::rename(path.join("games.medals"), &new).unwrap();
    std::fs::write(path.join("compact.commit"), b"compact\n").unwrap();
    assert_eq!(all(&Database::open(&path).unwrap()), [NONE, medal]);
    assert!(!new.exists());
}

#[test]
fn copies_have_the_originals_medals() {
    let dir = tempfile::tempdir().unwrap();
    let mut source = db_with(dir.path(), "From", 3);
    let medals = set(&[Medal::Defence, Medal::PiecePlay]);
    source.change_medals(&[2], medals, NONE).unwrap();
    let (source, target) = (Mutex::new(source), Mutex::new(db_with(dir.path(), "To", 1)));
    copy_games(&source, &[2, 0], &target, &NoProgress).unwrap();
    let mut target = target.into_inner().unwrap();
    assert_eq!(all(&target), [NONE, medals, NONE]);
    // The two are apart from then on.
    target.change_medals(&[1], NONE, medals).unwrap();
    assert_eq!(all(&source.lock().unwrap()), [NONE, NONE, medals]);
}

#[test]
fn medals_go_through_pgn_as_a_tag() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Out", 2);
    let mut other = game("Other");
    other.headers.extra.push(("Medals".into(), "Gold".into()));
    other.headers.extra.push(("TimeControl".into(), "300".into()));
    db.append(&other).unwrap();
    let medals = set(&[Medal::BestGame, Medal::StrategicalBlunder]);
    db.change_medals(&[1], medals, NONE).unwrap();
    assert_eq!(db.read_game(1).unwrap(), game("Out1"), "a game read has no tag for them");

    let db = Mutex::new(db);
    let pgn = dir.path().join("out.pgn");
    export_pgn(&db, None, &pgn, &NoProgress).unwrap();
    let text = std::fs::read_to_string(&pgn).unwrap();
    assert_eq!(text.matches("[Medals ").count(), 2, "{text}");
    assert!(text.contains("[Medals \"Best game, Strategical blunder\"]\n"), "{text}");

    let back = Mutex::new(Database::create(&dir.path().join("Back")).unwrap());
    import_pgn(&back, &pgn, &NoProgress).unwrap();
    let (db, back) = (db.lock().unwrap(), back.lock().unwrap());
    assert_eq!(all(&back), [NONE, medals, NONE]);
    for id in 0..3 {
        assert_eq!(back.read_blob(id).unwrap(), db.read_blob(id).unwrap(), "game {id}");
    }
    assert_eq!(back.read_game(2).unwrap().headers.get_extra("Medals"), Some("Gold"));
}

/// A game read from PGN (pasted, say) and saved again after its medals
/// changed: the tag it still has doesn't bring them back.
#[test]
fn an_edit_does_not_change_medals() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Edit", 0);
    let mut tagged = game("Pasted");
    tagged.headers.extra.push(("Medals".into(), "Novelty".into()));
    db.append(&tagged).unwrap();
    assert_eq!(all(&db), [Medal::Novelty.into()]);
    db.change_medals(&[0], Medal::Tactics.into(), Medals::EVERY).unwrap();
    db.replace(0, &tagged).unwrap();
    assert_eq!(all(&db), [Medal::Tactics.into()]);
    assert_eq!(db.read_game(0).unwrap(), game("Pasted"));
}

/// A newer app's file, or a damaged one: the database opens and works
/// without medals, and a compaction leaves the file as it is.
#[test]
fn a_file_that_cannot_be_read_does_not_block_the_games() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Newer", 3);
    let path = db.path().to_path_buf();
    db.change_medals(&[2], Medals::EVERY, NONE).unwrap();
    drop(db);
    let file = path.join("games.medals");
    let good = std::fs::read(&file).unwrap();
    let mut newer = good.clone();
    newer[8] = 2;
    std::fs::write(&file, &newer).unwrap();

    let mut db = Database::open(&path).unwrap();
    assert_eq!(all(&db), [NONE; 3]);
    assert!(matches!(db.change_medals(&[0], Medals::EVERY, NONE), Err(DbError::Invalid(_))));
    // Refused before anything is written; without medals, it's appended.
    let count = db.count();
    let prepared = PreparedGame::new(&game("New"));
    assert!(db.append_prepared(&[prepared.clone().with_medals(Medals::EVERY)]).is_err());
    assert_eq!(db.count(), count);
    db.append_prepared(&[prepared]).unwrap();
    db.set_deleted(0, true).unwrap();
    db.compact(&NoProgress).unwrap();
    drop(db);
    assert_eq!(std::fs::read(&file).unwrap(), newer);
    // The newer app finds them on the same game.
    std::fs::write(&file, &good).unwrap();
    assert_eq!(all(&Database::open(&path).unwrap()), [NONE, Medals::EVERY, NONE]);
}

/// A version 3 database set back to 2 by hand gets new permanent ids: the
/// medals named the old ones.
#[test]
fn an_upgrade_leaves_no_medals_of_the_old_ids() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_with(dir.path(), "Old", 2);
    let path = db.path().to_path_buf();
    db.change_medals(&[0], Medals::EVERY, NONE).unwrap();
    drop(db);
    let meta = std::fs::read_to_string(path.join("db.meta")).unwrap();
    std::fs::write(path.join("db.meta"), meta.replace("chessdb 3", "chessdb 2")).unwrap();
    let db = Database::open(&path).unwrap();
    assert_eq!((all(&db), db.info().medals), (vec![NONE; 2], 0));
    assert!(!path.join("games.medals").exists());
}
