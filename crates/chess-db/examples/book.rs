//! Opening books (IO-06) without the app: builds one from a database, or
//! shows a book's moves for a position.
//!
//! cargo run --release -p chess-db --example book -- build games.chessdb out.bin [MOVES] [MIN_GAMES] [games]
//! cargo run --release -p chess-db --example book -- show book.bin [FEN]

use std::fs::File;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use chess_core::polyglot::Book;
use chess_core::{notation::san, position::from_fen};
use chess_db::{BookOptions, BookWeights, Database, NoProgress, build_book};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["build", db, out, ref rest @ ..] => {
            let db = Mutex::new(Database::open(Path::new(db))?);
            let moves: u16 = rest.first().map_or(Ok(20), |n| n.parse())?;
            let options = BookOptions {
                max_ply: moves * 2,
                min_games: rest.get(1).map_or(Ok(3), |n| n.parse())?,
                weights: if rest.get(2) == Some(&"games") {
                    BookWeights::Games
                } else {
                    BookWeights::Results
                },
            };
            let start = Instant::now();
            let s = build_book(&db, None, Path::new(out), options, &NoProgress)?;
            println!("{s:?} in {:.1?}", start.elapsed());
        }
        ["show", book, ref rest @ ..] => {
            let pos = rest.first().map_or(Ok(Default::default()), |fen| from_fen(fen))?;
            let mut book = Book::open(File::open(book)?)?;
            println!("{} entries", book.len());
            for m in book.moves(&pos)? {
                println!("{:8} {:5} learn {}", san(&pos, m.mv), m.weight, m.learn);
            }
        }
        _ => eprintln!("usage: book build DB OUT [MOVES] [MIN_GAMES] [games] | show BOOK [FEN]"),
    }
    Ok(())
}
