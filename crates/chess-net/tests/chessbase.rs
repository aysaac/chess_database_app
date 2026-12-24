//! ChessBase's cloud (NET-15) against a stand-in: logging in, reading its
//! games, and what an update does with games changed on either side.

mod standin_chessbase;

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use chess_core::game::{GameResult, NodeId};
use chess_core::pgn::write_game;
use chess_db::{Database, NoProgress, Progress};
use chess_net::NetError;
use chess_net::chessbase::sync::{Update, update};
use chess_net::chessbase::{ChessBase, CloudLogin, game::read};
use standin_chessbase::{Entry, PASSWORD, Standin, State, USER, body, game, start};

const ID: u64 = 12345678;

fn cloud(games: Vec<Entry>) -> (Standin, ChessBase, CloudLogin) {
    let s = start(State { databases: vec![(ID, "Openings".into(), games)], ..State::default() });
    let c = ChessBase::with_servers(&s.login_url, &s.socket_url);
    let login = c.log_in(USER, PASSWORD).unwrap();
    (s, c, login)
}

fn local() -> (tempfile::TempDir, Mutex<Database>) {
    let dir = tempfile::tempdir().unwrap();
    let db = Mutex::new(Database::create(&dir.path().join("Copy")).unwrap());
    (dir, db)
}

fn run(c: &ChessBase, l: &CloudLogin, db: &Mutex<Database>) -> Update {
    let mut s = c.connect(l, &|| false).unwrap();
    update(&mut s, ID, db, &Vec::new, &NoProgress).unwrap()
}

/// The games not deleted here: White and the moves, in order.
fn games(db: &Mutex<Database>) -> Vec<String> {
    let mut db = db.lock().unwrap();
    let gone: Vec<bool> = db.game_stats().unwrap().iter().map(|g| g.deleted).collect();
    (0..db.count())
        .filter(|&i| !gone[i as usize])
        .map(|i| {
            let g = db.read_game(i).unwrap();
            let pgn = write_game(&g);
            format!("{}: {}", g.headers.white, pgn.split("\n\n").nth(1).unwrap().trim())
        })
        .collect()
}

fn edit(db: &Mutex<Database>, id: u32, comment: &str) {
    let mut db = db.lock().unwrap();
    let mut g = db.read_game(id).unwrap();
    g.node_mut(NodeId(1)).comment_after = comment.into();
    db.replace(id, &g).unwrap();
}

fn three() -> Vec<Entry> {
    vec![game("One, A", "e2e4 e7e5", 10), game("Two, B", "d2d4 d7d5", 20), game("Three, C", "c2c4", 30)]
}

#[test]
fn the_login_gives_a_token_and_a_wrong_password_is_refused() {
    let (s, c, login) = cloud(three());
    assert_eq!((login.user.as_str(), login.token.secret()), ("Tester", standin_chessbase::TOKEN));
    assert!(matches!(c.log_in(USER, "wrong"), Err(NetError::ChessBaseLoginRefused)));
    let list = c.connect(&login, &|| false).unwrap().databases().unwrap();
    assert_eq!((list[0].name.as_str(), list[0].games, list[0].id), ("Openings", 3, ID));
    s.state.lock().unwrap().expired = true;
    assert!(matches!(c.connect(&login, &|| false), Err(NetError::ChessBaseLoginExpired)));
}

#[test]
fn a_game_is_read_with_its_variations_and_comments() {
    let moves = "e2e4 {best by test} (d2d4 d7d5 (g8f6) c2c4) e7e5 g1f3 b8c6 f1c4 f8c5 e1g1";
    let g = read(&body(&game("Last, First", moves, 1), 9)).unwrap();
    assert_eq!(g.problems, [""; 0]);
    let h = &g.game.headers;
    assert_eq!((h.white.as_str(), h.site.as_str(), h.event.as_str()), ("Last, First", "Berlin", "Test Open"));
    assert_eq!((h.date.as_str(), h.round.as_str(), h.eco.as_str()), ("2024.03.??", "4.1", "C41"));
    assert_eq!((h.white_elo, h.black_elo, h.result), (Some(2700), None, GameResult::WhiteWins));
    let pgn = write_game(&g.game).replace('\n', " ");
    assert!(
        pgn.contains("1. e4 {best by test} (1. d4 d5 (1... Nf6) 2. c4) 1... e5 2. Nf3 Nc6 3. Bc4 Bc5 4. O-O"),
        "{pgn}"
    );
}

#[test]
fn promotions_and_moves_that_cant_be_played() {
    let run = "a2a4 b7b5 a4b5 a7a6 b5a6 c8b7 a6b7 h7h6";
    let g = read(&body(&game("P", &format!("{run} b7a8n (b7a8q)"), 1), 1)).unwrap();
    assert!(write_game(&g.game).replace('\n', " ").contains("5. bxa8=N (5. bxa8=Q)"));
    // A null move ends its line; the lines after it are still read.
    let g = read(&body(&game("N", "e2e4 (d2d4 -- c2c4) e7e5 (c7c5)", 1), 1)).unwrap();
    assert!(g.problems[0].contains("null move"), "{:?}", g.problems);
    assert!(write_game(&g.game).replace('\n', " ").contains("1. e4 (1. d4) 1... e5 (1... c5)"));
    // Cut anywhere, it's an error, never a panic.
    let whole = body(&game("Cut", "e2e4 {x} (d2d4) e7e5", 1), 1);
    for n in 0..whole.len() {
        assert!(read(&whole[..n]).is_err(), "cut at {n}");
    }
}

/// A set-up position: the web app's own order (files, then ranks).
#[test]
fn a_set_up_position_is_read() {
    let mut b = body(&game("Setup", "", 1), 1);
    b.truncate(b.len() - 3); // back to before the start position's flag
    b.push(0);
    let mut board = [0u8; 64];
    let at = |s: &str| usize::from((s.as_bytes()[0] - b'a') * 8 + s.as_bytes()[1] - b'1');
    for (s, p) in [("e1", 1), ("h1", 5), ("e8", 9), ("a8", 13), ("e5", 6), ("d5", 14)] {
        board[at(s)] = p;
    }
    b.extend(board);
    b.extend(0i32.to_le_bytes()); // White to move
    b.extend([4, 2 | 4, 0, 0, 30, 0, 0]); // en passant on d, K and q, move 30
    b.extend([0, 0]); // no annotations, no moves
    let g = read(&b).unwrap().game;
    assert!(write_game(&g).contains("[FEN \"r3k3/8/8/3pP3/8/8/8/4K2R w Kq d6 0 30\"]"), "{}", write_game(&g));
}

#[test]
fn an_update_brings_only_what_changed() {
    let mut there = three();
    there[1].deleted = true;
    let (s, c, l) = cloud(there);
    let (_dir, db) = local();
    let u = run(&c, &l, &db);
    assert_eq!((u.added, u.deleted_there), (2, 1));
    assert_eq!(games(&db), ["One, A: 1. e4 e5 1-0", "Three, C: 1. c4 1-0"]);

    // Nothing new: nothing is loaded.
    s.state.lock().unwrap().loads.clear();
    assert_eq!(run(&c, &l, &db), Update { deleted_there: 1, ..Update::default() });
    assert!(s.state.lock().unwrap().loads.is_empty());

    // One changed, one new.
    {
        let mut st = s.state.lock().unwrap();
        let g = &mut st.databases[0].2;
        g[0] = game("One, A", "e2e4 e7e5 g1f3", 11);
        g.push(game("Four, D", "g1f3", 40));
    }
    let u = run(&c, &l, &db);
    assert_eq!((u.added, u.updated, u.both, u.gone), (1, 1, 0, 0));
    assert_eq!(s.state.lock().unwrap().loads, [(ID, 1), (ID, 4)]);
    assert_eq!(games(&db), ["One, A: 1. e4 e5 2. Nf3 1-0", "Three, C: 1. c4 1-0", "Four, D: 1. Nf3 1-0"]);
    assert_eq!(s.state.lock().unwrap().writes, [0i16; 0], "nothing is ever written there");
}

#[test]
fn games_edited_here_are_never_overwritten() {
    let (s, c, l) = cloud(three());
    let (_dir, db) = local();
    run(&c, &l, &db);
    edit(&db, 0, "mine");
    edit(&db, 1, "mine too");
    db.lock().unwrap().set_deleted(2, true).unwrap();
    {
        let mut st = s.state.lock().unwrap();
        let g = &mut st.databases[0].2;
        g[0] = game("One, A", "e2e4 e7e5 g1f3", 11);
        g[2] = game("Three, C", "c2c4 e7e5", 31);
    }
    let u = run(&c, &l, &db);
    assert_eq!((u.both, u.updated, u.added, u.gone), (1, 0, 0, 0));
    let after = [
        "One, A: 1. e4 {mine} 1... e5 1-0",
        "Two, B: 1. d4 {mine too} 1... d5 1-0",
        // The one deleted here stays deleted.
        "One, A: 1. e4 e5 2. Nf3 1-0",
    ];
    assert_eq!(games(&db), after);
    assert_eq!(run(&c, &l, &db), Update::default());
    // ChessBase's version is what follows it now.
    s.state.lock().unwrap().databases[0].2[0] = game("One, A", "e2e4 e7e5 g1f3 b8c6", 12);
    assert_eq!(run(&c, &l, &db).updated, 1);
    assert_eq!(games(&db)[0], after[0]);
    assert_eq!(games(&db)[2], "One, A: 1. e4 e5 2. Nf3 Nc6 1-0");
}

#[test]
fn a_game_open_in_a_tab_waits_for_the_next_update() {
    let (s, c, l) = cloud(three());
    let (_dir, db) = local();
    run(&c, &l, &db);
    s.state.lock().unwrap().databases[0].2[0] = game("One, A", "e2e4 e7e5 g1f3", 11);
    let mut session = c.connect(&l, &|| false).unwrap();
    let u = update(&mut session, ID, &db, &|| vec![0], &NoProgress).unwrap();
    assert_eq!((u.open, u.updated), (1, 0));
    assert_eq!(games(&db)[0], "One, A: 1. e4 e5 1-0");
    assert_eq!(run(&c, &l, &db).updated, 1);
    assert_eq!(games(&db)[0], "One, A: 1. e4 e5 2. Nf3 1-0");
}

#[test]
fn a_reorganised_database_keeps_its_games_apart() {
    let (s, c, l) = cloud(three());
    let (_dir, db) = local();
    run(&c, &l, &db);
    let before = games(&db);
    // The first is gone and the others have new numbers; Two changed too.
    s.state.lock().unwrap().databases[0].2 =
        vec![game("Two, B", "d2d4 g8f6", 21), game("Three, C", "c2c4", 30)];
    let u = run(&c, &l, &db);
    assert_eq!((u.updated, u.both), (0, 0));
    let after = games(&db);
    assert_eq!(after[..3], before[..], "no game here took another's place");
    assert_eq!(after[3], "Two, B: 1. d4 Nf6 1-0");
    assert_eq!((u.added, u.gone), (1, 2));
    // Gone is said once.
    assert_eq!(run(&c, &l, &db), Update::default());
}

#[test]
fn links_follow_the_games_through_a_compaction() {
    let (s, c, l) = cloud(three());
    let (_dir, db) = local();
    run(&c, &l, &db);
    {
        let mut db = db.lock().unwrap();
        db.set_deleted(0, true).unwrap();
        db.compact(&NoProgress).unwrap();
    }
    {
        let mut st = s.state.lock().unwrap();
        st.databases[0].2[0] = game("One, A", "e2e4 e7e5 g1f3", 11);
        st.databases[0].2[1] = game("Two, B", "d2d4 d7d5 c2c4", 21);
    }
    assert_eq!(run(&c, &l, &db).updated, 1);
    assert_eq!(games(&db), ["Two, B: 1. d4 d5 2. c4 1-0", "Three, C: 1. c4 1-0"]);
}

/// Cancelled once `at` games are in.
struct StopAt {
    at: u64,
    done: AtomicU64,
}

impl Progress for StopAt {
    fn report(&self, done: u64, _total: u64) {
        self.done.store(done, Ordering::Relaxed);
    }
    fn is_cancelled(&self) -> bool {
        self.done.load(Ordering::Relaxed) > self.at
    }
}

#[test]
fn a_download_cut_short_goes_on_from_there() {
    let many: Vec<Entry> =
        (0..130).map(|i| game(&format!("Player{i}"), "e2e4 e7e5", 100 + i as u64)).collect();
    let (s, c, l) = cloud(many);
    let (_dir, db) = local();
    let stop = StopAt { at: 60, done: AtomicU64::new(0) };
    let u = update(&mut c.connect(&l, &|| false).unwrap(), ID, &db, &Vec::new, &stop).unwrap();
    assert!(u.cancelled && u.added >= 50 && u.added < 130, "{u:?}");
    // Then the connection breaks.
    s.state.lock().unwrap().loads.clear();
    s.state.lock().unwrap().break_after = Some(20);
    let broke = update(&mut c.connect(&l, &|| false).unwrap(), ID, &db, &Vec::new, &NoProgress);
    assert!(matches!(broke, Err(NetError::ChessBaseUnreachable(_))), "{broke:?}");
    let kept = u64::from(db.lock().unwrap().count());
    assert!(kept > u.added);
    s.state.lock().unwrap().break_after = None;
    assert_eq!(run(&c, &l, &db).added, 130 - kept);
    let all = games(&db);
    assert_eq!(all.len(), 130);
    assert_eq!(all.iter().collect::<std::collections::HashSet<_>>().len(), 130, "none twice");
}

#[test]
fn a_database_gone_from_the_account_is_said() {
    let (s, c, l) = cloud(three());
    let (_dir, db) = local();
    run(&c, &l, &db);
    s.state.lock().unwrap().databases.clear();
    let r = update(&mut c.connect(&l, &|| false).unwrap(), ID, &db, &Vec::new, &NoProgress);
    assert!(matches!(r, Err(NetError::NoSuchCloudDb)));
    assert_eq!(games(&db).len(), 3);
}

#[test]
fn a_changed_game_that_cant_be_read_isnt_called_deleted() {
    let (s, c, l) = cloud(three());
    let (_dir, db) = local();
    run(&c, &l, &db);
    {
        let mut st = s.state.lock().unwrap();
        st.databases[0].2[0] = game("One, A", "e2e4 e7e5 g1f3", 11);
        st.garbled = vec![(ID, 1)];
    }
    let u = run(&c, &l, &db);
    assert_eq!((u.gone, u.updated, u.problem_count), (0, 0, 1), "{u:?}");
    assert_eq!(games(&db)[0], "One, A: 1. e4 e5 1-0");
    // Readable again, it comes in where it belongs.
    s.state.lock().unwrap().garbled.clear();
    let u = run(&c, &l, &db);
    assert_eq!((u.gone, u.updated, u.added), (0, 1, 0));
    assert_eq!(games(&db)[0], "One, A: 1. e4 e5 2. Nf3 1-0");
}

const PATIENCE: Duration = Duration::from_millis(700);

fn set(s: &Standin, games: Vec<Entry>) {
    s.state.lock().unwrap().databases[0].2 = games;
}

#[test]
fn a_new_game_with_a_deleted_ones_number_doesnt_replace_it() {
    let (s, c, l) = cloud(three());
    let (_dir, db) = local();
    run(&c, &l, &db);
    let mut there = three();
    there[2] = game("Four, D", "c2c4", 40);
    set(&s, there);
    let u = run(&c, &l, &db);
    assert_eq!((u.updated, u.added, u.gone), (0, 1, 1));
    let after = games(&db);
    assert_eq!(after[2..], ["Three, C: 1. c4 1-0", "Four, D: 1. c4 1-0"]);
}

#[test]
fn games_of_the_same_players_arent_taken_for_each_other() {
    let me = |moves: &str, stamp| game("Me, X", moves, stamp);
    let (s, c, l) = cloud(vec![me("e2e4", 1), me("d2d4 d7d5", 2), me("c2c4 g8f6", 3)]);
    let (_dir, db) = local();
    run(&c, &l, &db);
    let before = games(&db);
    // The second is gone, the third took its number and changed.
    set(&s, vec![me("e2e4", 1), me("c2c4 g8f6 b1c3", 4)]);
    let u = run(&c, &l, &db);
    assert_eq!((u.updated, u.added, u.gone), (0, 1, 2));
    assert_eq!(games(&db)[..3], before[..]);

    // Lines alike: the one it's closest to had another number.
    let (s, c, l) = cloud(vec![me("e2e4 e7e5 g1f3 b8c6 f1b5", 2), me("e2e4 e7e5 g1f3 b8c6 f1c4", 3)]);
    let (_dir, db) = local();
    run(&c, &l, &db);
    let before = games(&db);
    set(&s, vec![me("e2e4 e7e5 g1f3 b8c6 f1c4 f8c5", 4)]);
    assert_eq!(run(&c, &l, &db).updated, 0);
    assert_eq!(games(&db)[..2], before[..]);
}

#[test]
fn several_changed_games_of_the_same_players_are_each_updated() {
    let me = |moves: &str, stamp| game("Me, X", moves, stamp);
    let (s, c, l) = cloud(vec![me("e2e4 e7e5 g1f3 b8c6 f1b5", 2), me("e2e4 e7e5 g1f3 b8c6 f1c4", 3)]);
    let (_dir, db) = local();
    run(&c, &l, &db);
    // One goes on, in the other the old line is a variation now.
    set(&s, vec![me("e2e4 e7e5 g1f3 b8c6 f1b5 a7a6", 4), me("e2e4 e7e5 b1c3 (g1f3 b8c6 f1c4) g8f6", 5)]);
    let u = run(&c, &l, &db);
    assert_eq!((u.updated, u.added, u.gone), (2, 0, 0));
}

#[test]
fn a_changed_name_is_still_the_same_game_if_its_moves_are() {
    let moves = "e2e4 e7e5 g1f3 b8c6 f1b5 a7a6 b5a4 g8f6 e1g1 f8e7";
    let (s, c, l) = cloud(vec![game("Fisher", moves, 1)]);
    let (_dir, db) = local();
    run(&c, &l, &db);
    set(&s, vec![game("Fischer, R", moves, 2)]);
    let u = run(&c, &l, &db);
    assert_eq!((u.updated, u.added, u.gone), (1, 0, 0));
    assert!(games(&db)[0].starts_with("Fischer, R"));
}

/// Games copied into the cloud together may share a stamp.
#[test]
fn games_with_the_same_stamp_arent_taken_for_each_other() {
    let list = |names: &[&str]| names.iter().map(|n| game(n, "e2e4", 10)).collect::<Vec<_>>();
    let (s, c, l) = cloud(list(&["One, A", "Two, B", "Three, C"]));
    let (_dir, db) = local();
    run(&c, &l, &db);
    set(&s, list(&["Two, B", "Three, C"]));
    let u = run(&c, &l, &db);
    assert_eq!((u.gone, u.added, u.updated), (1, 0, 0));
    let mut there = list(&["Two, B", "Three, C"]);
    there[0] = game("Two, B", "e2e4 c7c5", 11);
    set(&s, there);
    assert_eq!(run(&c, &l, &db).updated, 1);
    assert_eq!(games(&db), ["One, A: 1. e4 1-0", "Two, B: 1. e4 c5 1-0", "Three, C: 1. e4 1-0"]);
}

#[test]
fn one_bad_game_or_entry_doesnt_hold_back_the_others() {
    let (s, c, l) = cloud(three());
    let c = c.with_patience(PATIENCE);
    let (_dir, db) = local();
    {
        let mut st = s.state.lock().unwrap();
        st.silent = vec![(ID, 1)];
        st.bad_entries = vec![(ID, 2)];
    }
    let u = run(&c, &l, &db);
    assert_eq!((u.added, u.problem_count), (2, 1), "{u:?}");
    s.state.lock().unwrap().silent.clear();
    s.state.lock().unwrap().bad_entries.clear();
    let u = run(&c, &l, &db);
    assert_eq!((u.added, u.updated, u.gone, u.problem_count), (1, 0, 0, 0), "{u:?}");
    // A server that answers nothing at all is an error, not games gone.
    s.state.lock().unwrap().silent = (1..=8).map(|n| (ID, n)).collect();
    set(&s, (0..8).map(|i| game(&format!("New{i}"), "e2e4", 100 + i)).collect());
    let r = update(&mut c.connect(&l, &|| false).unwrap(), ID, &db, &Vec::new, &NoProgress);
    assert!(matches!(r, Err(NetError::ChessBaseUnreachable(_))), "{r:?}");
    assert_eq!(games(&db).len(), 3);
}

#[test]
fn a_cancel_or_the_time_limit_ends_a_message_that_trickles_in() {
    let (s, c, l) = cloud(three());
    s.state.lock().unwrap().trickle_ms = 50;
    let stop = AtomicU64::new(0);
    let stopped = || stop.load(Ordering::Relaxed) > 0;
    let start = Instant::now();
    std::thread::scope(|t| {
        t.spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            stop.store(1, Ordering::Relaxed);
        });
        let r = c.connect(&l, &stopped).unwrap().databases();
        assert!(matches!(r, Err(NetError::Cancelled)), "{r:?}");
    });
    assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
    let start = Instant::now();
    let r = c.with_patience(PATIENCE).connect(&l, &|| false).unwrap().databases();
    assert!(matches!(r, Err(NetError::ChessBaseUnreachable(_))), "{r:?}");
    assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
}

/// The PGN writer joins a comment's lines; the edit is still one.
#[test]
fn a_comments_paragraphs_are_an_edit_too() {
    let mut there = three();
    there[0].moves = "e2e4 {first second} e7e5".into();
    let (s, c, l) = cloud(there.clone());
    let (_dir, db) = local();
    run(&c, &l, &db);
    edit(&db, 0, "first\n\nsecond");
    there[0] = game("One, A", "e2e4 {first second} e7e5 g1f3", 11);
    set(&s, there);
    let u = run(&c, &l, &db);
    assert_eq!((u.both, u.updated), (1, 0));
}

#[test]
fn a_game_deleted_here_and_restored_catches_up() {
    let (s, c, l) = cloud(three());
    let (_dir, db) = local();
    run(&c, &l, &db);
    db.lock().unwrap().set_deleted(0, true).unwrap();
    let mut there = three();
    there[0] = game("One, A", "e2e4 e7e5 g1f3", 11);
    set(&s, there);
    assert_eq!(run(&c, &l, &db), Update::default());
    // Still deleted: it isn't loaded again and again.
    s.state.lock().unwrap().loads.clear();
    assert_eq!(run(&c, &l, &db), Update::default());
    assert!(s.state.lock().unwrap().loads.is_empty());
    db.lock().unwrap().set_deleted(0, false).unwrap();
    assert_eq!(run(&c, &l, &db).updated, 1);
    assert_eq!(games(&db)[0], "One, A: 1. e4 e5 2. Nf3 1-0");
}

#[test]
fn a_cancel_between_changed_games_is_gone_on_from() {
    let list = |moves: &str, stamp| -> Vec<Entry> {
        (0..120u64).map(|i| game(&format!("P{i}"), moves, stamp + i)).collect()
    };
    let (s, c, l) = cloud(list("e2e4", 1));
    let (_dir, db) = local();
    run(&c, &l, &db);
    set(&s, list("e2e4 e7e5", 1000));
    // Every game is loaded at 121; the Cancel comes some way into the rest.
    struct Later(AtomicU64);
    impl Progress for Later {
        fn report(&self, done: u64, _total: u64) {
            self.0.fetch_max(done, Ordering::Relaxed);
        }
        fn is_cancelled(&self) -> bool {
            self.0.load(Ordering::Relaxed) >= 121 && self.0.fetch_add(1, Ordering::Relaxed) > 160
        }
    }
    let mut session = c.connect(&l, &|| false).unwrap();
    let u = update(&mut session, ID, &db, &Vec::new, &Later(AtomicU64::new(0))).unwrap();
    assert!(u.cancelled && u.updated > 0 && u.updated < 120, "{u:?}");
    drop(session);
    let rest = run(&c, &l, &db);
    assert_eq!((rest.updated, rest.both, rest.added), (120 - u.updated, 0, 0));
}

#[test]
fn a_game_gone_and_back_is_the_one_here_and_doesnt_stop_new_ones_from_staying() {
    let mut there = three();
    there[0].deleted = true;
    let (s, c, l) = cloud(three());
    let (_dir, db) = local();
    run(&c, &l, &db);
    set(&s, there.clone());
    assert_eq!(run(&c, &l, &db).gone, 1);
    // A download cut short keeps what came, though a game is gone.
    there.extend((0..130).map(|i| game(&format!("New{i}"), "e2e4", 100 + i)));
    set(&s, there.clone());
    let stop = StopAt { at: 60, done: AtomicU64::new(0) };
    let u = update(&mut c.connect(&l, &|| false).unwrap(), ID, &db, &Vec::new, &stop).unwrap();
    assert!(u.cancelled && u.added >= 50, "{u:?}");
    there[0].deleted = false;
    set(&s, there);
    assert_eq!(run(&c, &l, &db).added, 130 - u.added, "the first is the one here");
    assert_eq!(games(&db).len(), 133);
}

#[test]
fn two_cloud_databases_in_one_here_stay_apart() {
    let (s, c, l) = cloud(three());
    s.state.lock().unwrap().databases.push((77, "Other".into(), vec![game("Else, E", "g1f3", 5)]));
    let (_dir, db) = local();
    run(&c, &l, &db);
    let other = || update(&mut c.connect(&l, &|| false).unwrap(), 77, &db, &Vec::new, &NoProgress).unwrap();
    assert_eq!(other().added, 1);
    s.state.lock().unwrap().databases[1].2[0] = game("Else, E", "g1f3 d7d5", 6);
    assert_eq!(run(&c, &l, &db), Update::default());
    assert_eq!(other().updated, 1);
    assert_eq!(games(&db)[0], "One, A: 1. e4 e5 1-0");
    assert_eq!(games(&db)[3], "Else, E: 1. Nf3 d5 1-0");
}

/// Notes from before the list entry, the names and the moves were in them.
#[test]
fn older_notes_are_brought_up_to_date() {
    let (s, c, l) = cloud(three());
    let (dir, db) = local();
    run(&c, &l, &db);
    let file = dir.path().join("Copy.chessdb/chessbase.json");
    let strip = |text: &str| {
        let mut v: serde_json::Value = serde_json::from_str(text).unwrap();
        for l in v["databases"][ID.to_string()].as_array_mut().unwrap() {
            let l = l.as_object_mut().unwrap();
            for new in ["entry", "who", "line", "exact"] {
                assert!(l.remove(new).is_some(), "{new}");
            }
        }
        v.to_string()
    };
    std::fs::write(&file, strip(&std::fs::read_to_string(&file).unwrap())).unwrap();
    let mut there = three();
    there[0] = game("One, A", "e2e4 e7e5 g1f3", 11);
    there[2] = game("Four, D", "h2h4", 40);
    set(&s, there);
    let u = run(&c, &l, &db);
    assert_eq!((u.updated, u.added, u.gone, u.both), (1, 1, 1, 0));
    // Only the one that is gone has no entry to note.
    assert_eq!(std::fs::read_to_string(&file).unwrap().matches("\"entry\":null").count(), 1);
    assert_eq!(run(&c, &l, &db), Update::default());
}

const TEN: &str = "e2e4 e7e5 g1f3 b8c6 f1b5 a7a6 b5a4 g8f6 e1g1 f8e7";

/// Two alike, the first deleted there, the second changed under its number.
#[test]
fn games_too_alike_to_tell_are_all_kept() {
    let noted =
        |name: &str, by: &str, stamp| game(name, &TEN.replacen("e2e4", &format!("e2e4 {{{by}}}"), 1), stamp);
    for (first, second, after) in
        [("Me", "Me", "Me"), ("Fisher", "Fischer, R", "Fischer, R"), ("Fischer, R", "Fisher", "Fischer, R")]
    {
        // Alone, or with a new game under the number that got free.
        for more in [vec![], vec![game("Else, E", "g1f3", 9)]] {
            let (s, c, l) = cloud(vec![noted(first, "Anna", 1), noted(second, "Bert", 2)]);
            let (_dir, db) = local();
            run(&c, &l, &db);
            let before = games(&db);
            let mut there = vec![noted(after, "Bert again", 3)];
            there.extend(more);
            set(&s, there);
            assert_eq!(run(&c, &l, &db).updated, 0, "{first}, {second}");
            assert_eq!(games(&db)[..2], before[..]);
        }
    }
    // Both changed in place: each is its own.
    let (s, c, l) = cloud(vec![noted("Me", "Anna", 1), noted("Me", "Bert", 2)]);
    let (_dir, db) = local();
    run(&c, &l, &db);
    set(&s, vec![noted("Me", "Anna again", 3), noted("Me", "Bert again", 4)]);
    let u = run(&c, &l, &db);
    assert_eq!((u.updated, u.added, u.gone), (2, 0, 0));
}

#[test]
fn a_game_with_hardly_any_moves_doesnt_replace_one() {
    for (old, new) in [(TEN, ""), (TEN, "e2e4"), (TEN, "e2e4 e7e5"), ("", TEN), ("e2e4 e7e5", "e2e4 c7c5")] {
        let (s, c, l) = cloud(vec![game("Me", old, 1)]);
        let (_dir, db) = local();
        run(&c, &l, &db);
        let before = games(&db);
        set(&s, vec![game("Me", new, 2)]);
        let u = run(&c, &l, &db);
        assert_eq!((u.updated, u.added, u.gone), (0, 1, 1), "{old} -> {new}");
        assert_eq!(games(&db)[0], before[0]);
    }
}

#[test]
fn games_unanswered_at_the_end_dont_lose_the_others() {
    let (s, c, l) = cloud(three());
    let c = c.with_patience(PATIENCE);
    let (_dir, db) = local();
    run(&c, &l, &db);
    set(
        &s,
        vec![
            game("One, A", "e2e4 e7e5 g1f3", 11),
            game("Two, B", "d2d4 d7d5 c2c4", 21),
            game("Three, C", "c2c4 e7e5", 31),
        ],
    );
    s.state.lock().unwrap().silent = vec![(ID, 2), (ID, 3)];
    let u = run(&c, &l, &db);
    assert_eq!((u.updated, u.gone, u.problem_count), (1, 0, 2), "{u:?}");
    s.state.lock().unwrap().silent.clear();
    assert_eq!(run(&c, &l, &db).updated, 2);
}

#[test]
fn equal_games_gone_and_back_are_each_known() {
    let two = || vec![game("Same, S", "e2e4", 1), game("Same, S", "e2e4", 2)];
    let (s, c, l) = cloud(two());
    let (_dir, db) = local();
    run(&c, &l, &db);
    set(&s, vec![]);
    assert_eq!(run(&c, &l, &db).gone, 2);
    db.lock().unwrap().set_deleted(0, true).unwrap();
    db.lock().unwrap().set_deleted(1, true).unwrap();
    set(&s, two());
    assert_eq!(run(&c, &l, &db), Update::default());
    assert!(games(&db).is_empty());
}

#[test]
fn an_unread_game_doesnt_hide_what_else_it_could_be() {
    let noted = |by: &str, stamp| game("Me", &TEN.replacen("e2e4", &format!("e2e4 {{{by}}}"), 1), stamp);
    let (s, c, l) = cloud(vec![noted("Anna", 1), noted("Bert", 2)]);
    let (_dir, db) = local();
    run(&c, &l, &db);
    let before = games(&db);
    set(&s, vec![noted("Bert again", 3)]);
    s.state.lock().unwrap().garbled = vec![(ID, 1)];
    assert_eq!(run(&c, &l, &db).gone, 0);
    s.state.lock().unwrap().garbled.clear();
    assert_eq!(run(&c, &l, &db).updated, 0);
    assert_eq!(games(&db)[..2], before[..]);
}

#[test]
fn a_similar_game_that_vanished_makes_it_unclear_but_not_one_marked_as_deleted() {
    let me = |last: &str, stamp| game("Me", &format!("e2e4 e7e5 g1f3 b8c6 {last}"), stamp);
    // The first is deleted and the cloud reorganised; the other takes up its line.
    let (s, c, l) = cloud(vec![me("f1b5 a7a6", 1), me("f1c4 f8c5", 2)]);
    let (_dir, db) = local();
    run(&c, &l, &db);
    set(&s, vec![me("f1b5 a7a6 b5a4", 3)]);
    assert_eq!(run(&c, &l, &db).updated, 0);
    // Only marked as deleted, it keeps its number: the first is the first.
    let (s, c, l) = cloud(vec![me("f1b5 a7a6", 1), me("f1c4 f8c5", 2)]);
    let (_dir, db) = local();
    run(&c, &l, &db);
    let mut there = vec![me("f1b5 a7a6 b5a4", 3), me("f1c4 f8c5", 2)];
    there[1].deleted = true;
    set(&s, there);
    let u = run(&c, &l, &db);
    assert_eq!((u.updated, u.gone, u.added), (1, 1, 0));
}
