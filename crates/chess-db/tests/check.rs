//! Integrity check and repair (DB-12): small databases damaged in one way
//! each, what the check says of them, that it changes nothing itself, and
//! what a repair does and says it did.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chess_core::game::Game;
use chess_core::pgn::read_pgn_str;
use chess_db::{
    CheckReport, Database, DbError, FindingKind, GameUid, Mark, Marks, Medal, Medals, NoProgress,
    PreparedGame, Progress, Remedy, RepairOutcome, Severity, StudyLink, SyncMode, check_database, check_path,
    repair_database, repair_path, update_position_index,
};
use proptest::prelude::*;

const N: u32 = 12;

fn game(i: u32) -> Game {
    let lines = [
        "1. e4 e5 2. Nf3 Nc6 3. Bb5 { The Spanish. } a6 1/2-1/2",
        "1. d4 d5 2. c4 (2. Nf3 Nf6 (2... c5) 3. e3) 2... e6 3. Nc3! Nf6 1-0",
        "1. c4 c5 2. Nc3 { [%clk 0:03:00] [%eval 0.17] } Nc6 { [%cal Gg2g3] } 0-1",
    ];
    let mut g = read_pgn_str(lines[i as usize % 3]).remove(0);
    g.headers.white = format!("White {i}");
    g.headers.black = format!("Black {i}");
    g.headers.event = format!("Event {}", i / 4);
    g.headers.date = "2024.03.01".into();
    g.headers.round = format!("{}.1", i + 1);
    g.headers.eco = "C70".into();
    g
}

fn link(chapter: &str) -> StudyLink {
    StudyLink {
        study: "studyAAA".into(),
        chapter: chapter.into(),
        mode: SyncMode::TwoWay,
        last_modified: None,
        base: "1. e4 *".into(),
        layer: vec![1, 2, 3],
    }
}

/// A database of [`N`] games with its position index, closed.
fn sound(dir: &Path) -> PathBuf {
    let mut db = Database::create(&dir.join("Games")).unwrap();
    for i in 0..N {
        db.append(&game(i)).unwrap();
    }
    let path = db.path().to_path_buf();
    update_position_index(&Mutex::new(db), &NoProgress).unwrap();
    path
}

fn open(p: &Path) -> Result<Arc<Mutex<Database>>, DbError> {
    Ok(Arc::new(Mutex::new(Database::open(p)?)))
}

fn check(path: &Path) -> CheckReport {
    check_path(path, &mut open, &NoProgress).unwrap()
}

fn repair(path: &Path) -> RepairOutcome {
    let out = repair_path(path, &mut open, &NoProgress).unwrap();
    assert_eq!(out.failed, None);
    out
}

fn kinds(r: &CheckReport) -> Vec<FindingKind> {
    r.findings.iter().map(|f| f.kind).collect()
}

fn changed(o: &RepairOutcome) -> Vec<&str> {
    o.changes.iter().map(|c| c.what.as_str()).collect()
}

fn files(path: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(path)
        .unwrap()
        .map(|e| e.unwrap())
        .map(|e| (e.file_name().into_string().unwrap(), std::fs::read(e.path()).unwrap()))
        .collect()
}

/// Changes a file's bytes.
fn edit(path: &Path, name: &str, f: impl FnOnce(&mut Vec<u8>)) {
    let file = path.join(name);
    let mut bytes = std::fs::read(&file).unwrap();
    f(&mut bytes);
    std::fs::write(file, bytes).unwrap();
}

fn append(path: &Path, name: &str, bytes: &[u8]) {
    OpenOptions::new().append(true).open(path.join(name)).unwrap().write_all(bytes).unwrap();
}

/// Where game `id`'s record starts in `games.idx`.
fn record(id: u32) -> usize {
    64 + id as usize * 64
}

fn blob_range(path: &Path, id: u32) -> std::ops::Range<usize> {
    let idx = std::fs::read(path.join("games.idx")).unwrap();
    let at = record(id);
    let start = u64::from_le_bytes(idx[at..at + 8].try_into().unwrap()) as usize;
    let len = u32::from_le_bytes(idx[at + 8..at + 12].try_into().unwrap()) as usize;
    start..start + len
}

fn assert_sound(r: &CheckReport) {
    assert_eq!(r.findings, [], "nothing left to find");
    assert!(r.complete && !r.index_skipped);
}

#[test]
fn a_sound_database_has_no_findings_and_stays_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    let before = files(&path);
    let r = check(&path);
    assert_sound(&r);
    assert_eq!((r.games, r.deleted, r.unused_bytes), (N, 0, 0));
    assert!(r.positions > u64::from(N) * 6, "the index was compared: {}", r.positions);
    assert!(!r.repairable());
    assert_eq!(files(&path), before);
    let out = repair(&path);
    assert!(out.changes.is_empty());
    assert_eq!(files(&path), before);
}

/// What the app itself does to a database is sound: edits (their games are
/// left to the index's dirty list), deletions, copies, links, more games
/// indexed later, a compaction.
#[test]
fn a_database_in_use_is_sound() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    let db = open(&path).unwrap();
    {
        let mut db = db.lock().unwrap();
        db.replace(3, &game(100)).unwrap();
        db.set_deleted(5, true).unwrap();
        let origin = db.uid(0).unwrap();
        db.append_prepared(&[
            PreparedGame::new(&game(20)).with_origin(origin),
            PreparedGame::new(&game(21)).with_link(link("chapter1")),
        ])
        .unwrap();
    }
    let r = check_database(&db, &NoProgress).unwrap();
    assert_eq!(kinds(&r), [FindingKind::IndexBehind]);
    assert_eq!((r.findings[0].count, r.findings[0].severity), (2, Severity::Warning));
    assert_eq!((r.games, r.deleted), (N + 2, 1));
    assert!(r.unused_bytes > 0, "game 3's first version");
    let out = repair_database(&db, &NoProgress).unwrap();
    assert_eq!(changed(&out), ["Added 2 games to the position index"]);
    assert_sound(&out.report.unwrap());
    db.lock().unwrap().compact(&NoProgress).unwrap();
    update_position_index(&db, &NoProgress).unwrap();
    let r = check_database(&db, &NoProgress).unwrap();
    assert_sound(&r);
    assert_eq!((r.games, r.unused_bytes), (N + 1, 0));
}

#[test]
fn an_empty_database_is_sound() {
    let dir = tempfile::tempdir().unwrap();
    let path = Database::create(&dir.path().join("Empty")).unwrap().path().to_path_buf();
    assert_sound(&check(&path));
}

#[test]
fn a_damaged_game_is_marked_as_deleted_and_the_others_stay() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    let blob = blob_range(&path, 4);
    // Its last move byte before END_GAME: no position has 253 moves.
    edit(&path, "games.blob", |b| {
        let end = blob.clone().rev().find(|&i| b[i] == 0xFD).unwrap();
        b[end - 1] = 0xFC;
    });
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::UnreadableGame]);
    let f = &r.findings[0];
    assert_eq!((f.count, f.severity), (1, Severity::Error));
    assert!(f.examples[0].starts_with("Game 5: White 4 – Black 4, Event 1"), "{:?}", f.examples);
    assert!(r.repairable());

    let blobs = std::fs::read(path.join("games.blob")).unwrap();
    let out = repair(&path);
    assert_eq!(changed(&out), ["1 game marked as deleted (unreadable)"]);
    assert!(out.changes[0].details[0].starts_with("Game 5: White 4"));
    // It's still there, only marked: a warning that a repair leaves alone.
    let after = out.report.unwrap();
    assert_eq!(kinds(&after), [FindingKind::UnreadableDeletedGame]);
    assert!(!after.repairable() && after.errors() == 0);
    assert_eq!(std::fs::read(path.join("games.blob")).unwrap(), blobs, "blobs are never touched");
    let mut db = Database::open(&path).unwrap();
    assert!(db.row(4).unwrap().deleted);
    for i in (0..N).filter(|&i| i != 4) {
        assert_eq!(db.read_game(i).unwrap(), game(i));
        assert!(!db.row(i).unwrap().deleted);
    }
    assert_eq!(db.compact(&NoProgress).unwrap().kept, N - 1);
}

/// A record that points outside the blob file used to fail the index build
/// of the whole database.
#[test]
fn a_record_pointing_nowhere_is_marked_as_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    edit(&path, "games.idx", |b| b[record(2) + 6] = 0xFF);
    edit(&path, "games.idx", |b| b[record(7)..record(7) + 8].fill(0));
    std::fs::remove_file(path.join("openings.idx")).unwrap();
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::UnreadableGame, FindingKind::IndexBehind]);
    assert_eq!(r.findings[0].count, 2);
    let out = repair(&path);
    assert_eq!(kinds(out.report.as_ref().unwrap()), [FindingKind::UnreadableDeletedGame]);
    assert_eq!(out.changes.len(), 2);
}

#[test]
fn a_record_that_differs_from_its_game_is_corrected() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    let rows = |path: &Path| {
        let db = Database::open(path).unwrap();
        (0..N).map(|i| db.row(i).unwrap()).collect::<Vec<_>>()
    };
    let before = rows(&path);
    edit(&path, "games.idx", |b| {
        b[record(0) + 37] ^= 1; // date
        b[record(1) + 52] = 200; // plies
        b[record(2) + 12] ^= 2; // has variations
        b[record(3) + 50..record(3) + 52].fill(0xFF); // ECO
        b[record(6) + 40] = 77; // round
    });
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::RecordMismatch]);
    assert_eq!(r.findings[0].count, 5);
    let out = repair(&path);
    assert_eq!(changed(&out), ["5 games listed as the game itself says again"]);
    assert_sound(out.report.as_ref().unwrap());
    assert_eq!(rows(&path), before);
}

#[test]
fn an_impossible_result_becomes_unknown_in_the_index_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    edit(&path, "games.idx", |b| b[record(9) + 48] = 9);
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::RecordMismatch, FindingKind::IndexMismatch]);
    assert_sound(&repair(&path).report.unwrap());
}

#[test]
fn a_name_the_tables_lack_is_left_empty() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    edit(&path, "games.idx", |b| b[record(8) + 20..record(8) + 24].copy_from_slice(&5000u32.to_le_bytes()));
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::UnknownName]);
    let out = repair(&path);
    assert_eq!(changed(&out), ["1 game left without the names that are lost"]);
    assert_sound(&out.report.unwrap());
    let row = Database::open(&path).unwrap().row(8).unwrap();
    assert_eq!((row.white.as_str(), row.black.as_str()), ("White 8", ""));
}

#[test]
fn a_cut_index_stops_the_check_before_anything_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    let len = record(N - 3) + 10;
    edit(&path, "games.idx", |b| b.truncate(len));
    let before = files(&path);
    assert!(Database::open(&path).is_err());
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::IndexCutShort, FindingKind::UncommittedTail]);
    assert_eq!(r.findings[0].count, 3);
    assert!(!r.complete && r.repairable());
    assert_eq!(files(&path), before, "a check changes nothing");

    let out = repair(&path);
    assert!(out.changes[0].what.contains("(3 entries were lost)"), "{:?}", out.changes);
    // The position index still listed the lost games.
    assert_sound(&out.report.unwrap());
    let db = Database::open(&path).unwrap();
    assert_eq!(db.count(), N - 3);
    assert_eq!(db.read_game(N - 4).unwrap(), game(N - 4));
}

/// A count that is damaged itself: every game is there.
#[test]
fn a_damaged_count_or_header_loses_no_game() {
    for damage in [
        (|b| b[16 + 7] = 0xFF) as fn(&mut Vec<u8>),
        // The whole header zeroed, as a power cut can leave it.
        |b| b[..64].fill(0),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = sound(dir.path());
        let before = files(&path);
        edit(&path, "games.idx", damage);
        assert!(!check(&path).complete);
        assert_sound(&repair(&path).report.unwrap());
        assert_eq!(files(&path), before);
    }
}

#[test]
fn damaged_headers_are_written_again() {
    for name in ["games.blob", "players.names", "annotators.names", "games.ids", "games.origins"] {
        let dir = tempfile::tempdir().unwrap();
        let path = sound(dir.path());
        let before = files(&path);
        edit(&path, name, |b| b[3] ^= 0x40);
        assert!(Database::open(&path).is_err());
        let r = check(&path);
        assert_eq!(kinds(&r), [FindingKind::DamagedHeader], "{name}");
        assert_eq!(changed(&repair(&path)), [format!("Wrote the header of {name} again")]);
        assert_eq!(files(&path), before);
    }
}

#[test]
fn what_cannot_be_repaired_is_refused_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    std::fs::remove_file(path.join("events.names")).unwrap();
    // Repairable on its own, but not of use while the names are gone.
    edit(&path, "games.ids", |b| b[0] = 0);
    let before = files(&path);
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::MissingFile, FindingKind::DamagedHeader]);
    assert!(!r.repairable());
    assert!(matches!(r.findings[0].remedy, Remedy::Manual(_)));
    let e = repair_path(&path, &mut open, &NoProgress).unwrap_err();
    assert!(e.to_string().contains("events.names is missing"), "{e}");
    assert_eq!(files(&path), before);

    // A newer version's file isn't damage.
    let path = sound(&dir.path().join("newer"));
    edit(&path, "games.blob", |b| b[8] = 2);
    assert_eq!(kinds(&check(&path)), [FindingKind::UnknownVersion]);
    std::fs::write(path.join("db.meta"), "chessdb 99\n").unwrap();
    assert!(matches!(check_path(&path, &mut open, &NoProgress), Err(DbError::UnsupportedVersion(99))));
    std::fs::remove_file(path.join("db.meta")).unwrap();
    assert_eq!(kinds(&check(&path)), [FindingKind::MissingFile]);

    // Not a database: no lock file is left in it either.
    let other = dir.path().join("folder");
    std::fs::create_dir(&other).unwrap();
    assert!(matches!(check_path(&other, &mut open, &NoProgress), Err(DbError::NotADatabase(_))));
    assert_eq!(files(&other).len(), 0);
}

#[test]
fn a_damaged_letter_in_a_name_loses_no_other_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    edit(&path, "players.names", |b| {
        let at = b.windows(7).position(|w| w == b"White 2").unwrap();
        b[at] = 0xC3;
    });
    // Opening it used to cut the table off there.
    let len = std::fs::metadata(path.join("players.names")).unwrap().len();
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::DamagedName]);
    assert_eq!(r.findings[0].examples, ["\u{FFFD}hite 2"]);
    assert_eq!(std::fs::metadata(path.join("players.names")).unwrap().len(), len);
    let out = repair(&path);
    assert_eq!(changed(&out), ["Stored 1 damaged name as readable text"]);
    assert_sound(&out.report.unwrap());
    let db = Database::open(&path).unwrap();
    assert_eq!(db.row(2).unwrap().white, "\u{FFFD}hite 2");
    assert_eq!(db.row(N - 1).unwrap().black, format!("Black {}", N - 1));
}

#[test]
fn a_cut_name_table_is_kept_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    let mut damaged = Vec::new();
    edit(&path, "players.names", |b| {
        // The length of "Black 9" says more than the file holds.
        let at = b.windows(7).position(|w| w == b"Black 9").unwrap();
        b[at - 1] = 0x7F;
        damaged = b.clone();
    });
    let before = files(&path);
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::NamesCutShort]);
    assert_eq!(r.findings[0].count, 5, "Black 9 and four names after it");
    assert_eq!(files(&path), before);
    let out = repair(&path);
    assert_eq!(out.changes.len(), 2, "{:?}", out.changes);
    assert!(out.changes[1].what.starts_with("3 games left without"));
    assert_eq!(std::fs::read(path.join("players.names.damaged")).unwrap(), damaged);
    assert_sound(&out.report.unwrap());
    // A new name doesn't turn up in the games that lost theirs.
    let mut db = Database::open(&path).unwrap();
    db.append(&game(50)).unwrap();
    assert_eq!((db.row(9).unwrap().white.as_str(), db.row(9).unwrap().black.as_str()), ("White 9", ""));
    assert_eq!(db.row(10).unwrap().white, "");
}

#[test]
fn what_a_crash_leaves_is_tidied_and_said() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    let before = files(&path);
    append(&path, "games.idx", &[0x11; 64 * 2 + 17]);
    append(&path, "games.ids", &[7; 32]);
    append(&path, "games.origins", &[7; 5]);
    append(&path, "sites.names", &[40, b'P', b'a']);
    for name in ["games.ids.tmp", "db.tmp", "games.blob.new", "positions.run0.tmp"] {
        std::fs::write(path.join(name), "left").unwrap();
    }
    let r = check(&path);
    assert!(r.complete);
    assert_eq!((r.errors(), r.warnings()), (0, 5), "{:?}", kinds(&r));
    assert!(r.findings.iter().all(|f| matches!(f.remedy, Remedy::Done(_))));
    let left = r.finding(FindingKind::LeftoverFile).unwrap();
    assert_eq!(left.examples, ["db.tmp", "games.blob.new", "games.ids.tmp", "positions.run0.tmp"]);
    assert_eq!(files(&path), before, "as opening the database does");
    assert_sound(&check(&path));

    // The same through a repair, which says it as changes.
    std::fs::write(path.join("db.tmp"), "left").unwrap();
    assert_eq!(changed(&repair(&path)), ["Deleted 1 leftover file"]);

    // One that turns up while the database is open.
    let db = open(&path).unwrap();
    std::fs::write(path.join("games.links.tmp"), "left").unwrap();
    std::fs::write(path.join("positions.run0.tmp"), "maybe in use").unwrap();
    let r = check_database(&db, &NoProgress).unwrap();
    assert_eq!(r.finding(FindingKind::LeftoverFile).unwrap().examples, ["games.links.tmp"]);
    assert_eq!(changed(&repair_database(&db, &NoProgress).unwrap()), ["Deleted 1 leftover file"]);
    assert!(!path.join("games.links.tmp").exists() && path.join("positions.run0.tmp").exists());
}

#[test]
fn an_interrupted_compaction_is_finished_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    // As a crash between two of the swap's renames leaves it.
    std::fs::rename(path.join("games.blob"), path.join("games.blob.new")).unwrap();
    std::fs::write(path.join("compact.commit"), "compact\n").unwrap();
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::UnfinishedCompaction, FindingKind::IndexBehind]);
    assert!(matches!(r.findings[0].remedy, Remedy::Done(_)));
    assert_eq!(r.games, N);
}

#[test]
fn lost_ids_are_said_before_new_ones_are_given() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    let ids = std::fs::read(path.join("games.ids")).unwrap();
    edit(&path, "games.ids", |b| b.truncate(16 + 16 * 8 + 3));
    let r = check(&path);
    assert_eq!((kinds(&r), r.findings[0].count), (vec![FindingKind::IdsLost], u64::from(N) - 8));
    let out = repair(&path);
    assert_eq!(changed(&out), ["Gave 4 games new permanent ids"]);
    assert_sound(&out.report.unwrap());
    let now = std::fs::read(path.join("games.ids")).unwrap();
    assert_eq!((now.len(), &now[..16 + 16 * 8]), (ids.len(), &ids[..16 + 16 * 8]));

    // Emptied files (a power cut) kept the database from opening at all.
    for name in ["games.ids", "games.origins"] {
        std::fs::write(path.join(name), "").unwrap();
        assert!(Database::open(&path).is_err());
        assert_eq!(kinds(&check(&path)), [FindingKind::IdsLost]);
        assert_sound(&repair(&path).report.unwrap());
        std::fs::remove_file(path.join(name)).unwrap();
        assert_eq!(kinds(&check(&path)), [FindingKind::IdsLost]);
        assert_sound(&repair(&path).report.unwrap());
    }
}

#[test]
fn damaged_and_repeated_ids_are_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    let at = |i: usize| 16 + 16 * i;
    edit(&path, "games.ids", |b| {
        b[at(2)..at(4)].fill(0);
        b.copy_within(at(1)..at(2), at(9));
    });
    let r = check(&path);
    assert_eq!((kinds(&r), r.findings[0].count), (vec![FindingKind::BadId], 3));
    let kept = Database::open(&path).unwrap().uid(1).unwrap();
    let out = repair(&path);
    assert_eq!(changed(&out), ["3 games a new permanent id"].map(|s| format!("Gave {s}")));
    assert_sound(&out.report.unwrap());
    let mut db = Database::open(&path).unwrap();
    assert_eq!(db.uid(1).unwrap(), kept);
    assert_eq!(db.game_by_uid(kept).unwrap(), Some(1));
}

#[test]
fn origins_and_links_of_games_not_here_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    let (uids, origin) = {
        let mut db = Database::open(&path).unwrap();
        let uids = db.uids(0, N).unwrap();
        db.append_prepared(&[PreparedGame::new(&game(30)).with_origin(uids[0])]).unwrap();
        db.set_links(&[(uids[1], link("chapter1")), (uids[2], link("chapter2"))]).unwrap();
        (uids, db.origin(N).unwrap())
    };
    // Game 2 gets another id behind the link's back, and an origin is added
    // for an id nothing has, as a commit cut short leaves one.
    let other = GameUid::from_bytes([0x44; 16]);
    let mut other = other.to_bytes();
    other[8] = 0x84;
    edit(&path, "games.ids", |b| b[16 + 32..16 + 48].copy_from_slice(&other));
    append(&path, "games.origins", &[0x55; 32]);
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::DanglingOrigin, FindingKind::DanglingLink, FindingKind::IndexBehind]);
    assert_eq!(r.findings[1].examples, [uids[2].to_string()]);
    let out = repair(&path);
    assert_eq!(
        changed(&out),
        [
            "Dropped 1 origin of games that aren't here",
            "Dropped 1 study link to games that aren't here",
            "Added 1 game to the position index"
        ]
    );
    assert_sound(&out.report.unwrap());
    let mut db = Database::open(&path).unwrap();
    assert_eq!(db.link(uids[1]).unwrap(), Some(link("chapter1")));
    assert_eq!(db.links().unwrap().len(), 1);
    assert_eq!((db.origin(N).unwrap(), origin), (Some(uids[0]), Some(uids[0])));
    // Its chapter is free, and origins can still be added.
    db.set_link(uids[3], &link("chapter2")).unwrap();
    db.append_prepared(&[PreparedGame::new(&game(31)).with_origin(uids[4])]).unwrap();
    drop(db);
    assert_eq!(Database::open(&path).unwrap().origin(N + 1).unwrap(), Some(uids[4]));
}

#[test]
fn links_that_cannot_be_read_are_left_to_the_user() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    {
        let mut db = Database::open(&path).unwrap();
        let uid = db.uid(1).unwrap();
        db.set_link(uid, &link("chapter1")).unwrap();
    }
    let good = std::fs::read(path.join("games.links")).unwrap();
    // How the base is stored: right after an empty last_modified.
    let at = good.windows(8).position(|w| w == b"chapter1").unwrap() + 8 + 2;
    edit(&path, "games.links", |b| b[at] = 9);
    let r = check(&path);
    assert_eq!(kinds(&r), [FindingKind::DamagedLink]);
    assert!(r.findings[0].examples[0].starts_with("Game 2: "), "{:?}", r.findings);
    assert!(!r.repairable());
    std::fs::write(path.join("games.links"), &good[..good.len() - 1]).unwrap();
    assert_eq!(kinds(&check(&path)), [FindingKind::LinksUnreadable]);
    assert!(repair(&path).changes.is_empty());
    // A newer version's, which is no damage.
    edit(&path, "games.links", |b| b[8] = 2);
    let r = check(&path);
    assert_eq!((kinds(&r), r.errors()), (vec![FindingKind::UnknownVersion], 0));
}

#[test]
fn medals_and_marks_that_cannot_be_read_are_left_to_the_user() {
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    {
        let mut db = Database::open(&path).unwrap();
        db.change_medals(&[1], Medal::Novelty.into(), Medals::NONE).unwrap();
        db.change_marks(&[1], Mark::Red.into(), Marks::NONE).unwrap();
    }
    assert_sound(&check(&path));
    for file in ["games.medals", "games.marks"] {
        let good = std::fs::read(path.join(file)).unwrap();
        edit(&path, file, |b| b[0] = b'X');
        let r = check(&path);
        assert_eq!((kinds(&r), r.errors()), (vec![FindingKind::TagsUnreadable], 1));
        assert!(matches!(&r.findings[0].remedy, Remedy::Manual(what) if what.contains(file)));
        assert!(repair(&path).changes.is_empty());
        // A newer version's, which is no damage.
        std::fs::write(path.join(file), &good).unwrap();
        edit(&path, file, |b| b[8] = 2);
        let r = check(&path);
        assert_eq!((kinds(&r), r.errors()), (vec![FindingKind::UnknownVersion], 0));
        std::fs::write(path.join(file), &good).unwrap();
        // Left by a write cut short.
        std::fs::write(path.join(format!("{file}.tmp")), "left").unwrap();
        assert_eq!(kinds(&check(&path)), [FindingKind::LeftoverFile]);
        assert_sound(&check(&path));
    }
}

fn index_file(path: &Path) -> String {
    let all = files(path);
    all.keys().find(|n| n.starts_with("positions-")).unwrap().clone()
}

#[test]
fn a_position_index_of_other_games_is_built_again() {
    // An entry's move, its game, the order, the fences, an opening; games
    // edited without being marked.
    type Damage = fn(&Path);
    let damages: [Damage; 6] = [
        |p| edit(p, &index_file(p), |b| b[64 + 14] ^= 1),
        |p| edit(p, &index_file(p), |b| b[64 + 16 * 20 + 8] ^= 1),
        |p| edit(p, &index_file(p), |b| b[64 + 7] ^= 0x80),
        |p| {
            edit(p, &index_file(p), |b| {
                let n = b.len();
                b[n - 8] ^= 1
            })
        },
        |p| edit(p, "openings.idx", |b| b[16] ^= 1),
        |p| {
            let mut db = Database::open(p).unwrap();
            db.replace(0, &game(1)).unwrap();
            std::fs::write(p.join("positions.dirty"), "").unwrap();
        },
    ];
    for (i, damage) in damages.into_iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        let path = sound(dir.path());
        damage(&path);
        assert_eq!(kinds(&check(&path)), [FindingKind::IndexMismatch], "damage {i}");
        let out = repair(&path);
        assert_eq!(changed(&out), ["Built the position index again, from 12 games"]);
        assert_sound(&out.report.unwrap());
    }
}

/// The database changes while it's checked: the games' findings hold, and
/// nothing is said of the index.
#[test]
fn a_change_during_the_check_is_no_finding() {
    struct Editor<'a>(&'a Mutex<Database>, Mutex<bool>);
    impl Progress for Editor<'_> {
        fn report(&self, _: u64, _: u64) {
            let mut done = self.1.lock().unwrap();
            if !std::mem::replace(&mut *done, true) {
                self.0.lock().unwrap().replace(0, &game(1)).unwrap();
            }
        }
        fn is_cancelled(&self) -> bool {
            false
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&sound(dir.path())).map(Mutex::new).unwrap();
    let r = check_database(&db, &Editor(&db, Mutex::new(false))).unwrap();
    assert_eq!((kinds(&r), r.index_skipped), (vec![], true));
    assert_sound(&check_database(&db, &NoProgress).unwrap());
}

#[test]
fn a_cancelled_repair_changes_nothing() {
    struct Cancelled;
    impl Progress for Cancelled {
        fn report(&self, _: u64, _: u64) {}
        fn is_cancelled(&self) -> bool {
            true
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path());
    edit(&path, "games.idx", |b| b[record(0) + 37] ^= 1);
    let before = files(&path);
    assert!(matches!(repair_path(&path, &mut open, &Cancelled), Err(DbError::Cancelled)));
    assert_eq!(files(&path), before);
}

fn file_strategy() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "games.idx",
        "games.blob",
        "games.ids",
        "games.origins",
        "players.names",
        "events.names",
        "openings.idx",
        "positions.dirty",
    ])
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    /// Whatever bytes are damaged: a check doesn't panic, one that stops at
    /// the files changes nothing, and after a repair that isn't refused no
    /// error is left, every game can be read or is marked as deleted, and
    /// another repair has nothing to do.
    #[test]
    fn any_damage_is_survived(
        damage in prop::collection::vec((file_strategy(), any::<prop::sample::Index>(), any::<u8>()), 1..6),
        cut in prop::option::of((file_strategy(), any::<prop::sample::Index>())),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = sound(dir.path());
        {
            let mut db = Database::open(&path).unwrap();
            let uid = db.uid(0).unwrap();
            db.append_prepared(&[PreparedGame::new(&game(40)).with_origin(uid)]).unwrap();
            db.replace(1, &game(41)).unwrap();
        }
        for (name, at, byte) in damage {
            edit(&path, name, |b| if !b.is_empty() { let i = at.index(b.len()); b[i] = byte });
        }
        if let Some((name, at)) = cut {
            edit(&path, name, |b| if !b.is_empty() { b.truncate(at.index(b.len())) });
        }
        let before = files(&path);
        let report = match check_path(&path, &mut open, &NoProgress) {
            Ok(report) => report,
            // The name table can still not open once it's past the files.
            Err(e) => return Err(TestCaseError::fail(format!("the check failed: {e}"))),
        };
        if !report.complete {
            prop_assert_eq!(files(&path), before);
        }
        let out = match repair_path(&path, &mut open, &NoProgress) {
            Ok(out) => out,
            Err(DbError::Invalid(_)) => {
                prop_assert!(!report.repairable());
                return Ok(());
            }
            Err(e) => return Err(TestCaseError::fail(format!("the repair failed: {e}"))),
        };
        prop_assert_eq!(&out.failed, &None);
        let after = out.report.unwrap();
        prop_assert_eq!(after.errors(), 0, "{:?}", after);
        prop_assert!(!after.repairable(), "{:?}", after);
        let db = Database::open(&path).unwrap();
        for id in 0..db.count() {
            prop_assert!(db.read_game(id).is_ok() || db.row(id).unwrap().deleted);
        }
        drop(db);
        prop_assert!(repair(&path).changes.is_empty());
    }
}
