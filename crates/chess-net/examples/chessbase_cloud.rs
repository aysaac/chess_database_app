//! ChessBase's cloud (NET-15) from the command line: the account's
//! databases, and one into a local database (or an update of it). Only
//! `try-write` changes anything there, and only in a database it makes.
//!
//! ```sh
//! # The name and password come from CHESSBASE_USER and CHESSBASE_PASSWORD only
//! cargo run -p chess-net --example chessbase_cloud -- list
//! cargo run -p chess-net --example chessbase_cloud -- copy "Database name" copy.chessdb
//! # Every database into a folder, logging in once; twice shows an update
//! cargo run -p chess-net --example chessbase_cloud -- all FOLDER
//! # Whether every game there could be written back as it is (nothing is sent)
//! cargo run -p chess-net --example chessbase_cloud -- check
//! # Makes a new cloud database, sends it games and an edit, and reads them back.
//! # The database stays in the account: delete it in ChessBase afterwards
//! cargo run -p chess-net --example chessbase_cloud -- try-write FOLDER
//! ```

use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use chess_core::game::{Game, NodeId};
use chess_core::pgn::{read_pgn_str, write_game};
use chess_db::{Database, NoProgress};
use chess_net::chessbase::{ChessBase, CloudDb, CloudLogin, Session, game, send, sync, write};

type Any = Box<dyn std::error::Error>;

fn copy(s: &mut Session, d: &CloudDb, to: &Path) -> Result<(), Any> {
    let db =
        Mutex::new(if Database::dir_for(to).exists() { Database::open(to)? } else { Database::create(to)? });
    let start = Instant::now();
    let u = sync::update(s, d.id, &db, &Vec::new, &NoProgress)?;
    let counts = (u.added, u.updated, u.both, u.gone, u.problem_count);
    println!(
        "{}: {} games there; (new, updated, both, gone, problems) = {counts:?}; {:.1?}",
        d.name,
        d.games,
        start.elapsed()
    );
    for p in &u.problems {
        println!("  {p}");
    }
    Ok(())
}

/// Reads every game and writes it again, here only.
fn check(s: &mut Session, list: &[CloudDb]) -> Result<(), Any> {
    let (mut same, mut anew, mut not) = (0, 0, 0);
    for d in list {
        let headers = s.headers(d.id, d.games, |_| {})?;
        let numbers: Vec<u32> = headers.iter().filter(|h| !h.deleted).map(|h| h.number).collect();
        s.load(d.id, &numbers, |number, body| {
            let Some(body) = body else { return Ok(true) };
            let read = game::read(&body)?.game;
            match write::body(&read, Some(&body)) {
                // Its number is written when it's sent.
                Ok(b) if b[..6] == body[..6] && body[10..].starts_with(&b[10..]) => {
                    same += 1;
                    if body.len() > b.len() {
                        println!("  {} more bytes: {:x?}", body.len() - b.len(), &body[b.len()..]);
                    }
                }
                Ok(b) => println!("  game {number} of {}: other bytes ({}, {})", d.id, b.len(), body.len()),
                Err(e) => {
                    not += 1;
                    println!("  game {number} of {}: {e}", d.id);
                }
            }
            anew += u32::from(write::body(&read, None).is_ok());
            Ok(true)
        })?;
    }
    println!("{same} written over themselves byte for byte, {not} can't be, {anew} can be written anew");
    Ok(())
}

const GAMES: &str = r#"[Event "Test"]
[Site "Köln"]
[Date "2024.03.05"]
[Round "4.1"]
[White "Müller, Zoë"]
[Black "Łuczak, Ana"]
[Result "1/2-1/2"]
[WhiteElo "2100"]
[BlackElo "2050"]
[ECO "C41"]

{Before all} 1. e4! {best, “she” said [%cal Re2e4,Gd1h5][%csl Yd5]} (1. d4 d5 (1... Nf6 2. c4) 2. c4) 1... e5 $6 $13 2. Nf3 d6 3. Bc4 Bg4 4. O-O Nf6 1/2-1/2

[White "Set-up"]
[FEN "1n2k3/P6P/8/3pP3/8/8/8/R3K2R w KQ d6 0 30"]
[SetUp "1"]

30. exd6 (30. a8=Q) (30. axb8=N) (30. h8=R+) (30. O-O-O) 30... Nc6 1-0

[White "Plain"]
[Black "Other"]

1. c4 *
"#;

/// Sends only to the database it makes.
fn try_write(s: &mut Session, folder: &Path) -> Result<(), Any> {
    std::fs::create_dir_all(folder)?;
    let before: Vec<(u64, u32)> = s.databases()?.iter().map(|d| (d.id, d.games)).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    let d = s.create_database(&format!("Write test {now}"))?;
    println!("made “{}”, {} games, may write: {}", d.name, d.games, d.may_write);

    let db = Mutex::new(Database::create(&folder.join(format!("sent-{now}.chessdb")))?);
    for g in read_pgn_str(GAMES) {
        db.lock().expect("lock").append(&g)?;
    }
    for i in 0..12 {
        let g = &read_pgn_str(&format!("[White \"Order {i}\"]\n\n1. e4 *\n"))[0];
        db.lock().expect("lock").append(g)?;
    }
    let start = Instant::now();
    println!("15 new games: {:?}", send::send(s, d.id, &db, true, &Vec::new, &NoProgress)?);
    println!("in {:.1?}", start.elapsed());
    {
        let mut db = db.lock().expect("lock");
        let mut g = db.read_game(2)?;
        g.node_mut(NodeId(1)).comment_after = "added here".into();
        db.replace(2, &g)?;
        db.append(&read_pgn_str("[White \"Fourth\"]\n\n1. Nf3 d5 *\n")[0])?;
    }
    println!("one edited, one new: {:?}", send::send(s, d.id, &db, true, &Vec::new, &NoProgress)?);
    println!("again: {:?}", send::send(s, d.id, &db, true, &Vec::new, &NoProgress)?);

    // What someone else's copy gets.
    let copy = Mutex::new(Database::create(&folder.join(format!("read-{now}.chessdb")))?);
    let u = sync::update(s, d.id, &copy, &Vec::new, &NoProgress)?;
    println!("read back: {u:?}");
    let all = |db: &Mutex<Database>| -> Result<Vec<Game>, Any> {
        let db = db.lock().expect("lock");
        Ok((0..db.count()).map(|i| db.read_game(i)).collect::<Result<_, _>>()?)
    };
    let (ours, theirs) = (all(&db)?, all(&copy)?);
    println!("{} games here, {} read back", ours.len(), theirs.len());
    for (a, b) in ours.iter().zip(&theirs) {
        let (a, b) = (write_game(a), write_game(b));
        println!("{}", if a == b { "same".to_owned() } else { format!("DIFFERENT\n{a}\n{b}") });
    }
    let after = s.databases()?;
    let kept = before.iter().all(|b| after.iter().any(|a| (a.id, a.games) == *b));
    println!("the other databases have the games they had: {kept}");
    Ok(())
}

fn main() -> Result<(), Any> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // A rehearsal goes to the stand-in (`examples/chessbase_standin.rs`).
    let var = |name: &str| std::env::var(name).ok();
    let cloud = match (var("CHESSDB_CHESSBASE_LOGIN"), var("CHESSDB_CHESSBASE_SOCKET")) {
        (Some(login), Some(socket)) => ChessBase::with_servers(&login, &socket),
        (None, None) => ChessBase::default(),
        _ => return Err("only one of the stand-in's addresses is set".into()),
    };
    let login: CloudLogin =
        cloud.log_in(&std::env::var("CHESSBASE_USER")?, &std::env::var("CHESSBASE_PASSWORD")?)?;
    let mut s = cloud.connect(&login, &|| false)?;
    let list = s.databases()?;
    match args[..] {
        ["list"] => {
            for d in &list {
                println!("{} ({} games)", d.name, d.games);
            }
        }
        ["copy", name, to] => {
            let d = list.iter().find(|d| d.name == name).ok_or("no such database")?;
            copy(&mut s, d, Path::new(to))?;
        }
        ["all", folder] => {
            std::fs::create_dir_all(folder)?;
            for d in &list {
                copy(&mut s, d, &Path::new(folder).join(format!("{}.chessdb", d.id)))?;
            }
        }
        ["check"] => check(&mut s, &list)?,
        ["try-write", folder] => try_write(&mut s, Path::new(folder))?,
        _ => return Err("use: list | copy NAME TO.chessdb | all FOLDER | check | try-write FOLDER".into()),
    }
    Ok(())
}
