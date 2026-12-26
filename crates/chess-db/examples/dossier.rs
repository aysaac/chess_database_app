//! A player's dossier (REF-01) without the app, timed.
//!
//! cargo run --release -p chess-db --example dossier -- games.chessdb ["Player, Name"]
//!
//! Without a name, it takes the player with the most games.

use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use chess_core::notation::san;
use chess_core::shakmaty::{Chess, Position};
use chess_db::{Database, NameKind, NoProgress, player_dossier, player_tree, update_position_index};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("usage: dossier DB [PLAYER]")?;
    let mut db = Database::open(Path::new(&path))?;
    let name = match args.next() {
        Some(name) => name,
        None => {
            let counts = db.name_counts(NameKind::Player)?;
            let most = (1..counts.len()).max_by_key(|&id| counts[id]).ok_or("no players")?;
            db.names(NameKind::Player).get(most as u32).to_owned()
        }
    };
    let db = Mutex::new(db);
    let t = Instant::now();
    println!("{:?} in {:?}", update_position_index(&db, &NoProgress)?, t.elapsed());
    for run in ["first", "again"] {
        let t = Instant::now();
        let d = player_dossier(&db, &name, &NoProgress)?;
        println!("{run}: {:?} for {} ({} games)", t.elapsed(), d.name, d.all.games);
    }
    let d = player_dossier(&db, &name, &NoProgress)?;
    println!("all {:?}, performance {:?}", d.all, d.all.performance());
    println!("Elo {:?}, peak {:?}, {} opponents", d.elo, d.peak_elo, d.opponent_count);
    for o in d.opponents.iter().take(5) {
        println!(
            "  {} games against {} ({:.0?}%)",
            o.tally.games,
            o.name,
            o.tally.score().map(|s| s * 100.0)
        );
    }
    for white in [true, false] {
        println!("as {}:", if white { "White" } else { "Black" });
        let mut pos = Chess::default();
        for ply in 0..8 {
            let t = Instant::now();
            let tree = player_tree(&db, &d.games, white, &pos, ply)?.ok_or("compacted")?;
            let took = t.elapsed();
            // Past the index, the player's own games are replayed.
            let t = Instant::now();
            let replayed = player_tree(&db, &d.games, white, &pos, usize::MAX)?.ok_or("compacted")?;
            let best = tree.moves.iter().find_map(|(m, s)| m.map(|m| (m, s.games)));
            println!(
                "  ply {ply}: {} games in {took:?} (replayed: {} in {:?}), {}",
                tree.total.games,
                replayed.total.games,
                t.elapsed(),
                best.map_or("end".into(), |(m, n)| format!("{} {n}", san(&pos, m))),
            );
            let Some((m, _)) = best else { break };
            pos.play_unchecked(m);
        }
    }
    Ok(())
}
