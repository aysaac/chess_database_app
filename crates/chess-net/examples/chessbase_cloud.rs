//! ChessBase's cloud (NET-15) from the command line, read only: the
//! account's databases, and one into a local database (or an update of it).
//!
//! ```sh
//! # The name and password come from CHESSBASE_USER and CHESSBASE_PASSWORD only
//! cargo run -p chess-net --example chessbase_cloud -- list
//! cargo run -p chess-net --example chessbase_cloud -- copy "Database name" copy.chessdb
//! # Every database into a folder, logging in once; twice shows an update
//! cargo run -p chess-net --example chessbase_cloud -- all FOLDER
//! ```

use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use chess_db::{Database, NoProgress};
use chess_net::chessbase::{ChessBase, CloudDb, CloudLogin, Session, sync};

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

fn main() -> Result<(), Any> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let cloud = ChessBase::default();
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
        _ => return Err("use: list | copy NAME TO.chessdb | all FOLDER".into()),
    }
    Ok(())
}
