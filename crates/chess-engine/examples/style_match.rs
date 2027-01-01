//! Measures the opponents' styles (PLAY-05): each plays games against the
//! plain engine at the same rating.
//!
//!     cargo run --release -p chess-engine --example style_match -- ENGINE [ELO] [GAMES] [MOVETIME_MS]
//!
//! For each style and the plain engine against itself: the score, and per 100
//! of its moves how many were checks, captures and quiet pawn or piece moves
//! forward, its pressure on the enemy king, how long queens stayed on, and how
//! often the style changed the engine's move.

use std::path::Path;
use std::time::Instant;

use chess_core::position::parse_uci;
use chess_core::shakmaty::{Color, Position, Role};
use chess_engine::play::{Pace, PlayGame, strength_options};
use chess_engine::style::{Style, king_pressure, lines};
use chess_engine::{Engine, Limits};

/// Short openings, so games differ; each is played with both colours.
const STARTS: [&str; 10] = [
    "e2e4 e7e5 g1f3 b8c6",
    "e2e4 c7c5 g1f3 d7d6",
    "d2d4 d7d5 c2c4 e7e6",
    "d2d4 g8f6 c2c4 g7g6",
    "e2e4 e7e6 d2d4 d7d5",
    "e2e4 c7c6 d2d4 d7d5",
    "c2c4 e7e5 b1c3 g8f6",
    "g1f3 d7d5 g2g3 g8f6",
    "e2e4 d7d5 e4d5 d8d5",
    "d2d4 g8f6 c2c4 e7e6",
];

#[derive(Default)]
struct Tally {
    points: f64,
    games: u32,
    moves: u32,
    checks: u32,
    captures: u32,
    changed: u32,
    pressure: u32,
    queens: u32,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().ok_or("say which engine")?;
    let number = |i: usize, or: u64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (elo, games, ms) = (number(1, 1800) as u16, number(2, 20), number(3, 15));

    println!("{elo} against plain {elo}, {games} games, {ms} ms a move");
    println!("style          score   per 100 moves: checks captures changed   pressure  queens on");
    std::thread::scope(|scope| {
        let all: Vec<_> = std::iter::once(None).chain(Style::ALL.map(Some)).collect();
        let jobs: Vec<_> =
            all.iter().map(|&s| (s, scope.spawn(move || play_all(path, s, elo, games, ms)))).collect();
        for (style, job) in jobs {
            let name = style.map_or("Plain", Style::name);
            match job.join().expect("a match") {
                Err(e) => println!("{name:<12} {e}"),
                Ok(t) => {
                    let per = |n: u32| f64::from(n) * 100.0 / f64::from(t.moves.max(1));
                    println!(
                        "{name:<12} {:>5.1}/{:<3} {:>21.1} {:>8.1} {:>7.1} {:>10.2} {:>9.0}%",
                        t.points,
                        t.games,
                        per(t.checks),
                        per(t.captures),
                        per(t.changed),
                        f64::from(t.pressure) / f64::from(t.moves.max(1)),
                        per(t.queens),
                    );
                }
            }
        }
    });
    Ok(())
}

fn start(path: &str, elo: u16, lines: u32) -> Result<Engine, chess_engine::EngineError> {
    // Engines run in a folder of their own.
    let mut engine = Engine::start(&std::path::absolute(Path::new(path))?)?;
    for (name, value) in strength_options(&engine.id().options.clone(), Some(elo)) {
        engine.set_option(&name, &value)?;
    }
    engine.set_option("MultiPV", &lines.to_string())?;
    Ok(engine)
}

fn play_all(
    path: &str,
    style: Option<Style>,
    elo: u16,
    games: u64,
    ms: u64,
) -> Result<Tally, chess_engine::EngineError> {
    let mut mine = start(path, elo, if style.is_some() { lines(true) } else { 1 })?;
    let mut other = start(path, elo, 1)?;
    let mut t = Tally::default();
    for n in 0..games {
        let side = if n % 2 == 0 { Color::White } else { Color::Black };
        let mut pos = chess_core::shakmaty::Chess::default();
        let mut moves = Vec::new();
        for text in STARTS[(n / 2) as usize % STARTS.len()].split(' ') {
            let mv = parse_uci(&pos, text).expect("a legal opening");
            pos.play_unchecked(mv);
            moves.push(mv);
        }
        let mut game = PlayGame::new(None, &moves, side, Pace::MoveTime(ms));
        mine.new_game()?;
        other.new_game()?;
        while !game.is_over() && game.played() < 300 {
            let ours = game.turn() == side;
            let engine = if ours { &mut mine } else { &mut other };
            let found =
                engine.search(&game.search_position(), &Limits::movetime(ms), &mut |_| {}, &|| false)?;
            let at = game.position().clone();
            let Some(best) = found.best.as_deref().and_then(|m| parse_uci(&at, m)) else { break };
            let mut mv = best;
            if let Some(style) = style.filter(|_| ours) {
                let lines: Vec<_> = found
                    .lines
                    .iter()
                    .filter_map(|l| Some((parse_uci(&at, l.pv.first()?)?, l.score?)))
                    .collect();
                mv = style.choose(&at, best, &lines);
            }
            game.play(mv, Instant::now());
            if ours {
                let after = game.position();
                t.moves += 1;
                t.checks += u32::from(after.is_check());
                t.captures += u32::from(mv.is_capture());
                t.changed += u32::from(mv != best);
                t.pressure += king_pressure(after, side);
                t.queens += u32::from(after.board().by_role(Role::Queen).any());
            }
        }
        t.games += 1;
        t.points += match game.outcome.map(|o| o.winner()) {
            Some(Some(w)) if w == side => 1.0,
            Some(Some(_)) => 0.0,
            _ => 0.5,
        };
    }
    Ok(t)
}
