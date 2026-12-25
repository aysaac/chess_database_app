//! Sending games to ChessBase's cloud (NET-15), against the stand-in: what
//! is written, and what a sending does with games changed on either side.

mod standin_chessbase;

use std::sync::Mutex;

use chess_core::game::{Game, Nag, NodeId, Shape, ShapeColor};
use chess_core::pgn::{read_pgn_str, write_game};
use chess_core::shakmaty::Square;
use chess_db::{Database, NoProgress};
use chess_net::NetError;
use chess_net::chessbase::send::{Sent, count, send};
use chess_net::chessbase::sync::{Update, update};
use chess_net::chessbase::{ChessBase, CloudLogin, game::read, write};
use standin_chessbase::{Entry, PASSWORD, Standin, State, USER, body, game, start};

const ID: u64 = 12345678;

fn pgn(text: &str) -> Game {
    read_pgn_str(text).remove(0)
}

struct Both {
    s: Standin,
    c: ChessBase,
    login: CloudLogin,
    db: Mutex<Database>,
    _dir: tempfile::TempDir,
}

fn both(games: Vec<Entry>) -> Both {
    let s = start(State { databases: vec![(ID, "Openings".into(), games)], ..State::default() });
    let c =
        ChessBase::with_servers(&s.login_url, &s.socket_url).with_patience(std::time::Duration::from_secs(2));
    let login = c.log_in(USER, PASSWORD).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let db = Mutex::new(Database::create(&dir.path().join("Copy")).unwrap());
    let b = Both { s, c, login, db, _dir: dir };
    b.update();
    b
}

impl Both {
    fn update(&self) -> Update {
        let mut s = self.c.connect(&self.login, &|| false).unwrap();
        update(&mut s, ID, &self.db, &Vec::new, &NoProgress).unwrap()
    }
    fn try_send(&self) -> Result<Sent, NetError> {
        let mut s = self.c.connect(&self.login, &|| false).unwrap();
        send(&mut s, ID, &self.db, true, &Vec::new, &NoProgress)
    }
    fn send(&self) -> Sent {
        self.try_send().unwrap()
    }
    fn append(&self, g: &Game) {
        self.db.lock().unwrap().append(g).unwrap();
    }
    fn edit(&self, id: u32, change: impl Fn(&mut Game)) {
        let mut db = self.db.lock().unwrap();
        let mut g = db.read_game(id).unwrap();
        change(&mut g);
        db.replace(id, &g).unwrap();
    }
    /// The cloud's games as they'd be read: White and the moves.
    fn there(&self) -> Vec<String> {
        let s = self.s.state.lock().unwrap();
        let line = |(i, g): (usize, &Entry)| {
            let g = read(&body(g, i as u32 + 1)).unwrap().game;
            let pgn = write_game(&g).replace('\n', " ");
            format!("{}: {}", g.headers.white, pgn.split("  ").nth(1).unwrap().trim())
        };
        s.databases[0].2.iter().enumerate().map(line).collect()
    }
    fn here(&self) -> u32 {
        self.db.lock().unwrap().count()
    }
}

const RICH: &str = "[Event \"Cup\"]\n[Site \"Köln\"]\n[Date \"2024.03.??\"]\n[Round \"4.1\"]\n[White \"Łuczak, Zoë\"]\n[Black \"Müller, J\"]\n\
    [Result \"1/2-1/2\"]\n[WhiteElo \"2100\"]\n[ECO \"C41\"]\n[Annotator \"Me\"]\n\n\
    {Before all} 1. e4! {best, “she” said} (1. d4 $14 d5 (1... Nf6 2. c4) 2. c4) ({why} 1. c4) 1... e5 $6 $13 2. Nf3 d6 \
    3. Bc4 Bg4 4. O-O Nf6 1/2-1/2\n";

fn same(a: &Game, b: &Game) {
    let mut a = a.clone();
    a.headers.annotator.clear(); // it has no place there
    assert_eq!(write_game(&a), write_game(b));
}

#[test]
fn a_game_written_is_read_as_it_was() {
    let mut g = pgn(RICH);
    let shape = |color, from, to| Shape { color, from, to };
    g.node_mut(NodeId(1)).shapes = vec![
        shape(ShapeColor::Green, Square::E4, None),
        shape(ShapeColor::Red, Square::D1, Some(Square::H5)),
    ];
    let bytes = write::body(&g, None).unwrap();
    let again = read(&bytes).unwrap();
    assert!(again.problems.is_empty());
    same(&g, &again.game);
    // Over itself, nothing changes.
    assert_eq!(write::body(&again.game, Some(&bytes)).unwrap(), bytes);
}

#[test]
fn long_lines_promotions_and_set_up_positions_are_written() {
    let mut long = String::from("[White \"L\"]\n\n");
    for i in 0..75 {
        let four = ["Nf3 Nf6", "Ng1 Ng8"][i % 2];
        long.push_str(&format!("{}. {four} ", i + 1));
    }
    let promoted = "[FEN \"1n2k3/P6P/8/3pP3/8/8/8/R3K2R w KQ d6 3 30\"]\n[SetUp \"1\"]\n\n\
        30. exd6 (30. a8=Q) (30. axb8=N) (30. h8=R+) (30. h8=B) (30. O-O-O) *\n";
    let bare = "[FEN \"4k3/8/8/8/8/8/4P3/4K3 b - - 0 1\"]\n[SetUp \"1\"]\n\n*\n";
    for text in [&format!("{long} *\n"), promoted, bare] {
        let g = pgn(text);
        let again = read(&write::body(&g, None).unwrap()).unwrap();
        assert!(again.problems.is_empty(), "{:?}", again.problems);
        // The cloud has no place for the half-move clock.
        assert_eq!(write_game(&g).replace(" 3 30\"", " 0 30\""), write_game(&again.game));
    }
}

#[test]
fn what_has_no_place_there_isnt_sent() {
    let mut g = pgn("[White \"A\"]\n\n1. e4 $1 $14 $32 $138 *\n");
    assert!(write::body(&g, None).unwrap_err().contains("symbols"));
    g.node_mut(NodeId(1)).nags = vec![Nag(1)];
    g.node_mut(NodeId(1)).shapes = vec![Shape { color: ShapeColor::Blue, from: Square::E4, to: None }];
    assert!(write::body(&g, None).unwrap_err().contains("green, yellow and red"));
    g.node_mut(NodeId(1)).shapes.clear();
    g.headers.event = "x".repeat(100);
    assert!(write::body(&g, None).unwrap_err().contains("too long"));
}

/// A move's annotations in the cloud: a type and its data each.
fn with_notes(moves: &str, notes: &[(u16, &[u8])]) -> Vec<u8> {
    let mut b = body(&game("Medal, M", moves, 1), 0);
    let first = b.len() - 3 * moves.split(' ').count();
    let mut all = vec![notes.len() as u8];
    for (kind, data) in notes {
        let size = data.len() as u32 + 6;
        all.extend(size.to_le_bytes());
        all.extend(kind.to_be_bytes());
        all.extend((size as u16).to_be_bytes());
        all.extend(*data);
    }
    b[first + 2] |= 1;
    b.splice(first + 3..first + 3, all);
    b
}

#[test]
fn an_edit_keeps_what_isnt_shown_here() {
    let medal: &[u8] = &[0, 0, 8, 0];
    let old = with_notes("e2e4 e7e5", &[(0x22, medal), (0x02, b"\0\x2aold"), (0x03, &[1])]);
    let mut g = read(&old).unwrap().game;
    assert_eq!(write::body(&g, Some(&old)).unwrap(), old, "nothing changed: the same bytes");
    g.node_mut(NodeId(1)).comment_after = "new".into();
    let new = write::body(&g, Some(&old)).unwrap();
    let wanted = with_notes("e2e4 e7e5", &[(0x22, medal), (0x03, &[1]), (0x02, b"\0\x2anew")]);
    assert_eq!(new, wanted);

    // A comment in two languages would lose one.
    let old = with_notes("e2e4 e7e5", &[(0x02, b"\0\x2aEnglish"), (0x02, b"\0\x35Deutsch")]);
    let mut g = read(&old).unwrap().game;
    g.node_mut(NodeId(2)).comment_after = "elsewhere".into();
    assert!(write::body(&g, Some(&old)).is_ok());
    g.node_mut(NodeId(1)).comment_after = "changed".into();
    assert!(write::body(&g, Some(&old)).unwrap_err().contains("several languages"));

    // A line that ends at a null move would lose what follows.
    let old = body(&game("N", "e2e4 -- d2d4", 1), 1);
    let g = read(&old).unwrap().game;
    assert!(write::body(&g, Some(&old)).unwrap_err().contains("would be lost"));
}

#[test]
fn new_and_edited_games_go_and_are_known_afterwards() {
    let b = both(vec![game("One, A", "e2e4 e7e5", 10), game("Two, B", "d2d4 d7d5", 20)]);
    b.append(&pgn(RICH));
    b.append(&pgn("[White \"Plain\"]\n\n1. c4 *\n"));
    b.edit(1, |g| g.node_mut(NodeId(1)).comment_after = "mine".into());
    assert_eq!(count(ID, &b.db, true).unwrap(), (2, 1));
    assert_eq!(count(ID, &b.db, false).unwrap(), (0, 1));
    let sent = b.send();
    assert_eq!((sent.added, sent.changed, sent.problems.len()), (2, 1, 0), "{sent:?}");
    let there = b.there();
    assert_eq!(there.len(), 4);
    assert_eq!(there[0], "One, A: 1. e4 e5 1-0");
    assert_eq!(there[1], "Two, B: 1. d4 {mine} 1... d5 1-0");
    assert!(there[2].starts_with("Łuczak, Zoë: {Before all} 1. e4 $1"), "{}", there[2]);

    // Nothing left to send, and nothing came twice.
    assert_eq!((b.here(), count(ID, &b.db, true).unwrap()), (4, (0, 0)));
    let writes = b.s.state.lock().unwrap().writes.len();
    assert_eq!(b.send(), Sent::default());
    assert_eq!(b.s.state.lock().unwrap().writes.len(), writes);

    // Changed there later: it comes in, with what ChessBase has no place for.
    {
        let mut s = b.s.state.lock().unwrap();
        let mut g = read(&body(&s.databases[0].2[2], 3)).unwrap().game;
        g.node_mut(NodeId(1)).comment_after = "theirs".into();
        let raw = write::body(&g, None).unwrap();
        s.databases[0].2[2] = Entry { raw: Some(raw), ..game("", "", 9999) };
    }
    assert_eq!(b.update().updated, 1);
    let g = b.db.lock().unwrap().read_game(2).unwrap();
    assert_eq!((g.headers.annotator.as_str(), g.node(NodeId(1)).comment_after.as_str()), ("Me", "theirs"));
}

#[test]
fn a_game_changed_on_both_sides_isnt_written_over() {
    let b = both(vec![game("One, A", "e2e4 e7e5", 10)]);
    b.edit(0, |g| g.node_mut(NodeId(1)).comment_after = "mine".into());
    b.s.state.lock().unwrap().databases[0].2[0] = game("One, A", "e2e4 e7e5 g1f3", 11);
    let sent = b.send();
    assert_eq!((sent.update.both, sent.added, sent.changed), (1, 1, 0));
    assert_eq!(b.there(), ["One, A: 1. e4 e5 2. Nf3 1-0", "One, A: 1. e4 {mine} 1... e5 1-0"]);
}

#[test]
fn games_deleted_on_either_side_arent_sent() {
    let b = both(vec![game("One, A", "e2e4 e7e5", 10), game("Two, B", "d2d4 d7d5", 20)]);
    b.s.state.lock().unwrap().databases[0].2[0].deleted = true;
    b.edit(0, |g| g.node_mut(NodeId(1)).comment_after = "mine".into());
    b.db.lock().unwrap().set_deleted(1, true).unwrap();
    let sent = b.send();
    assert_eq!((sent.added, sent.changed, sent.update.gone), (0, 0, 1));
    assert!(b.s.state.lock().unwrap().writes.is_empty());
}

#[test]
fn a_connection_lost_on_the_way_sends_nothing_twice() {
    let b = both(vec![]);
    for i in 0..60 {
        b.append(&pgn(&format!("[White \"Game {i}\"]\n\n1. e4 *\n")));
    }
    b.s.state.lock().unwrap().break_after_saves = Some(30);
    assert!(matches!(b.try_send(), Err(NetError::ChessBaseUnreachable(_))));
    b.s.state.lock().unwrap().break_after_saves = None;
    let sent = b.send();
    assert_eq!(sent.problems, [""; 0]);
    // In the order they have here, one at a time.
    let wanted: Vec<String> = (0..60).map(|i| format!("Game {i}: 1. e4 *")).collect();
    assert_eq!((b.there(), b.here()), (wanted, 60));
    assert!(!b.s.state.lock().unwrap().hurried);
}

#[test]
fn a_cloud_that_doesnt_keep_games_gets_no_more() {
    let b = both(vec![]);
    for i in 0..60 {
        b.append(&pgn(&format!("[White \"Game {i}\"]\n\n1. e4 *\n")));
    }
    b.s.state.lock().unwrap().loses_games = true;
    let sent = b.send();
    assert_eq!((sent.added, sent.problems.len()), (0, 1), "{sent:?}");
    assert_eq!(b.s.state.lock().unwrap().writes.len(), 25);
}

#[test]
fn a_game_whose_bytes_come_back_different_is_known() {
    let b = both(vec![]);
    b.s.state.lock().unwrap().rewrites = true;
    b.append(&pgn(RICH));
    let sent = b.send();
    assert_eq!((sent.added, b.here(), count(ID, &b.db, true).unwrap()), (1, 1, (0, 0)), "{sent:?}");
}

#[test]
fn a_database_is_made_and_one_only_shared_isnt_written_to() {
    let b = both(vec![]);
    let mut s = b.c.connect(&b.login, &|| false).unwrap();
    let d = s.create_database("Test").unwrap();
    assert_eq!((d.name.as_str(), d.games, d.may_write), ("Test", 0, true));
    assert!(matches!(s.create_database("test"), Err(NetError::ChessBaseRefused(_))));
    b.s.state.lock().unwrap().create_result = -3;
    assert!(s.create_database("Other").unwrap_err().to_string().contains("as many databases"));

    b.append(&pgn(RICH));
    b.s.state.lock().unwrap().read_only = vec![ID];
    let sent = b.try_send().unwrap();
    assert_eq!((sent.added, sent.kept), (0, 1), "{sent:?}");
    assert_eq!(b.s.state.lock().unwrap().writes, [1616, 1616]);
}
