//! OPEN-02 against a local server standing in for Lichess's opening explorer
//! (`standin/mod.rs`): what's asked and read, answers kept per position,
//! lookups given up before they're sent, one request at a time, the wait
//! after a 429, and what happens without a login or a connection.

mod standin;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use chess_net::explorer::{Answer, Explorer, Query, Source, Tree};
use chess_net::{Client, NetError, Speed, Token};
use serde_json::json;
use standin::Lichess;

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
const HOUR: Duration = Duration::from_secs(3600);
const MS: Duration = Duration::from_millis(1);

fn server() -> Lichess {
    let server = Lichess::start(0);
    // As the real one answers, cut short.
    server.add_explorer(
        "masters",
        START,
        json!({
            "white": 5, "draws": 7, "black": 3,
            "moves": [{ "uci": "e2e4", "san": "e4", "averageRating": 2413, "white": 4, "draws": 5, "black": 2,
                        "game": null, "opening": { "eco": "B00", "name": "King's Pawn Game" } }],
            "topGames": [{ "uci": "e2e4", "id": "dfYKaW8J", "winner": null,
                           "black": { "name": "Nakamura, Hi", "rating": 2816 },
                           "white": { "name": "Carlsen, M.", "rating": 2839 },
                           "year": 2025, "month": "2025-10" }],
            "opening": null
        }),
    );
    // More games than 32 bits count.
    server.add_explorer(
        "lichess",
        START,
        json!({ "white": 3_500_000_000u64, "draws": 300_000_000, "black": 3_200_000_000u64, "moves": [],
                "topGames": [], "recentGames": [], "opening": null }),
    );
    server.add_token("Someone", "lio_ok", "");
    server
}

fn client(server: &Lichess) -> Client {
    Client::with_servers(&server.url, &server.url)
}

fn explorer(server: &Lichess) -> Explorer {
    Explorer::new(&client(server)).with_times(Duration::ZERO, HOUR, HOUR)
}

fn query(source: Source, fen: &str) -> Query {
    Query { source, fen: fen.into(), speeds: Vec::new(), ratings: Vec::new() }
}

fn found(answer: Result<Answer, NetError>) -> std::sync::Arc<Tree> {
    match answer {
        Ok(Answer::Found(tree)) => tree,
        other => panic!("found nothing: {other:?}"),
    }
}

#[test]
fn a_position_is_asked_for_once() {
    let server = server();
    let explorer = explorer(&server);
    let tree = found(explorer.lookup(&query(Source::Masters, START), None, &|| false));
    assert_eq!((tree.white, tree.draws, tree.black), (5, 7, 3));
    assert_eq!((tree.moves[0].uci.as_str(), tree.moves[0].average_rating), ("e2e4", Some(2413)));
    assert_eq!(tree.moves[0].opening.as_ref().unwrap().eco, "B00");
    let game = &tree.top_games[0];
    assert_eq!((game.id.as_str(), &game.winner, game.white.rating), ("dfYKaW8J", &None, Some(2839)));

    // The same position at another move number.
    let later = START.replace("0 1", "8 9");
    assert_eq!(found(explorer.lookup(&query(Source::Masters, &later), None, &|| false)), tree);
    let reqs = server.requests();
    assert_eq!(reqs.len(), 1, "{reqs:?}");
    assert!(reqs[0].starts_with("GET /masters?") && !reqs[0].contains("speeds"), "{reqs:?}");

    // One nobody played.
    assert!(found(explorer.lookup(&query(Source::Masters, E4), None, &|| false)).moves.is_empty());
}

#[test]
fn the_players_database_takes_a_login_and_filters() {
    let server = server();
    let explorer = explorer(&server);
    let q = Query {
        speeds: vec![Speed::Rapid, Speed::Bullet],
        ratings: vec![2500, 2200],
        ..query(Source::Lichess, START)
    };
    assert_eq!(explorer.lookup(&q, None, &|| false).unwrap(), Answer::NeedsLogin);
    assert!(server.requests().is_empty(), "known to need one: not asked");

    let gone = Token::new("lio_gone");
    assert!(matches!(explorer.lookup(&q, Some(&gone), &|| false), Err(NetError::TokenRejected)));
    let tree = found(explorer.lookup(&q, Some(&Token::new("lio_ok")), &|| false));
    assert_eq!(tree.white + tree.draws + tree.black, 7_000_000_000);
    let req = server.requests().pop().unwrap().replace("%2C", ",");
    for part in ["speeds=ultraBullet,bullet,rapid", "ratings=2200,2500", "recentGames=0", "[token]"] {
        assert!(req.contains(part), "{part} in {req}");
    }
}

/// After a 429 nothing is sent until the wait is over, whatever is asked;
/// what's kept still comes.
#[test]
fn a_429_is_waited_out() {
    let server = server();
    let explorer = Explorer::new(&client(&server)).with_times(Duration::ZERO, 150 * MS, HOUR);
    let (start, e4) = (query(Source::Masters, START), query(Source::Masters, E4));
    found(explorer.lookup(&start, None, &|| false));

    server.state.lock().unwrap().fail = vec![("GET /masters".into(), 429), ("GET /masters".into(), 429)];
    assert_eq!(explorer.lookup(&e4, None, &|| false).unwrap(), Answer::Wait(150 * MS));
    let Answer::Wait(left) = explorer.lookup(&e4, None, &|| false).unwrap() else { panic!("no wait") };
    assert!(left <= 150 * MS);
    assert!(matches!(
        explorer.game_pgn(Source::Masters, "dfYKaW8J", None, &|| false),
        Err(NetError::RateLimited(_))
    ));
    found(explorer.lookup(&start, None, &|| false));
    assert_eq!(server.requests().len(), 2, "nothing sent during the wait");

    // Refused again: twice as long.
    std::thread::sleep(160 * MS);
    assert_eq!(explorer.lookup(&e4, None, &|| false).unwrap(), Answer::Wait(300 * MS));
    std::thread::sleep(310 * MS);
    found(explorer.lookup(&e4, None, &|| false));
    assert_eq!(server.requests().len(), 4);

    // What the server asks for goes before that, up to 10 minutes.
    {
        let mut st = server.state.lock().unwrap();
        st.fail = vec![("GET /masters".into(), 429)];
        st.retry_after = Some(7);
    }
    let other = query(Source::Masters, "8/8/8/8/8/8/8/K1k5 w - - 0 1");
    assert_eq!(explorer.lookup(&other, None, &|| false).unwrap(), Answer::Wait(Duration::from_secs(7)));
}

/// A `Retry-After: 0` doesn't turn the wait off, nor does a short one stop
/// it growing.
#[test]
fn a_short_retry_after_still_backs_off() {
    let server = server();
    let explorer = Explorer::new(&client(&server)).with_times(Duration::ZERO, 50 * MS, HOUR);
    let start = query(Source::Masters, START);
    {
        let mut st = server.state.lock().unwrap();
        st.fail = vec![("GET /masters".into(), 429); 5];
        st.retry_after = Some(0);
    }
    for _ in 0..3 {
        assert!(matches!(explorer.lookup(&start, None, &|| false), Ok(Answer::Wait(_))));
    }
    assert_eq!(server.requests().len(), 1, "one request, then the wait");
    std::thread::sleep(60 * MS);
    assert_eq!(explorer.lookup(&start, None, &|| false).unwrap(), Answer::Wait(100 * MS));

    // A minute of our own: 1 second is taken once.
    let explorer = Explorer::new(&client(&server)).with_times(Duration::ZERO, HOUR / 60, HOUR);
    server.state.lock().unwrap().retry_after = Some(1);
    assert_eq!(explorer.lookup(&start, None, &|| false).unwrap(), Answer::Wait(Duration::from_secs(1)));
    std::thread::sleep(1010 * MS);
    assert_eq!(explorer.lookup(&start, None, &|| false).unwrap(), Answer::Wait(Duration::from_secs(120)));
}

/// A board stepping through a game asks only for the position it stops at,
/// and there's one request at a time.
#[test]
fn a_lookup_no_longer_wanted_isnt_sent() {
    let server = server();
    server.state.lock().unwrap().explorer_delay = 300 * MS;
    let explorer = Explorer::new(&client(&server)).with_times(50 * MS, HOUR, HOUR);
    let left = AtomicBool::new(false);
    std::thread::scope(|s| {
        let slow = s.spawn(|| explorer.lookup(&query(Source::Masters, START), None, &|| false));
        std::thread::sleep(120 * MS);
        // Waits for the first one's answer, until the board moves on.
        let waiting =
            s.spawn(|| explorer.lookup(&query(Source::Masters, E4), None, &|| left.load(Ordering::Relaxed)));
        std::thread::sleep(100 * MS);
        let at = Instant::now();
        left.store(true, Ordering::Relaxed);
        assert!(matches!(waiting.join().unwrap(), Err(NetError::Cancelled)));
        assert!(at.elapsed() < 100 * MS, "at once, not after the request before it");
        found(slow.join().unwrap());
    });
    assert_eq!(server.requests().len(), 1);
    // Nor is a login asked for then.
    let players = explorer.lookup(&query(Source::Lichess, E4), None, &|| true);
    assert!(matches!(players, Err(NetError::Cancelled)), "{players:?}");
    // Left before it settled.
    assert!(matches!(explorer.lookup(&query(Source::Masters, E4), None, &|| true), Err(NetError::Cancelled)));
    assert_eq!(server.requests().len(), 1);
}

/// An answer past its time is asked for again, and still shown when that fails.
#[test]
fn an_old_answer_is_better_than_none() {
    let server = server();
    let explorer = Explorer::new(&client(&server)).with_times(Duration::ZERO, HOUR, Duration::ZERO);
    let start = query(Source::Masters, START);
    let tree = found(explorer.lookup(&start, None, &|| false));
    std::thread::sleep(MS);
    found(explorer.lookup(&start, None, &|| false));
    assert_eq!(server.requests().len(), 2, "asked again");
    for status in [500, 429] {
        std::thread::sleep(MS);
        server.state.lock().unwrap().fail = vec![("GET /masters".into(), status)];
        assert_eq!(found(explorer.lookup(&start, None, &|| false)), tree, "after a {status}");
    }
}

#[test]
fn failures_say_what_happened() {
    let server = server();
    let explorer = explorer(&server);
    let start = query(Source::Masters, START);
    server.state.lock().unwrap().fail = vec![("GET /masters".into(), 502)];
    assert!(matches!(explorer.lookup(&start, None, &|| false), Err(NetError::Status { code: 502, .. })));
    // Not kept: the next try asks again.
    found(explorer.lookup(&start, None, &|| false));

    // Too slow.
    server.state.lock().unwrap().explorer_delay = 400 * MS;
    let hasty = Explorer::new(&client(&server)).with_times(Duration::ZERO, HOUR, HOUR).with_timeout(100 * MS);
    assert!(matches!(hasty.lookup(&start, None, &|| false), Err(NetError::Unreachable { .. })));

    // Nobody there: a port that was just let go.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let nowhere = format!("http://127.0.0.1:{port}");
    let offline =
        Explorer::new(&Client::with_servers(&nowhere, &nowhere)).with_times(Duration::ZERO, HOUR, HOUR);
    assert!(matches!(offline.lookup(&start, None, &|| false), Err(NetError::Unreachable { .. })));
}

#[test]
fn a_games_pgn_from_either_database() {
    let server = server();
    {
        let mut st = server.state.lock().unwrap();
        st.explorer_games.insert(("masters".into(), "dfYKaW8J".into()), "1. e4 c5 1/2-1/2".into());
        st.explorer_games.insert(("lichess".into(), "GaMe0001".into()), "1. d4 d5 *".into());
    }
    let explorer = explorer(&server);
    let ok = Token::new("lio_ok");
    let pgn = |source, id: &str| explorer.game_pgn(source, id, Some(&ok), &|| false).map(Option::unwrap);
    assert_eq!(pgn(Source::Masters, "dfYKaW8J").unwrap(), "1. e4 c5 1/2-1/2");
    assert_eq!(pgn(Source::Lichess, "GaMe0001").unwrap(), "1. d4 d5 *");
    pgn(Source::Masters, "dfYKaW8J").unwrap();
    assert_eq!(
        server.requests(),
        ["GET /masters/pgn/dfYKaW8J [token]", "GET /game/export/GaMe0001"],
        "once each, and no token for a public game"
    );
    assert!(matches!(pgn(Source::Masters, "nothere1"), Err(NetError::Status { code: 404, .. })));
    assert!(matches!(pgn(Source::Lichess, "../api/x"), Err(NetError::BadData { .. })), "not an id");
    assert_eq!(server.requests().len(), 3);

    // The masters asking for a login.
    server.state.lock().unwrap().fail =
        vec![("GET /masters/pgn".into(), 401), ("GET /masters/pgn".into(), 401)];
    assert_eq!(explorer.game_pgn(Source::Masters, "other001", None, &|| false).unwrap(), None);
    assert!(matches!(pgn(Source::Masters, "other001"), Err(NetError::TokenRejected)));
}
