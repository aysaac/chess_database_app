//! The tablebase client (NET-07) against a server on 127.0.0.1 standing in
//! for tablebase.lichess.ovh.

#[path = "standin/tablebase.rs"]
mod standin;

use std::time::Duration;

use chess_net::tablebase::{MAX_PIECES, Tablebase, TbCategory, TbError};
use standin::{KPK_FEN, KRK_FEN};

fn pair() -> (standin::Tablebase, Tablebase) {
    let server = standin::Tablebase::start(0);
    let client = Tablebase::with_base(&server.url);
    (server, client)
}

#[test]
fn a_won_position_has_its_distances_and_its_moves_from_the_movers_side() {
    let (server, tb) = pair();
    let p = tb.lookup(KRK_FEN).unwrap();
    assert_eq!(p.category, TbCategory::Win);
    assert_eq!((p.dtz, p.dtm), (Some(15), Some(15)));
    assert!(!p.checkmate && !p.stalemate && !p.insufficient_material);
    assert_eq!(p.moves.len(), 14);
    // The server rates a move for the side that replies (a loss); here it's
    // the mover's: the move keeps the win, and its distance is positive.
    let best = &p.moves[0];
    assert_eq!((best.san.as_str(), best.uci.as_str()), ("Rb1", "c1b1"));
    assert_eq!(best.category, TbCategory::Win);
    assert_eq!((best.dtz, best.dtm), (Some(14), Some(14)));
    assert!(!best.zeroing);
    assert!(p.moves.iter().all(|m| m.category == TbCategory::Win));
    let request = &server.requests()[0];
    assert!(request.starts_with("/standard?fen="), "{request}");
    assert!(request.contains("k7"), "{request}");
}

#[test]
fn a_drawn_position_and_its_zeroing_moves() {
    let (_server, tb) = pair();
    let p = tb.lookup(KPK_FEN).unwrap();
    assert_eq!(p.category, TbCategory::Draw);
    assert!(p.moves.iter().all(|m| m.category == TbCategory::Draw));
    let e3 = p.moves.iter().find(|m| m.san == "e3").unwrap();
    assert!(e3.zeroing, "a pawn move resets the 50-move counter");
}

#[test]
fn too_many_pieces_are_never_asked_for() {
    let (server, tb) = pair();
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    assert_eq!(tb.lookup(start), Err(TbError::TooManyPieces(32)));
    let eight = "8/8/8/8/8/k7/pp6/K1R1RRR1 w - - 0 1";
    assert_eq!(tb.lookup(eight), Err(TbError::TooManyPieces(MAX_PIECES + 1)));
    assert!(server.requests().is_empty(), "no request for either");
}

#[test]
fn nonsense_is_refused_without_a_request() {
    let (server, tb) = pair();
    for bad in ["", "hello", "8/8/8 w - - 0 1", "8/8/8/8/8/8/8/8"] {
        assert!(matches!(tb.lookup(bad), Err(TbError::BadFen(_))), "{bad}");
    }
    assert!(server.requests().is_empty());
}

#[test]
fn the_server_refusing_a_position_is_a_bad_fen() {
    let (_server, tb) = pair();
    // Legal-looking, but the stand-in only knows two positions.
    assert!(matches!(tb.lookup("8/8/8/8/8/k7/8/K2R4 w - - 0 1"), Err(TbError::BadFen(_))));
}

#[test]
fn a_position_is_asked_for_once_whatever_its_move_counters() {
    let (server, tb) = pair();
    tb.lookup(KRK_FEN).unwrap();
    tb.lookup(KRK_FEN).unwrap();
    // The same position through another game: the halfmove clock is part of
    // the question (it decides the 50-move rule), the move number isn't.
    tb.lookup("8/8/8/8/8/k7/8/K1R5 w - - 0 40").unwrap();
    assert_eq!(server.requests().len(), 1);
    tb.lookup(KPK_FEN).unwrap();
    assert_eq!(server.requests().len(), 2);
    // Clones share what was learned.
    tb.clone().lookup(KPK_FEN).unwrap();
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn a_429_says_when_to_try_again_and_stops_asking_until_then() {
    let (server, tb) = pair();
    {
        let mut st = server.state.lock().unwrap();
        st.rate_limit = 1;
        st.retry_after = Some(30);
    }
    assert_eq!(tb.lookup(KRK_FEN), Err(TbError::RateLimited(30)));
    // Quiet: the next lookups don't reach the server.
    match tb.lookup(KPK_FEN) {
        Err(TbError::RateLimited(s)) => assert!((29..=31).contains(&s), "{s}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn after_the_wait_the_lookup_goes_through_and_a_cached_answer_needs_no_wait() {
    let (server, tb) = pair();
    let tb = tb.with_default_wait(Duration::from_millis(300));
    tb.lookup(KRK_FEN).unwrap();
    server.state.lock().unwrap().rate_limit = 1;
    assert!(matches!(tb.lookup(KPK_FEN), Err(TbError::RateLimited(_))));
    // Cached positions are still answered during the wait.
    assert!(tb.lookup(KRK_FEN).is_ok());
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(tb.lookup(KPK_FEN).unwrap().category, TbCategory::Draw);
}

#[test]
fn a_server_error_isnt_remembered() {
    let (server, tb) = pair();
    server.state.lock().unwrap().fail = 1;
    assert_eq!(tb.lookup(KRK_FEN), Err(TbError::Status(500)));
    assert_eq!(tb.lookup(KRK_FEN).unwrap().category, TbCategory::Win);
}

#[test]
fn an_unreachable_server_is_said_so() {
    // Nothing listens on a port the OS just gave and closed.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let tb = Tablebase::with_base(&format!("http://127.0.0.1:{port}"));
    assert!(matches!(tb.lookup(KRK_FEN), Err(TbError::Unreachable(_))));
}
