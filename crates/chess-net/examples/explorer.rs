//! What Lichess's opening explorer has at a position (OPEN-02), as the
//! Reference tab asks for it: the real server. The players' database needs a
//! token (any scopes) in `LICHESS_TOKEN`.
//!
//! ```sh
//! cargo run -p chess-net --example explorer -- masters|lichess ["FEN"]
//! ```

use chess_net::explorer::{Answer, Explorer, Query, Source};
use chess_net::{Client, NetError, Token};

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

fn main() -> Result<(), NetError> {
    let mut args = std::env::args().skip(1);
    let source = match args.next().as_deref() {
        Some("masters") => Source::Masters,
        Some("lichess") => Source::Lichess,
        _ => {
            eprintln!("usage: explorer masters|lichess [\"FEN\"]");
            std::process::exit(2);
        }
    };
    let fen = args.next().unwrap_or_else(|| START.to_owned());
    // Only the players' database wants it.
    let token =
        std::env::var("LICHESS_TOKEN").ok().filter(|_| source == Source::Lichess).map(|t| Token::new(&t));
    let query = Query { source, fen, speeds: Vec::new(), ratings: Vec::new() };
    let explorer = Explorer::new(&Client::new());
    match explorer.lookup(&query, token.as_ref(), &|| false)? {
        Answer::NeedsLogin => println!("needs a login: set LICHESS_TOKEN"),
        Answer::Wait(d) => println!("too many requests: wait {} s", d.as_secs()),
        Answer::Found(tree) => {
            println!("{} games", tree.white + tree.draws + tree.black);
            for m in &tree.moves {
                println!("{:6} {:>12}", m.uci, m.white + m.draws + m.black);
            }
            if let Some(g) = tree.top_games.first() {
                println!("{} - {}", g.white.name, g.black.name);
                let pgn = explorer.game_pgn(source, &g.id, token.as_ref(), &|| false)?;
                print!("{}", pgn.unwrap_or_default());
            }
        }
    }
    Ok(())
}
