//! A server standing in for Lichess's OAuth and study API, for smoke runs
//! of the app (NET-11, IO-10, NET-12): the same one the tests use
//! (`tests/standin/mod.rs`). Point the app at it with
//! `CHESSDB_LICHESS_URL` (debug builds) and let its login through with
//! `CHESSDB_BROWSER=approve`:
//!
//! ```sh
//! cargo run -p chess-net --example lichess_standin -- 18431 &
//! CHESSDB_LICHESS_URL=http://127.0.0.1:18431 CHESSDB_BROWSER=approve scripts/smoke/run.sh scripts/smoke/studies.js
//! ```
//!
//! The browser logs in as `SmokeUser`, who has a public study of the
//! fixture `testdata/pgn/lichess-study.pgn` (`FxStudy1`) and a private one
//! (`Private1`). Lichess's daily limit on new studies is 1 here, so a run
//! reaches it with its second. Every request is printed.
//!
//! `SmokeUser` also has the token `lio_standin_roundtrip` (study:read and
//! study:write), for the study round-trip check (NET-13) without a login:
//!
//! ```sh
//! CHESSDB_LICHESS_URL=http://127.0.0.1:18431 LICHESS_TOKEN=lio_standin_roundtrip \
//!     cargo run -p chess-net --example study_roundtrip
//! ```
//!
//! It makes a study too, so a stand-in it ran against is at the daily limit.
//!
//! For the Sync button's smoke run (NET-13, `scripts/smoke/study-sync.js`),
//! edits made on Lichess by a collaborator: the page can't reach the
//! stand-in (the app's CSP), so it asks the app for the studies of a user
//! named for the edit, and the stand-in makes it in SmokeUser's newest
//! study: `SmokeEditFirst` changes its first chapter's first comment,
//! `SmokeEditSecond` its second chapter's.

//! For the online trees' (OPEN-02, `scripts/smoke/explorer.js`), the opening
//! explorer has the start position and 1.e4 of both databases, and 1.e4 c5
//! of the masters'. The studies of `SmokeExplorerBusy` make its next answer
//! about the masters a 429 (for 4 seconds), those of `SmokeExplorerDown` a 502.

#[path = "../tests/standin/mod.rs"]
mod standin;

use std::path::PathBuf;
use std::time::Duration;

fn main() {
    let port: u16 = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(0);
    let server = standin::Lichess::start(port);
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/pgn/lichess-study.pgn");
    let pgn = std::fs::read_to_string(fixture).expect("the fixture");
    let chapters: Vec<&str> = chess_net::study::split_games(&pgn).into_iter().map(str::trim).collect();
    server.add_study("FxStudy1", "Fixture study", "SmokeUser", "public", &chapters);
    server.add_study("Private1", "My private lines", "SmokeUser", "private", &chapters[..2]);
    server.add_token("SmokeUser", "lio_standin_roundtrip", "study:read,study:write");
    {
        let mut st = server.state.lock().expect("state");
        st.approve_as = "SmokeUser".into();
        st.daily_limit = 1;
    }
    add_explorer(&server);
    println!("ready {}", server.url);
    let mut seen = 0;
    loop {
        std::thread::sleep(Duration::from_millis(200));
        let requests = server.requests();
        for r in &requests[seen..] {
            println!("{r}");
            for (user, status) in [("SmokeExplorerBusy", 429), ("SmokeExplorerDown", 502)] {
                if r.contains(&format!("/api/study/by/{user}")) {
                    let mut st = server.state.lock().expect("state");
                    st.fail = vec![("GET /masters?".into(), status)];
                    st.retry_after = Some(4);
                }
            }
            for (user, nth) in [("SmokeEditFirst", 0), ("SmokeEditSecond", 1)] {
                if r.contains(&format!("/api/study/by/{user}")) {
                    edit_newest(&server, nth);
                }
            }
        }
        seen = requests.len();
    }
}

/// OPEN-02: what the explorer has, in the real one's form.
fn add_explorer(server: &standin::Lichess) {
    use serde_json::{Value, json};
    let mv = |uci: &str, elo: u32, (w, d, b): (u64, u64, u64), opening: Option<(&str, &str)>| {
        let opening = opening.map(|(eco, name)| json!({ "eco": eco, "name": name }));
        json!({ "uci": uci, "averageRating": elo, "white": w, "draws": d, "black": b,
                "game": null, "opening": opening })
    };
    let game = |id: &str, winner: Option<&str>, white: (&str, u32), black: (&str, u32), year: u32| {
        json!({ "id": id, "winner": winner, "white": { "name": white.0, "rating": white.1 },
                "black": { "name": black.0, "rating": black.1 }, "year": year, "month": format!("{year}-10") })
    };
    let tree = |(w, d, b): (u64, u64, u64), moves: Vec<Value>, games: Vec<Value>| json!({ "white": w, "draws": d, "black": b, "moves": moves, "topGames": games, "opening": null });
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -";
    let e4 = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -";
    let e4_c5 = "rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR w KQkq -";

    let first = game("Master01", None, ("Carlsen, M.", 2839), ("Nakamura, Hi", 2816), 2025);
    let second = game("Master02", Some("white"), ("Wall, G.", 2328), ("Schulz, Lukas", 2248), 2017);
    let openings = [("B00", "King's Pawn Game"), ("A40", "Queen's Pawn Game"), ("B20", "Sicilian Defense")];
    server.add_explorer(
        "masters",
        start,
        tree(
            (900_000, 1_200_000, 600_000),
            vec![
                mv("e2e4", 2413, (500_000, 600_000, 300_000), Some(openings[0])),
                mv("d2d4", 2421, (400_000, 600_000, 300_000), Some(openings[1])),
            ],
            vec![first.clone(), second.clone()],
        ),
    );
    server.add_explorer(
        "masters",
        e4,
        tree(
            (500_000, 600_000, 300_000),
            vec![mv("c7c5", 2430, (194_000, 274_000, 159_000), Some(openings[2]))],
            vec![first.clone()],
        ),
    );
    server.add_explorer(
        "masters",
        e4_c5,
        tree(
            (194_000, 274_000, 159_000),
            vec![mv("g1f3", 2389, (162_000, 229_000, 128_000), None)],
            vec![first],
        ),
    );
    // More games than 32 bits count, as the real one has.
    let mut blitz = game("Player01", Some("black"), ("SmokeUser", 2712), ("Someone", 2688), 2026);
    blitz["speed"] = json!("blitz");
    server.add_explorer(
        "lichess",
        start,
        tree(
            (3_500_000_000, 300_000_000, 3_200_000_000),
            vec![mv("e2e4", 1810, (2_100_000_000, 180_000_000, 1_900_000_000), Some(openings[0]))],
            vec![blitz],
        ),
    );
    server.add_explorer(
        "lichess",
        e4,
        tree(
            (2_100_000_000, 180_000_000, 1_900_000_000),
            vec![mv("e7e5", 1790, (900_000_000, 80_000_000, 800_000_000), None)],
            vec![],
        ),
    );
    let pgn = |white: &str, black: &str, date: &str, result: &str, moves: &str| {
        format!(
            "[Event \"Smoke\"]\n[Site \"?\"]\n[Date \"{date}\"]\n[White \"{white}\"]\n[Black \"{black}\"]\n\
             [Result \"{result}\"]\n\n{moves} {result}\n"
        )
    };
    let games = [
        (
            "masters",
            "Master01",
            pgn("Carlsen, M.", "Nakamura, Hi", "2025.10.05", "1/2-1/2", "1. e4 c5 2. Nf3 d6 3. d4 cxd4"),
        ),
        ("masters", "Master02", pgn("Wall, G.", "Schulz, Lukas", "2017.10.22", "1-0", "1. d4 d5 2. c4")),
        ("lichess", "Player01", pgn("SmokeUser", "Someone", "2026.01.02", "0-1", "1. e4 e5 2. Nf3")),
    ];
    let mut st = server.state.lock().expect("state");
    for (source, id, pgn) in games {
        st.explorer_games.insert((source.into(), id.into()), pgn);
    }
}

/// A collaborator's edit on Lichess: the first comment of chapter `nth` of
/// SmokeUser's newest study gets " (edited on Lichess)".
fn edit_newest(server: &standin::Lichess, nth: usize) {
    let Some(study) = server.studies_of("SmokeUser").last().cloned() else { return };
    let Some((chapter, _)) = study.chapters.get(nth) else { return };
    server.edit_chapter(&study.id, chapter, |pgn| {
        let (tags, moves) = pgn.split_once("\n\n").unwrap_or((pgn, ""));
        let moves = match moves.find('}') {
            Some(at) => format!("{} (edited on Lichess){}", &moves[..at], &moves[at..]),
            None => format!("{{ Edited on Lichess }} {moves}"),
        };
        format!("{tags}\n\n{moves}")
    });
    println!("edited chapter {chapter} of {}", study.id);
}
