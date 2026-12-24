//! ChessBase's cloud (NET-15) against a stand-in: logging in, reading its
//! games, and what an update does with games changed on either side.

mod standin_chessbase;

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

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
        g[0] = game("One, A", "e2e4 c7c5", 11);
        g[2] = game("Three, C", "c2c4 e7e5", 31);
    }
    let u = run(&c, &l, &db);
    assert_eq!((u.both, u.updated, u.added, u.gone), (1, 0, 0, 0));
    let after = [
        "One, A: 1. e4 {mine} 1... e5 1-0",
        "Two, B: 1. d4 {mine too} 1... d5 1-0",
        // The one deleted here stays deleted.
        "One, A: 1. e4 c5 1-0",
    ];
    assert_eq!(games(&db), after);
    assert_eq!(run(&c, &l, &db), Update::default());
    // ChessBase's version is what follows it now.
    s.state.lock().unwrap().databases[0].2[0] = game("One, A", "e2e4 c7c5 g1f3", 12);
    assert_eq!(run(&c, &l, &db).updated, 1);
    assert_eq!(games(&db)[0], after[0]);
    assert_eq!(games(&db)[2], "One, A: 1. e4 c5 2. Nf3 1-0");
}

#[test]
fn a_game_open_in_a_tab_waits_for_the_next_update() {
    let (s, c, l) = cloud(three());
    let (_dir, db) = local();
    run(&c, &l, &db);
    s.state.lock().unwrap().databases[0].2[0] = game("One, A", "e2e4 c7c5", 11);
    let mut session = c.connect(&l, &|| false).unwrap();
    let u = update(&mut session, ID, &db, &|| vec![0], &NoProgress).unwrap();
    assert_eq!((u.open, u.updated), (1, 0));
    assert_eq!(games(&db)[0], "One, A: 1. e4 e5 1-0");
    assert_eq!(run(&c, &l, &db).updated, 1);
    assert_eq!(games(&db)[0], "One, A: 1. e4 c5 1-0");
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
        st.databases[0].2[0] = game("One, A", "e2e4 c7c5", 11);
        st.databases[0].2[1] = game("Two, B", "d2d4 g8f6", 21);
    }
    assert_eq!(run(&c, &l, &db).updated, 1);
    assert_eq!(games(&db), ["Two, B: 1. d4 Nf6 1-0", "Three, C: 1. c4 1-0"]);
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
        st.databases[0].2[0] = game("One, A", "e2e4 c7c5", 11);
        st.garbled = vec![(ID, 1)];
    }
    let u = run(&c, &l, &db);
    assert_eq!((u.gone, u.updated, u.problem_count), (0, 0, 1), "{u:?}");
    assert_eq!(games(&db)[0], "One, A: 1. e4 e5 1-0");
    // Readable again, it comes in where it belongs.
    s.state.lock().unwrap().garbled.clear();
    let u = run(&c, &l, &db);
    assert_eq!((u.gone, u.updated, u.added), (0, 1, 0));
    assert_eq!(games(&db)[0], "One, A: 1. e4 c5 1-0");
}
